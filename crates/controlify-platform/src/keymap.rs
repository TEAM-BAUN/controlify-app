//! USB HID keyboard usages (the wire format) to the build OS's key codes.
//! The table is Chromium's `keycode_converter_data.inc` via the `keycode` crate.

use std::collections::HashMap;
use std::sync::OnceLock;

use keycode::KeyMap;

/// HID keyboard/keypad usage page.
const KEYBOARD_PAGE: u16 = 0x07;

pub const HID_LEFT_CTRL: u16 = 0xE0;
pub const HID_LEFT_GUI: u16 = 0xE3;
pub const HID_RIGHT_CTRL: u16 = 0xE4;
pub const HID_RIGHT_GUI: u16 = 0xE7;

/// Swaps Ctrl and Cmd/Win on both sides, for shortcuts between macOS and
/// other systems. Every other usage is returned unchanged.
pub fn swap_cmd_ctrl(hid: u16) -> u16 {
    match hid {
        HID_LEFT_CTRL => HID_LEFT_GUI,
        HID_LEFT_GUI => HID_LEFT_CTRL,
        HID_RIGHT_CTRL => HID_RIGHT_GUI,
        HID_RIGHT_GUI => HID_RIGHT_CTRL,
        other => other,
    }
}

/// The key code to inject for `hid` on this OS: macOS CGKeyCode, Windows
/// set-1 scan code (`0xE0xx` for extended keys), X11 keycode.
/// `None` when the table has no code for this OS.
pub fn os_key(hid: u16) -> Option<u16> {
    if hid == 0 {
        return None;
    }
    let map = KeyMap::from_usb_code(KEYBOARD_PAGE, hid).ok()?;
    if cfg!(target_os = "macos") {
        (map.mac != 0xFFFF).then_some(map.mac)
    } else if cfg!(target_os = "windows") {
        (map.win != 0).then_some(map.win)
    } else {
        (map.xkb != 0).then_some(map.xkb)
    }
}

/// Reverse of [`os_key`]: the HID usage for a native key code from a viewer's
/// key listener. `None` for codes outside the keyboard usage range.
pub fn hid_from_os(code: u16) -> Option<u16> {
    static REVERSE: OnceLock<HashMap<u16, u16>> = OnceLock::new();
    REVERSE
        .get_or_init(|| {
            // Reversed, so the lowest usage is inserted last and wins if two usages share a code.
            (0x04..=0xE7u16)
                .rev()
                .filter_map(|hid| os_key(hid).map(|c| (c, hid)))
                .collect()
        })
        .get(&code)
        .copied()
}
