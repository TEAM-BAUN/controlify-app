//! Platform layer for Controlify: screen capture, JPEG frames, input
//! injection, clipboard sync, monitors and permission checks.

pub mod clipboard;
pub mod frame;
pub mod geometry;
pub mod input;
pub mod jpeg;
pub mod keymap;
pub mod monitor;
pub mod permissions;
pub mod quality;
pub mod rawkeys;
pub mod streamer;

/// Errors from the operating system glue and the frame codec.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PlatformError {
    #[error("capture failed: {0}")]
    Capture(String),
    #[error("JPEG encode failed: {0}")]
    Encode(String),
    #[error("JPEG decode failed: {0}")]
    Decode(String),
    #[error("frame too large: {width}x{height}")]
    FrameTooLarge { width: u32, height: u32 },
    #[error("input injection failed: {0}")]
    Input(String),
    #[error("clipboard failed: {0}")]
    Clipboard(String),
    #[error("no monitor with id {0}")]
    NoMonitor(u32),
    #[error("not supported here: {0}")]
    Unsupported(String),
}
