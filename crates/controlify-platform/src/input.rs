//! Applies remote input messages on the controlled machine.
//!
//! [`Injector`] holds the rules (monitor lookup, coordinate checks, scroll
//! accumulation, held-key tracking); an [`InputBackend`] talks to the OS.

use controlify_net::msg::{MouseButton, Msg};

use crate::PlatformError;
use crate::geometry::denormalize;
use crate::keymap::os_key;
use crate::monitor::Monitor;

/// Most lines one `Scroll` message may scroll. Backends loop per line, so an
/// unbounded value from the peer would stall the input thread.
pub const MAX_SCROLL_LINES: i32 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl From<&MouseButton> for Button {
    fn from(b: &MouseButton) -> Self {
        match b {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
        }
    }
}

/// OS input. Coordinates are in the space of [`Monitor::input_rect`];
/// scroll is in whole lines, positive = right/down; keys are [`os_key`] codes.
pub trait InputBackend {
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError>;
    fn button(&mut self, b: Button, down: bool) -> Result<(), PlatformError>;
    fn scroll(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError>;
    fn key(&mut self, os_key: u16, down: bool) -> Result<(), PlatformError>;
}

/// Lets the app pick the backend at runtime (real or fake).
impl InputBackend for Box<dyn InputBackend> {
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError> {
        (**self).move_to(x, y)
    }
    fn button(&mut self, b: Button, down: bool) -> Result<(), PlatformError> {
        (**self).button(b, down)
    }
    fn scroll(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
        (**self).scroll(dx, dy)
    }
    fn key(&mut self, os_key: u16, down: bool) -> Result<(), PlatformError> {
        (**self).key(os_key, down)
    }
}

pub struct Injector<B: InputBackend> {
    backend: B,
    monitors: Vec<Monitor>,
    scroll_rest: (f32, f32),
    held_keys: Vec<u16>,
    held_buttons: Vec<Button>,
}

impl<B: InputBackend> Injector<B> {
    pub fn new(backend: B, monitors: Vec<Monitor>) -> Self {
        Injector {
            backend,
            monitors,
            scroll_rest: (0.0, 0.0),
            held_keys: Vec::new(),
            held_buttons: Vec::new(),
        }
    }

    pub fn set_monitors(&mut self, monitors: Vec<Monitor>) {
        self.monitors = monitors;
    }

    /// Applies one input message; other message kinds are ignored.
    pub fn apply(&mut self, msg: &Msg) -> Result<(), PlatformError> {
        match msg {
            Msg::MouseMove { monitor, x, y } => {
                let Some(m) = self.monitors.iter().find(|m| m.id == *monitor) else {
                    return Ok(());
                };
                match denormalize(&m.input_rect, *x, *y) {
                    Some((px, py)) => self.backend.move_to(px, py),
                    None => Ok(()),
                }
            }
            Msg::MouseButton { button, down } => {
                let b = Button::from(button);
                if *down {
                    if !self.held_buttons.contains(&b) {
                        self.held_buttons.push(b);
                    }
                } else if !remove(&mut self.held_buttons, &b) {
                    return Ok(());
                }
                self.backend.button(b, *down)
            }
            Msg::Scroll { dx, dy } => {
                if !dx.is_finite() || !dy.is_finite() {
                    return Ok(());
                }
                // Trackpads send fractions of a line; only whole lines reach the OS.
                let (rx, ry) = (self.scroll_rest.0 + dx, self.scroll_rest.1 + dy);
                let (sx, sy) = (rx.trunc(), ry.trunc());
                self.scroll_rest = (rx - sx, ry - sy);
                let max = MAX_SCROLL_LINES as f32;
                let (sx, sy) = (sx.clamp(-max, max), sy.clamp(-max, max));
                if sx == 0.0 && sy == 0.0 {
                    return Ok(());
                }
                self.backend.scroll(sx as i32, sy as i32)
            }
            Msg::Key { hid_usage, down } => {
                let Some(code) = os_key(*hid_usage) else {
                    return Ok(());
                };
                if *down {
                    if self.held_keys.contains(&code) {
                        // shortcut: assumes the X server auto-repeats keys
                        // held through XTest (Wayland targets are view-only),
                        // so the viewer's repeats would double them; not yet
                        // checked on X11 hardware. Elsewhere injected downs
                        // do not repeat, so the viewer's repeats pass.
                        if cfg!(target_os = "linux") {
                            return Ok(());
                        }
                    } else {
                        self.held_keys.push(code);
                    }
                } else if !remove(&mut self.held_keys, &code) {
                    return Ok(());
                }
                self.backend.key(code, *down)
            }
            _ => Ok(()),
        }
    }

