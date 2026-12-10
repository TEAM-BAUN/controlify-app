//! Capture → JPEG → session loop on the controlled side.
//!
//! The loop waits until the previous frame has left the session's frame slot
//! before it grabs the next one, so every frame sent is the newest the screen
//! has and no frame is encoded only to be replaced. How long it waited drives
//! the adaptive quality.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use controlify_net::msg::{Codec, Msg, Stream};
use controlify_net::session::{SendError, Session};

use crate::PlatformError;
use crate::frame::Frame;
use crate::jpeg::encode;
use crate::monitor::{Capture, Monitor};
use crate::quality::{FRAME_INTERVAL, QualityController, QualitySetting};

/// Frames wider than this are halved before encoding (Windows captures 4K
/// monitors at native size; Plan 2 Task 1 measured ~45 ms to encode 4K).
pub const MAX_STREAM_WIDTH: u32 = 2560;

/// After this long without a frame the monitor list is checked: xcap's
/// recorders go silent, not fail, when their display disappears.
pub const SILENCE_CHECK: Duration = Duration::from_secs(1);
/// After this long without a frame the capture is rebuilt (Windows loses
/// duplication on UAC, lock screen or mode changes; a still screen also
/// lands here, and rebuilding costs one unchanged frame).
pub const RESTART_AFTER: Duration = Duration::from_secs(3);
/// Wait between attempts once capture keeps failing.
pub const ERROR_BACKOFF: Duration = Duration::from_secs(1);
const ERRORS_BEFORE_BACKOFF: u32 = 3;
/// Consecutive grab errors after which the app hears `Failed` (about 1 s:
/// the first three come at once, then the backoff starts).
pub const ERRORS_BEFORE_FAILED: u32 = 4;

/// What the app hears from the streamer thread.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamerEvent {
    /// The monitor list, at start and whenever it changes; the app passes it
    /// to the input thread.
    Monitors(Vec<Monitor>),
    /// Streaming stopped for good (no capture, no monitors), or capture
    /// keeps failing: sent once after [`ERRORS_BEFORE_FAILED`] grab errors in
    /// a row while the loop keeps retrying (macOS without Screen Recording).
    Failed(PlatformError),
}

enum Command {
    Select(u32),
    Quality(QualitySetting),
    Stop,
}

pub struct FrameStreamer {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl FrameStreamer {
    /// Starts streaming `monitor` (`None` = primary). `make_capture` runs on
    /// the streamer thread because OS capture handles are not `Send`.
    pub fn start<C, F>(
        session: Session,
        make_capture: F,
        monitor: Option<u32>,
        setting: QualitySetting,
        on_event: impl FnMut(StreamerEvent) + Send + 'static,
    ) -> FrameStreamer
    where
        C: Capture,
        F: FnOnce() -> Result<C, PlatformError> + Send + 'static,
    {
        let (commands, rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            let mut on_event = on_event;
            match make_capture() {
                Ok(capture) => {
                    Loop::new(session, capture, rx, setting, Box::new(on_event)).run(monitor)
                }
                Err(e) => on_event(StreamerEvent::Failed(e)),
            }
        });
        FrameStreamer {
            commands,
            thread: Some(thread),
        }
    }

    pub fn select_monitor(&self, id: u32) {
        let _ = self.commands.send(Command::Select(id));
    }

    pub fn set_quality(&self, setting: QualitySetting) {
        let _ = self.commands.send(Command::Quality(setting));
    }

    /// Stops the loop and waits for it (at most about one frame period plus
    /// one encode).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for FrameStreamer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Loop<C> {
    session: Session,
    capture: C,
    commands: Receiver<Command>,
    quality: QualityController,
    monitors: Vec<Monitor>,
    current: u32,
    last: Option<Frame>,
    on_event: Box<dyn FnMut(StreamerEvent) + Send>,
}

/// Why the loop ends.
struct Stop;

impl<C: Capture> Loop<C> {
    fn new(
        session: Session,
        capture: C,
        commands: Receiver<Command>,
        setting: QualitySetting,
        on_event: Box<dyn FnMut(StreamerEvent) + Send>,
    ) -> Self {
        Loop {
            session,
            capture,
            commands,
            quality: QualityController::new(setting),
            monitors: Vec::new(),
            current: 0,
            last: None,
            on_event,
        }
    }

