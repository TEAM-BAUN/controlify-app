//! Manual check for `controlify_platform::rawkeys` (Plan 3, Task 11).
//!
//! `cargo run -p controlify-app --example smoke_keys`
//!
//! Opens a window and starts `RawKeyListener` with `active = true`. Click the
//! window so it has focus, then type. Every key prints one line to the
//! terminal: `down|up  code 0x.. -> hid 0x..` (`hid none` = not in the table).
//! While the window has focus the keys are swallowed (macOS, Windows), so
//! Cmd+Q does not quit: close the window or press Ctrl+C in the terminal.
//!
//! Checklist:
//! - Letters on a Turkish layout: ç ğ ı ö ş ü give their physical positions
//!   (Turkish Q: ğ = HID 0x2F, ü = 0x30, ş = 0x33, i = 0x34, ö = 0x36,
//!   ç = 0x37; ı = 0x0C, the US "i" key).
//! - Left and right modifiers: Shift 0xE1/0xE5, Ctrl 0xE0/0xE4,
//!   Alt/Option 0xE2/0xE6, Cmd/Win 0xE3/0xE7; each press is one down, each
//!   release one up, also while the other side is held.
//! - CapsLock (0x39): down then up on every press (macOS), down/up as
//!   pressed elsewhere.
//! - F-keys F1-F12 (0x3A-0x45; on a Mac keyboard hold Fn if the top row
//!   sends media keys).
//! - Arrows: right 0x4F, left 0x50, down 0x51, up 0x52.
//! - Autorepeat: hold a letter; several downs, one up.
//! - Hold Cmd (macOS) and tap a letter: the letter gives a down and an up
//!   (AppKit sends no key-up to the window while Cmd is held; a missing up
//!   is a stuck key on the remote).
//! - Windows, AltGr on a Turkish layout: a synthetic Left Ctrl down
//!   (code 0x1d, hid 0xe0) comes before Right Alt (0xe038, hid 0xe6).
//! - Windows, Pause vs NumLock: both are scan 0x45; Pause gives code 0x45
//!   (hid 0x48), NumLock gives 0xe045 with the extended bit (hid 0x53).
//! - Windows, Tab and Shift+Tab: both give a down and an up (GPUI binds them).
//! - Clicking another app's window: no lines while it has focus (macOS,
//!   Windows; X11 reads all keys, the app gates them with `active`).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use controlify_platform::keymap::hid_from_os;
use controlify_platform::rawkeys::{RawKey, RawKeyListener};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Window, WindowBounds, WindowOptions, div, px, size};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

struct SmokeKeys {
    _listener: RawKeyListener,
}

impl Render for SmokeKeys {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_4()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child("Focus this window and type; keys print in the terminal.")
    }
}

fn print_key(key: RawKey) {
    let hid = hid_from_os(key.code).map_or("none".to_string(), |h| format!("{h:#04x}"));
    let edge = if key.down { "down" } else { "up  " };
    println!("{edge}  code {:#04x} -> hid {hid}", key.code);
}

fn start_listener(window: &Window) -> RawKeyListener {
    let handle = HasWindowHandle::window_handle(window)
        .expect("window handle")
        .as_raw();
    let display = window.display_handle().expect("display handle").as_raw();
    let listener =
        RawKeyListener::start(handle, display, Arc::new(AtomicBool::new(true)), print_key)
            .expect("raw key listener");
    println!("listening; focus the window and type");
    listener
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(420.), px(160.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let listener = start_listener(window);
            cx.new(|_| SmokeKeys {
                _listener: listener,
            })
        })
        .detach_and_log_err(cx);
    });
}
