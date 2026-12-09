//! Capture → JPEG → session loop on the controlled side.
//!
//! The loop waits until the previous frame has left the session's frame slot
//! before it grabs the next one, so every frame sent is the newest the screen
//! has and no frame is encoded only to be replaced. How long it waited drives
//! the adaptive quality.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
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
    ) -> FrameStreamer
    where
        C: Capture,
        F: FnOnce() -> Result<C, PlatformError> + Send + 'static,
    {
        let (commands, rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            if let Ok(capture) = make_capture() {
                Loop::new(session, capture, rx, setting).run(monitor);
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
}

/// Why the loop ends.
struct Stop;

impl<C: Capture> Loop<C> {
    fn new(
        session: Session,
        capture: C,
        commands: Receiver<Command>,
        setting: QualitySetting,
    ) -> Self {
        Loop {
            session,
            capture,
            commands,
            quality: QualityController::new(setting),
            monitors: Vec::new(),
            current: 0,
            last: None,
        }
    }

    fn run(mut self, monitor: Option<u32>) {
        if self.announce(monitor).is_err() {
            return;
        }
        let mut next_tick = Instant::now();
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

            match self.capture.grab(self.current) {
                Ok(Some(frame)) => {
                    if self.send_frame(frame).is_err() {
                        return;
                    }
                }
                Ok(None) => {}
                Err(PlatformError::NoMonitor(_)) => {
                    if self.announce(None).is_err() {
                        return;
                    }
                }
                // A transient capture error: try again next tick.
                Err(_) => {}
            }
        }
    }

    /// Re-lists monitors, picks `wanted` or the primary and sends `Monitors`.
    fn announce(&mut self, wanted: Option<u32>) -> Result<(), Stop> {
        self.monitors = self.capture.monitors().map_err(|_| Stop)?;
        let primary = self
            .monitors
            .iter()
            .find(|m| m.primary)
            .or(self.monitors.first())
            .ok_or(Stop)?
            .id;
        self.current = wanted
            .filter(|id| self.monitors.iter().any(|m| m.id == *id))
            .unwrap_or(primary);
        self.last = None;
        let infos = self.monitors.iter().map(Monitor::info).collect();
        self.session.send(Msg::Monitors(infos)).map_err(|_| Stop)
    }

    fn handle_commands(&mut self) -> Result<(), Stop> {
        loop {
            match self.commands.try_recv() {
                Ok(Command::Select(id)) => {
                    self.current = id;
                    self.last = None;
                }
                Ok(Command::Quality(s)) => self.quality = QualityController::new(s),
                Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return Err(Stop),
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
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