    /// Releases every held key, then every held button. Errors are ignored:
    /// this runs on session end and must not stop half way.
    pub fn release_all(&mut self) {
        for code in std::mem::take(&mut self.held_keys) {
            let _ = self.backend.key(code, false);
        }
        for b in std::mem::take(&mut self.held_buttons) {
            let _ = self.backend.button(b, false);
        }
    }
}

impl<B: InputBackend> Drop for Injector<B> {
    fn drop(&mut self) {
        self.release_all();
    }
}

fn remove<T: PartialEq>(held: &mut Vec<T>, item: &T) -> bool {
    let before = held.len();
    held.retain(|h| h != item);
    held.len() != before
}

/// Real input through enigo. On Windows, absolute moves and keys use
/// `SendInput` directly: enigo's absolute move covers only the primary
/// monitor, and its raw key path passes `0xE0`-prefixed scan codes unchanged.
pub struct EnigoBackend {
    enigo: enigo::Enigo,
}

impl EnigoBackend {
    /// Fails with `PlatformError::Input` if the OS refuses input injection
    /// (macOS: Accessibility not granted). Never shows a system prompt; the
    /// app's permission guide does that.
    pub fn new() -> Result<Self, PlatformError> {
        let settings = enigo::Settings {
            open_prompt_to_get_permissions: false,
            ..Default::default()
        };
        let enigo =
            enigo::Enigo::new(&settings).map_err(|e| PlatformError::Input(e.to_string()))?;
        Ok(EnigoBackend { enigo })
    }
}

fn input_err(e: enigo::InputError) -> PlatformError {
    PlatformError::Input(e.to_string())
}

impl InputBackend for EnigoBackend {
    #[cfg(not(target_os = "windows"))]
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError> {
        use enigo::{Coordinate, Mouse};
        self.enigo
            .move_mouse(x, y, Coordinate::Abs)
            .map_err(input_err)
    }

    #[cfg(target_os = "windows")]
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), PlatformError> {
        win::move_to(x, y)
    }

    fn button(&mut self, b: Button, down: bool) -> Result<(), PlatformError> {
        use enigo::{Direction, Mouse};
        let button = match b {
            Button::Left => enigo::Button::Left,
            Button::Right => enigo::Button::Right,
            Button::Middle => enigo::Button::Middle,
        };
        let direction = if down {
            Direction::Press
        } else {
            Direction::Release
        };
        self.enigo.button(button, direction).map_err(input_err)
    }

    fn scroll(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
        use enigo::{Axis, Mouse};
        if dx != 0 {
            self.enigo.scroll(dx, Axis::Horizontal).map_err(input_err)?;
        }
        if dy != 0 {
            self.enigo.scroll(dy, Axis::Vertical).map_err(input_err)?;
        }
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    fn key(&mut self, os_key: u16, down: bool) -> Result<(), PlatformError> {
        use enigo::{Direction, Keyboard};
        let direction = if down {
            Direction::Press
        } else {
            Direction::Release
        };
        self.enigo.raw(os_key, direction).map_err(input_err)
    }

    #[cfg(target_os = "windows")]
    fn key(&mut self, os_key: u16, down: bool) -> Result<(), PlatformError> {
        win::key(os_key, down)
    }
}

#[cfg(target_os = "windows")]
mod win {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput, VIRTUAL_KEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    use crate::PlatformError;
    use crate::geometry::{Rect, virtual_desk_abs};

