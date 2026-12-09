//! `NSEvent` local monitor: sees key events before the window does, so a
//! swallowed event never reaches GPUI. Runs on the main thread.

use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSView};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use super::{OnKey, RawKey, deliver, mac_flags_changed, unsupported};
use crate::PlatformError;

pub(super) struct Hook {
    monitor: Retained<AnyObject>,
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: `monitor` is the object `addLocalMonitor…` returned.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

pub(super) fn start(
    window: RawWindowHandle,
    _display: RawDisplayHandle,
    active: Arc<AtomicBool>,
    on_key: OnKey,
) -> Result<Hook, PlatformError> {
    let RawWindowHandle::AppKit(handle) = window else {
        return Err(unsupported(window));
    };
    if MainThreadMarker::new().is_none() {
        return Err(unsupported("not on the main thread"));
    }
    // SAFETY: the handle comes from a live GPUI window and points to its
    // NSView; retaining keeps the view valid for the monitor's lifetime.
    let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) }
        .ok_or_else(|| unsupported("null NSView"))?;
    let on_key = Mutex::new(on_key);
    let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a valid event for the duration of the call.
        let ev = unsafe { event.as_ref() };
        if !active.load(Ordering::Relaxed) || !in_window(ev, &view) {
            return event.as_ptr();
        }
        let code = ev.keyCode();
        match ev.r#type() {
            NSEventType::KeyDown => deliver(&on_key, RawKey { code, down: true }),
            NSEventType::KeyUp => deliver(&on_key, RawKey { code, down: false }),
            _ => {
                for &down in mac_flags_changed(code, ev.modifierFlags().bits() as u64) {
                    deliver(&on_key, RawKey { code, down });
                }
            }
        }
        ptr::null_mut()
    });
    let mask = NSEventMask::KeyDown | NSEventMask::KeyUp | NSEventMask::FlagsChanged;
    // SAFETY: the handler returns either the event it was given or null.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &handler) }
        .ok_or_else(|| unsupported("addLocalMonitor returned nil"))?;
    Ok(Hook { monitor })
}

/// GPUI's view is a subview of the window's content view, so the event's
/// window is compared, not the content view.
fn in_window(event: &NSEvent, view: &NSView) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    match (event.window(mtm), view.window()) {
        (Some(a), Some(b)) => Retained::as_ptr(&a) == Retained::as_ptr(&b),
        _ => false,
    }
}
