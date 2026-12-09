//! Window subclass on the GPUI HWND. Runs on the window's thread.
//!
//! Gap: GPUI's message loop runs its keybindings on `WM_KEYDOWN` and
//! `WM_SYSKEYDOWN` before `DispatchMessageW`, so a keydown that GPUI
//! consumes (gpui-kit `Root` binds Tab and Shift+Tab) never reaches this
//! subclass, while its keyup does.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    IsWindow, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::{OnKey, RawKey, deliver, unsupported, windows_scan_code};
use crate::PlatformError;

struct State {
    active: Arc<AtomicBool>,
    on_key: Mutex<OnKey>,
}

pub(super) struct Hook {
    hwnd: HWND,
    /// Also the subclass id, so two listeners on one window do not collide.
    state: *mut State,
}

impl Drop for Hook {
    fn drop(&mut self) {
        let id = self.state as usize;
        // SAFETY: same window, proc and id as in `start`.
        let removed = unsafe { RemoveWindowSubclass(self.hwnd, Some(subclass_proc), id) };
        // SAFETY: `IsWindow` only reads the handle.
        let window_gone = !unsafe { IsWindow(Some(self.hwnd)) }.as_bool();
        if removed.as_bool() || window_gone {
            // SAFETY: the proc no longer runs, so nothing else uses `state`.
            drop(unsafe { Box::from_raw(self.state) });
        } else {
            // Freeing it while the proc may still run would be a use after free.
            log::warn!("raw keys: RemoveWindowSubclass failed (wrong thread?), state leaked");
        }
    }
}

pub(super) fn start(
    window: RawWindowHandle,
    _display: RawDisplayHandle,
    active: Arc<AtomicBool>,
    on_key: OnKey,
) -> Result<Hook, PlatformError> {
    let RawWindowHandle::Win32(handle) = window else {
        return Err(unsupported(window));
    };
    let hwnd = HWND(handle.hwnd.get() as *mut c_void);
    let state = Box::into_raw(Box::new(State {
        active,
        on_key: Mutex::new(on_key),
    }));
    // SAFETY: `state` stays alive until the subclass is removed in `Drop`.
    let ok =
        unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), state as usize, state as usize) };
    if !ok.as_bool() {
        // SAFETY: the subclass was not installed, so nothing references it.
        drop(unsafe { Box::from_raw(state) });
        return Err(unsupported("SetWindowSubclass failed (wrong thread?)"));
    }
    Ok(Hook { hwnd, state })
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    let down = match msg {
        WM_KEYDOWN | WM_SYSKEYDOWN => true,
        WM_KEYUP | WM_SYSKEYUP => false,
        // SAFETY: forwards the message unchanged, as the subclass API expects.
        _ => return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    };
    // SAFETY: `data` is the `State` box, alive until the subclass is removed.
    let state = unsafe { &*(data as *const State) };
    if !state.active.load(Ordering::Relaxed) {
        // SAFETY: as above.
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    }
    if let Some(code) = windows_scan_code(lparam.0) {
        deliver(&state.on_key, RawKey { code, down });
    }
    LRESULT(0)
}