    fn send(input: INPUT) -> Result<(), PlatformError> {
        let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        if sent == 1 {
            Ok(())
        } else {
            // Blocked by UIPI (elevated window) or the secure desktop.
            Err(PlatformError::Input(
                windows::core::Error::from_thread().to_string(),
            ))
        }
    }

    pub fn move_to(x: i32, y: i32) -> Result<(), PlatformError> {
        let metric = |m| unsafe { GetSystemMetrics(m) };
        let desk = Rect {
            x: metric(SM_XVIRTUALSCREEN),
            y: metric(SM_YVIRTUALSCREEN),
            width: metric(SM_CXVIRTUALSCREEN).max(1) as u32,
            height: metric(SM_CYVIRTUALSCREEN).max(1) as u32,
        };
        let (dx, dy) = virtual_desk_abs(x, y, &desk);
        send(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    }

    /// `code` is a set-1 scan code; `0xE0xx` marks an extended key.
    pub fn key(code: u16, down: bool) -> Result<(), PlatformError> {
        let mut flags = KEYEVENTF_SCANCODE;
        if code & 0xFF00 == 0xE000 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        send(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: code & 0xFF,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    }
}

enum InputCommand {
    Apply(Msg),
    Monitors(Vec<Monitor>),
    Release,
    Stop,
}

/// Owns the OS input object on its own thread (enigo is not `Send`).
pub struct InputThread {
    commands: std::sync::mpsc::Sender<InputCommand>,
    /// Set on stop so queued input is dropped, not replayed after the session.
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl InputThread {
    pub fn start(monitors: Vec<Monitor>) -> Result<InputThread, PlatformError> {
        Self::start_with(EnigoBackend::new, monitors)
    }

    /// Like [`InputThread::start`] with another backend, built on the thread.
    pub fn start_with<B: InputBackend + 'static>(
        make_backend: impl FnOnce() -> Result<B, PlatformError> + Send + 'static,
        monitors: Vec<Monitor>,
    ) -> Result<InputThread, PlatformError> {
        let (commands, rx) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_seen = stopped.clone();
        let thread = std::thread::spawn(move || {
            let backend = match make_backend() {
                Ok(b) => {
                    let _ = ready_tx.send(Ok(()));
                    b
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let mut injector = Injector::new(backend, monitors);
            let mut reported = std::collections::HashSet::new();
            while let Ok(cmd) = rx.recv() {
                if stop_seen.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                match cmd {
                    InputCommand::Apply(msg) => {
                        if let Err(e) = injector.apply(&msg)
                            && reported.insert(std::mem::discriminant(&msg))
                        {
                            log::warn!("input injection failed: {e}");
                        }
                    }
                    InputCommand::Monitors(m) => injector.set_monitors(m),
                    InputCommand::Release => injector.release_all(),
                    InputCommand::Stop => break,
                }
            }
            // Dropping the injector releases held keys and buttons.
        });
        let ready = ready_rx
            .recv()
            .unwrap_or_else(|_| Err(PlatformError::Input("input thread died".into())));
        if let Err(e) = ready {
            let _ = thread.join();
            return Err(e);
        }
        Ok(InputThread {
            commands,
            stopped,
            thread: Some(thread),
        })
    }

    pub fn send(&self, msg: Msg) {
        let _ = self.commands.send(InputCommand::Apply(msg));
    }

    pub fn set_monitors(&self, monitors: Vec<Monitor>) {
        let _ = self.commands.send(InputCommand::Monitors(monitors));
    }

    /// Releases held keys and buttons; the thread keeps running.
    pub fn release(&self) {
        let _ = self.commands.send(InputCommand::Release);
    }

    /// Releases held input and joins the thread.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = self.commands.send(InputCommand::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}
