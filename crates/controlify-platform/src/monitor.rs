//! Monitor list and screen capture.
//!
//! macOS and Windows stream through xcap's recorder (ScreenCaptureKit /
//! Windows Graphics Capture), which delivers a frame only when the screen
//! changes and goes silent (it does not fail) when its display disappears; Linux polls
//! `capture_image`. Plan 2 Task 1 measured `capture_image` at 37 ms per
//! Retina frame on macOS, too slow for 30 fps.

use controlify_net::msg::MonitorInfo;

use crate::PlatformError;
use crate::frame::Frame;
use crate::geometry::{Rect, scale_rect};
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::quality::FRAME_INTERVAL;

/// One display of the controlled machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: u32,
    pub name: String,
    /// Bounds in the space the input injector uses on this OS: macOS points,
    /// Windows physical pixels (per-monitor DPI aware), X11 physical pixels.
    pub input_rect: Rect,
    /// Size of the frames the capture delivers for this monitor.
    pub pixel_size: (u32, u32),
    pub primary: bool,
}

impl Monitor {
    pub fn info(&self) -> MonitorInfo {
        MonitorInfo {
            id: self.id,
            name: self.name.clone(),
            width: self.pixel_size.0,
            height: self.pixel_size.1,
            primary: self.primary,
        }
    }
}

/// A source of frames. Implementations need not be `Send`: the streamer
/// builds its capture on its own thread.
pub trait Capture {
    fn monitors(&mut self) -> Result<Vec<Monitor>, PlatformError>;
    /// The newest frame of `monitor`, or `None` if nothing changed within one
    /// frame period. `NoMonitor` if the id is unknown.
    fn grab(&mut self, monitor: u32) -> Result<Option<Frame>, PlatformError>;
    /// Drops any running capture so the next `grab` starts a fresh one.
    fn reset(&mut self) {}
}

/// Lets the app pick the capture at runtime (real or fake).
impl Capture for Box<dyn Capture> {
    fn monitors(&mut self) -> Result<Vec<Monitor>, PlatformError> {
        (**self).monitors()
    }
    fn grab(&mut self, monitor: u32) -> Result<Option<Frame>, PlatformError> {
        (**self).grab(monitor)
    }
    fn reset(&mut self) {
        (**self).reset()
    }
}

fn capture_err(e: xcap::XCapError) -> PlatformError {
    PlatformError::Capture(e.to_string())
}

fn describe(m: &xcap::Monitor) -> Result<Monitor, PlatformError> {
    let reported = Rect {
        x: m.x().map_err(capture_err)?,
        y: m.y().map_err(capture_err)?,
        width: m.width().map_err(capture_err)?,
        height: m.height().map_err(capture_err)?,
    };
    // xcap reports Linux geometry in logical pixels; capture and XTest use
    // physical ones.
    let input_rect = if cfg!(target_os = "linux") {
        scale_rect(reported, m.scale_factor().map_err(capture_err)?)
    } else {
        reported
    };
    Ok(Monitor {
        id: m.id().map_err(capture_err)?,
        name: m.friendly_name().or_else(|_| m.name()).unwrap_or_default(),
        input_rect,
        pixel_size: (input_rect.width, input_rect.height),
        primary: m.is_primary().map_err(capture_err)?,
    })
}

fn list_with_handles() -> Result<Vec<(Monitor, xcap::Monitor)>, PlatformError> {
    xcap::Monitor::all()
        .map_err(capture_err)?
        .into_iter()
        .map(|m| Ok((describe(&m)?, m)))
        .collect()
}

pub fn list() -> Result<Vec<Monitor>, PlatformError> {
    Ok(list_with_handles()?.into_iter().map(|(m, _)| m).collect())
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct Recording {
    monitor: u32,
    recorder: xcap::VideoRecorder,
    frames: std::sync::mpsc::Receiver<xcap::Frame>,
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.recorder.stop();
    }
}

/// Captures through xcap. Re-lists monitors when an id is not found, so a
/// monitor plugged in mid-session can be selected.
pub struct XcapCapture {
    monitors: Vec<(Monitor, xcap::Monitor)>,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    recording: Option<Recording>,
}

impl XcapCapture {
    pub fn new() -> Result<Self, PlatformError> {
        Ok(XcapCapture {
            monitors: list_with_handles()?,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            recording: None,
        })
    }

    fn handle(&mut self, id: u32) -> Result<&xcap::Monitor, PlatformError> {
        if !self.monitors.iter().any(|(m, _)| m.id == id) {
            self.monitors = list_with_handles()?;
        }
        self.monitors
            .iter()
            .find(|(m, _)| m.id == id)
            .map(|(_, h)| h)
            .ok_or(PlatformError::NoMonitor(id))
    }
}

impl Capture for XcapCapture {
    fn monitors(&mut self) -> Result<Vec<Monitor>, PlatformError> {
        self.monitors = list_with_handles()?;
        Ok(self.monitors.iter().map(|(m, _)| m.clone()).collect())
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn grab(&mut self, monitor: u32) -> Result<Option<Frame>, PlatformError> {
        use std::sync::mpsc::RecvTimeoutError;

        if self.recording.as_ref().is_none_or(|r| r.monitor != monitor) {
            self.recording = None;
            let options = xcap::VideoRecorderOptions::default()
                .fps(30)
                .output_size(xcap::OutputSize::Logical);
            let (recorder, frames) = self
                .handle(monitor)?
                .video_recorder_with_options(options)
                .map_err(capture_err)?;
            recorder.start().map_err(capture_err)?;
            self.recording = Some(Recording {
                monitor,
                recorder,
                frames,
            });
        }
        let frames = &self.recording.as_ref().expect("recording set above").frames;
        match frames.recv_timeout(FRAME_INTERVAL) {
            Ok(first) => {
                let newest = frames.try_iter().last().unwrap_or(first);
                Ok(Some(Frame {
                    width: newest.width,
                    height: newest.height,
                    rgba: newest.raw,
                }))
            }
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                // xcap usually goes silent instead (the streamer checks); if the
                // stream does end, report a vanished display as NoMonitor.
                self.recording = None;
                self.monitors = list_with_handles()?;
                self.handle(monitor)?;
                Err(PlatformError::Capture("capture stream stopped".into()))
            }
        }
    }

    fn reset(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            self.recording = None;
        }
        if let Ok(monitors) = list_with_handles() {
            self.monitors = monitors;
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    fn grab(&mut self, monitor: u32) -> Result<Option<Frame>, PlatformError> {
        let image = self.handle(monitor)?.capture_image().map_err(capture_err)?;
        let (width, height) = image.dimensions();
        Ok(Some(Frame {
            width,
            height,
            rgba: image.into_raw(),
        }))
    }
}

/// Makes Windows report and accept physical pixels for every monitor. The
/// app calls it before opening any window. No-op on other systems.
pub fn enable_dpi_awareness() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        // Fails if awareness was already set (e.g. by the manifest); that is fine.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}