    fn run(mut self, monitor: Option<u32>) {
        if self.announce(monitor).is_err() {
            return;
        }
        let mut next_tick = Instant::now();
        let mut last_frame = Instant::now();
        let mut last_check = Instant::now();
        let mut errors = 0;
        let mut reported = false;
        loop {
            if self.handle_commands().is_err() {
                return;
            }
            let Ok(waited) = self.wait_for_slot() else {
                return;
            };
            self.quality.on_sent(waited);

            // Pace polling captures; a recorder already blocks in `grab`.
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            }
            next_tick = Instant::now().max(next_tick) + FRAME_INTERVAL;

            let result = match self.capture.grab(self.current) {
                Ok(Some(frame)) => {
                    errors = 0;
                    last_frame = Instant::now();
                    last_check = last_frame;
                    self.send_frame(frame)
                }
                Ok(None) => {
                    errors = 0;
                    self.on_silence(&mut last_frame, &mut last_check)
                }
                Err(PlatformError::NoMonitor(_)) => self.announce(None),
                Err(e) => {
                    errors += 1;
                    if errors == ERRORS_BEFORE_FAILED && !reported {
                        // shortcut: no "recovered" event follows if capture
                        // works again; add one if the UI should clear it.
                        reported = true;
                        (self.on_event)(StreamerEvent::Failed(e));
                    }
                    if errors < ERRORS_BEFORE_BACKOFF {
                        Ok(())
                    } else {
                        self.recover().and_then(|()| self.idle(ERROR_BACKOFF))
                    }
                }
            };
            if result.is_err() {
                return;
            }
        }
    }

    /// No new frame: every `SILENCE_CHECK` see whether the monitor is gone;
    /// after `RESTART_AFTER` rebuild the capture.
    fn on_silence(
        &mut self,
        last_frame: &mut Instant,
        last_check: &mut Instant,
    ) -> Result<(), Stop> {
        if last_check.elapsed() < SILENCE_CHECK {
            return Ok(());
        }
        *last_check = Instant::now();
        if !self.current_listed()? {
            *last_frame = Instant::now();
            return self.announce(None);
        }
        if last_frame.elapsed() >= RESTART_AFTER {
            *last_frame = Instant::now();
            self.capture.reset();
        }
        Ok(())
    }

    /// Repeated capture errors: fall back if the monitor is gone, otherwise
    /// rebuild the capture.
    fn recover(&mut self) -> Result<(), Stop> {
        if !self.current_listed()? {
            return self.announce(None);
        }
        self.capture.reset();
        Ok(())
    }

    /// Whether the current monitor is still connected. A changed list
    /// (plugged in, rearranged) is announced, keeping the current monitor.
    fn current_listed(&mut self) -> Result<bool, Stop> {
        let monitors = match self.capture.monitors() {
            Ok(m) => m,
            Err(e) => return self.fail(e),
        };
        let listed = monitors.iter().any(|m| m.id == self.current);
        if listed && monitors != self.monitors {
            self.announce(Some(self.current))?;
        }
        Ok(listed)
    }

    fn fail<T>(&mut self, e: PlatformError) -> Result<T, Stop> {
        (self.on_event)(StreamerEvent::Failed(e));
        Err(Stop)
    }

    /// Sleeps for `d` while still answering commands.
    fn idle(&mut self, d: Duration) -> Result<(), Stop> {
        let deadline = Instant::now() + d;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            match self.commands.recv_timeout(left) {
                Ok(cmd) => self.apply(cmd)?,
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                Err(RecvTimeoutError::Disconnected) => return Err(Stop),
            }
        }
    }

    /// Re-lists monitors, picks `wanted` or the primary and sends `Monitors`.
    fn announce(&mut self, wanted: Option<u32>) -> Result<(), Stop> {
        self.monitors = match self.capture.monitors() {
            Ok(m) => m,
            Err(e) => return self.fail(e),
        };
        let Some(primary) = self
            .monitors
            .iter()
            .find(|m| m.primary)
            .or(self.monitors.first())
        else {
            return self.fail(PlatformError::Capture("no monitors".into()));
        };
        let primary = primary.id;
        self.current = wanted
            .filter(|id| self.monitors.iter().any(|m| m.id == *id))
            .unwrap_or(primary);
        self.last = None;
        (self.on_event)(StreamerEvent::Monitors(self.monitors.clone()));
        let infos = self.monitors.iter().map(Monitor::info).collect();
        self.session.send(Msg::Monitors(infos)).map_err(|_| Stop)
    }

    fn handle_commands(&mut self) -> Result<(), Stop> {
        loop {
            match self.commands.try_recv() {
                Ok(cmd) => self.apply(cmd)?,
                Err(TryRecvError::Disconnected) => return Err(Stop),
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
    }

    fn apply(&mut self, cmd: Command) -> Result<(), Stop> {
        match cmd {
            Command::Select(id) => {
                self.current = id;
                self.last = None;
            }
            Command::Quality(s) => {
                self.quality = QualityController::new(s);
                // The viewer sends its quality once it shows frames (after
                // the code check), so it gets the current screen at once.
                self.last = None;
            }
            Command::Stop => return Err(Stop),
        }
        Ok(())
    }

    /// Waits until no frame is queued, in frame-period slices so a stop
    /// request is seen while the peer is slow. Returns the time waited.
    fn wait_for_slot(&mut self) -> Result<Duration, Stop> {
        let start = Instant::now();
        loop {
            match self
                .session
                .wait_queue_below_timeout(Stream::Frame, 1, FRAME_INTERVAL)
            {
                Ok(true) => return Ok(start.elapsed()),
                Ok(false) => self.handle_commands()?,
                Err(SendError::Closed) | Err(SendError::TooLarge) => return Err(Stop),
            }
        }
    }

    fn send_frame(&mut self, frame: Frame) -> Result<(), Stop> {
        if self.last.as_ref() == Some(&frame) {
            return Ok(());
        }
        let mut scaled = None;
        while scaled.as_ref().unwrap_or(&frame).width > MAX_STREAM_WIDTH {
            scaled = Some(scaled.as_ref().unwrap_or(&frame).downscale_half());
        }
        if self.quality.downscale() {
            scaled = Some(scaled.as_ref().unwrap_or(&frame).downscale_half());
        }
        let out = scaled.as_ref().unwrap_or(&frame);
        let Ok(data) = encode(out, self.quality.quality()) else {
            return Ok(());
        };
        let msg = Msg::Frame {
            monitor: self.current,
            codec: Codec::Jpeg,
            width: out.width,
            height: out.height,
            data,
        };
        match self.session.send(msg) {
            Ok(()) | Err(SendError::TooLarge) => {}
            Err(SendError::Closed) => return Err(Stop),
        }
        self.last = Some(frame);
        Ok(())
    }
}
