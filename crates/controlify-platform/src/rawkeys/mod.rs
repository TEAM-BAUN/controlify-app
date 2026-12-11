//! Physical keys for the viewer. GPUI drops native key codes, so a per-OS
//! listener reads them next to GPUI: macOS `NSEvent` local monitor, Windows
//! `WH_GETMESSAGE` hook, X11 XInput2 raw events. Codes are in [`os_key`]'s space;
//! [`hid_from_os`] turns them into HID usages.
//!
//! [`os_key`]: crate::keymap::os_key
//! [`hid_from_os`]: crate::keymap::hid_from_os

use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::PlatformError;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(target_os = "macos")]
use self::macos as imp;
#[cfg(target_os = "windows")]
use self::windows as imp;
#[cfg(target_os = "linux")]
use self::x11 as imp;

/// One physical key transition. `code` is a macOS CGKeyCode, a Windows set-1
/// scan code (`0xE0xx` = extended) or an X11 keycode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub code: u16,
    pub down: bool,
}

type OnKey = Box<dyn FnMut(RawKey) + Send>;

/// A running key listener. Dropping it removes the hook. Not `Send` on any
/// OS: it is started and dropped on the window's thread.
pub struct RawKeyListener {
    _hook: imp::Hook,
    _not_send: PhantomData<*const ()>,
}

impl RawKeyListener {
    /// Delivers keys only while `active` is true; while active, swallows them
    /// locally where the OS allows (macOS, Windows). macOS and Windows must be
    /// called on the window's thread; Windows allows one listener per thread.
    /// Wayland, other handles and GPUI test windows give
    /// [`PlatformError::Unsupported`].
    pub fn start(
        window: RawWindowHandle,
        display: RawDisplayHandle,
        active: Arc<AtomicBool>,
        on_key: impl FnMut(RawKey) + Send + 'static,
    ) -> Result<RawKeyListener, PlatformError> {
        let hook = imp::start(window, display, active, Box::new(on_key))?;
        Ok(RawKeyListener {
            _hook: hook,
            _not_send: PhantomData,
        })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod imp {
    use super::*;

    pub(super) struct Hook;

    pub(super) fn start(
        window: RawWindowHandle,
        _: RawDisplayHandle,
        _: Arc<AtomicBool>,
        _: OnKey,
    ) -> Result<Hook, PlatformError> {
        Err(unsupported(window))
    }
}

fn unsupported(what: impl std::fmt::Debug) -> PlatformError {
    PlatformError::Unsupported(format!("raw keys: {what:?}"))
}

/// Calls `on_key` from an OS callback. A panic must not unwind into the OS,
/// and a poisoned lock keeps delivering.
fn deliver(on_key: &Mutex<OnKey>, key: RawKey) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (on_key.lock().unwrap_or_else(PoisonError::into_inner))(key)
    }));
}

/// macOS `FlagsChanged`: the down/up transitions for modifier key `code`
/// given the event's modifier flags. Down or up comes from the
/// device-dependent bit of that key, so the left and right keys are told
/// apart. CapsLock (0x39) toggles, so each change is a full press. Other
/// codes give nothing.
pub fn mac_flags_changed(code: u16, flags: u64) -> &'static [bool] {
    let bit = match code {
        0x39 => return &[true, false],
        0x38 => 0x02,   // Left Shift
        0x3C => 0x04,   // Right Shift
        0x3B => 0x01,   // Left Ctrl
        0x3E => 0x2000, // Right Ctrl
        0x3A => 0x20,   // Left Alt
        0x3D => 0x40,   // Right Alt
        0x37 => 0x08,   // Left Cmd
        0x36 => 0x10,   // Right Cmd
        _ => return &[],
    };
    if flags & bit != 0 { &[true] } else { &[false] }
}

/// Windows key message `lParam`: bits 16..=23 are the scan code, bit 24 marks
/// an extended key (`0xE0xx`). `None` for injected keys without a scan code.
pub fn windows_scan_code(lparam: isize) -> Option<u16> {
    let scan = ((lparam >> 16) & 0xFF) as u16;
    let extended = (lparam >> 24) & 1 != 0;
    (scan != 0).then_some(if extended { 0xE000 | scan } else { scan })
}

/// Windows message `msg`: `Some(true)` for `WM_KEYDOWN`/`WM_SYSKEYDOWN`,
/// `Some(false)` for `WM_KEYUP`/`WM_SYSKEYUP`, `None` for anything else.
pub fn windows_key_down(msg: u32) -> Option<bool> {
    match msg {
        0x0100 | 0x0104 => Some(true),
        0x0101 | 0x0105 => Some(false),
        _ => None,
    }
}
