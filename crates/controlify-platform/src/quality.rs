//! Adaptive JPEG quality from how long the streamer waited for the frame slot.

use std::time::Duration;

/// Target frame period (30 fps).
pub const FRAME_INTERVAL: Duration = Duration::from_millis(33);

const AUTO_START: u8 = 70;
const AUTO_FLOOR: u8 = 40;
const AUTO_CEILING: u8 = 80;
const STEP_DOWN: u8 = 10;
const STEP_UP: u8 = 5;
const SLOW_RUN: u32 = 3;
const FAST_RUN: u32 = 60;
const FAST: Duration = Duration::from_millis(5);

/// The image quality choice on the Settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualitySetting {
    Auto,
    High,
    Low,
}

#[derive(Debug, Clone)]
pub struct QualityController {
    setting: QualitySetting,
    quality: u8,
    downscale: bool,
    slow_run: u32,
    fast_run: u32,
}

impl QualityController {
    pub fn new(setting: QualitySetting) -> Self {
        let (quality, downscale) = match setting {
            QualitySetting::Auto => (AUTO_START, false),
            QualitySetting::High => (85, false),
            QualitySetting::Low => (45, true),
        };
        QualityController {
            setting,
            quality,
            downscale,
            slow_run: 0,
            fast_run: 0,
        }
    }

    /// `waited` is how long the previous frame kept the slot busy.
    pub fn on_sent(&mut self, waited: Duration) {
        if self.setting != QualitySetting::Auto {
            return;
        }
        let (slow, fast) = (waited > FRAME_INTERVAL, waited < FAST);
        self.slow_run = if slow { self.slow_run + 1 } else { 0 };
        self.fast_run = if fast { self.fast_run + 1 } else { 0 };
        if self.slow_run >= SLOW_RUN {
            self.slow_run = 0;
            if self.quality > AUTO_FLOOR {
                self.quality = self.quality.saturating_sub(STEP_DOWN).max(AUTO_FLOOR);
            } else {
                self.downscale = true;
            }
        } else if self.fast_run >= FAST_RUN {
            self.fast_run = 0;
            if self.downscale {
                self.downscale = false;
            } else {
                self.quality = (self.quality + STEP_UP).min(AUTO_CEILING);
            }
        }
    }

    pub fn quality(&self) -> u8 {
        self.quality
    }

    pub fn downscale(&self) -> bool {
        self.downscale
    }
}
