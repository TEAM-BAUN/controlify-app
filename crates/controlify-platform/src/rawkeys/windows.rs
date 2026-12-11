//! `WH_GETMESSAGE` hook on the window's thread. It sees each message inside
//! `GetMessageW`, before GPUI's message loop runs its keybindings on
//! `WM_KEYDOWN` (`translate_accelerator`), so bound keys such as Tab are read
//! too, and a swallowed key (rewritten to `WM_NULL`) never reaches GPUI.
//! A window subclass would run after that loop and miss consumed keydowns.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetWindowThreadProcessId, HHOOK, IsChild, MSG, PM_REMOVE, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_GETMESSAGE, WM_NULL,
};

use super::{OnKey, RawKey, deliver, unsupported, windows_key_down, windows_scan_code};
use crate::PlatformError;

struct State {
    hwnd: HWND,
    active: Arc<AtomicBool>,
    on_key: Mutex<OnKey>,
}

thread_local! {
    // The hook proc gets no user data, so its state lives here. One slot:
    // one listener per thread (the app has one remote surface at a time).
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub(super) struct Hook {
    hook: HHOOK,
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: `hook` is the handle `SetWindowsHookExW` returned.
        match unsafe { UnhookWindowsHookEx(self.hook) } {
            // `RawKeyListener` is not `Send`, so this is the hook's thread.
            // Busy only if `on_key` drops its own listener; the slot then stays.
            Ok(()) => STATE.with(|state| {
                if let Ok(mut state) = state.try_borrow_mut() {
                    state.take();
                }
            }),
            // Keeping the slot stops a new listener from joining a live hook.
            Err(e) => log::warn!("raw keys: UnhookWindowsHookEx failed: {e}"),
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
    // SAFETY: both only read the handle and the calling thread.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, None) };
    if thread == 0 || thread != unsafe { GetCurrentThreadId() } {
        return Err(unsupported("not on the window's thread"));
    }
    if STATE.with(|state| state.borrow().is_some()) {
        return Err(unsupported("a listener already runs on this thread"));
    }
    // SAFETY: a thread hook in this process needs no module handle.
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(hook_proc), None, thread) }
        .map_err(|e| unsupported(format!("SetWindowsHookExW: {e}")))?;
    STATE.with(|state| {
        *state.borrow_mut() = Some(State {
            hwnd,
            active,
            on_key: Mutex::new(on_key),
        })
    });
    Ok(Hook { hook })
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // HC_ACTION with PM_REMOVE: the message is leaving the queue. A peek
    // without removal would be seen again later.
    if code >= 0 && wparam.0 == PM_REMOVE.0 as usize {
        // SAFETY: for WH_GETMESSAGE, `lparam` points to the MSG being returned.
        let msg = unsafe { &mut *(lparam.0 as *mut MSG) };
        // `try_borrow`: `on_key` starting or dropping a listener must not panic.
        STATE.with(|state| {
            if let Ok(state) = state.try_borrow()
                && let Some(state) = state.as_ref()
            {
                handle(state, msg);
            }
        });
    }
    // SAFETY: passes the hook call on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn handle(state: &State, msg: &mut MSG) {
    let Some(down) = windows_key_down(msg.message) else {
        return;
    };
    // SAFETY: `IsChild` only reads the handles.
    let ours = msg.hwnd == state.hwnd || unsafe { IsChild(state.hwnd, msg.hwnd) }.as_bool();
    if !ours || !state.active.load(Ordering::Relaxed) {
        return;
    }
    if let Some(code) = windows_scan_code(msg.lParam.0) {
        deliver(&state.on_key, RawKey { code, down });
    }
    msg.message = WM_NULL;
    msg.wParam = WPARAM(0);
    msg.lParam = LPARAM(0);
}
