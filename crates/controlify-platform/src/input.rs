//! Applies remote input messages on the controlled machine.
//!
//! [`Injector`] holds the rules (monitor lookup, coordinate checks, scroll
//! accumulation, held-key tracking); an [`InputBackend`] talks to the OS.

use controlify_net::msg::{MouseButton, Msg};

use crate::PlatformError;
use crate::geometry::denormalize;
use crate::keymap::os_key;
use crate::monitor::Monitor;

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
                    // A repeated down is OS auto-repeat: pass it through.
                    if !self.held_keys.contains(&code) {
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
