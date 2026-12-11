//! XInput2 raw key events on the root window, read on a thread over a
//! separate connection to `$DISPLAY`. Raw events cannot be swallowed; the
//! viewer surface binds no actions, so GPUI ignores the keys.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, Window,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;

use super::{OnKey, RawKey, deliver, unsupported};
use crate::PlatformError;

pub(super) struct Hook {
    conn: Arc<RustConnection>,
    /// Unmapped window of this connection; a message to it wakes the thread.
    wake: Window,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Hook {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // With an empty mask the event goes to the window's creator: us.
        let event = ClientMessageEvent::new(32, self.wake, AtomEnum::NONE, [0u32; 5]);
        let _ = self
            .conn
            .send_event(false, self.wake, EventMask::NO_EVENT, event)
            .map(|_| self.conn.flush());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn x_err(e: impl std::fmt::Display) -> PlatformError {
    PlatformError::Input(format!("raw keys (X11): {e}"))
}

pub(super) fn start(
    _window: RawWindowHandle,
    display: RawDisplayHandle,
    active: Arc<AtomicBool>,
    on_key: OnKey,
) -> Result<Hook, PlatformError> {
    if !matches!(
        display,
        RawDisplayHandle::Xlib(_) | RawDisplayHandle::Xcb(_)
    ) {
        return Err(unsupported(display));
    }
    let (conn, screen) = x11rb::connect(None).map_err(x_err)?;
    let root = conn.setup().roots[screen].root;
    // Raw events need XInput 2.0; 2.1+ also delivers them during grabs.
    conn.xinput_xi_query_version(2, 2)
        .map_err(x_err)?
        .reply()
        .map_err(x_err)?;
    let mask = xinput::EventMask {
        // Master devices only: selecting all devices reports each key twice.
        deviceid: xinput::Device::ALL_MASTER.into(),
        mask: vec![XIEventMask::RAW_KEY_PRESS | XIEventMask::RAW_KEY_RELEASE],
    };
    conn.xinput_xi_select_events(root, &[mask])
        .map_err(x_err)?
        .check()
        .map_err(x_err)?;
    let wake = conn.generate_id().map_err(x_err)?;
    conn.create_window(
        0,
        wake,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new(),
    )
    .map_err(x_err)?
    .check()
    .map_err(x_err)?;

    let conn = Arc::new(conn);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = std::thread::Builder::new()
        .name("raw-keys-x11".into())
        .spawn({
            let (conn, stop, on_key) = (conn.clone(), stop.clone(), Mutex::new(on_key));
            move || run(&conn, &stop, &active, &on_key)
        })
        .map_err(x_err)?;
    Ok(Hook {
        conn,
        wake,
        stop,
        thread: Some(thread),
    })
}

fn run(conn: &RustConnection, stop: &AtomicBool, active: &AtomicBool, on_key: &Mutex<OnKey>) {
    while !stop.load(Ordering::Relaxed) {
        let (event, down) = match conn.wait_for_event() {
            Ok(Event::XinputRawKeyPress(e)) => (e, true),
            Ok(Event::XinputRawKeyRelease(e)) => (e, false),
            Ok(_) => continue,
            Err(e) => {
                log::warn!("raw keys (X11): connection lost: {e}");
                return;
            }
        };
        if active.load(Ordering::Relaxed) {
            let code = event.detail as u16;
            deliver(on_key, RawKey { code, down });
        }
    }
}
