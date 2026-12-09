//! macOS privacy permissions and per-platform limits shown in the UI.

use crate::PlatformError;

/// A macOS privacy setting the app needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    ScreenRecording,
    Accessibility,
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

#[cfg(target_os = "macos")]
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

/// Whether the permission is granted. Never shows a system prompt.
/// Always `true` outside macOS.
pub fn granted(pane: Pane) -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: both functions take no arguments and only read TCC state.
        unsafe {
            match pane {
                Pane::ScreenRecording => CGPreflightScreenCaptureAccess(),
                Pane::Accessibility => AXIsProcessTrusted(),
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pane;
        true
    }
}

/// Opens the System Settings page for `pane` on macOS; does nothing elsewhere.
pub fn open_settings(pane: Pane) -> Result<(), PlatformError> {
    #[cfg(target_os = "macos")]
    {
        let anchor = match pane {
            Pane::ScreenRecording => "Privacy_ScreenCapture",
            Pane::Accessibility => "Privacy_Accessibility",
        };
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{anchor}");
        std::process::Command::new("open")
            .arg(url)
            .status()
            .map_err(|e| PlatformError::Input(e.to_string()))?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = pane;
    Ok(())
}

/// A platform limit the session window states clearly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limitation {
    /// Wayland: no input injection, the session is view-only.
    WaylandViewOnly,
    /// Windows: no input into elevated windows or the UAC secure desktop.
    WindowsElevatedWindows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub capture: bool,
    pub input: bool,
    pub note: Option<Limitation>,
}

/// What this machine can do when it is the controlled side.
pub fn capabilities() -> Capabilities {
    let session = std::env::var("XDG_SESSION_TYPE").ok();
    capabilities_for(std::env::consts::OS, session.as_deref())
}

/// `os` is `std::env::consts::OS`; `session_type` is `XDG_SESSION_TYPE`.
pub fn capabilities_for(os: &str, session_type: Option<&str>) -> Capabilities {
    match (os, session_type) {
        // enigo's libei backend is experimental; capture is best effort
        // through xcap's portal path.
        ("linux", Some("wayland")) => Capabilities {
            capture: true,
            input: false,
            note: Some(Limitation::WaylandViewOnly),
        },
        ("windows", _) => Capabilities {
            capture: true,
            input: true,
            note: Some(Limitation::WindowsElevatedWindows),
        },
        _ => Capabilities {
            capture: true,
            input: true,
            note: None,
        },
    }
}
