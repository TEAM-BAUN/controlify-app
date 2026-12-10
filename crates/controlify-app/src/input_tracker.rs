//! Pure viewer-side input mapping: held-key tracking, GPUI key names to HID
//! for the fallback path, scroll units and the Cmd/Ctrl swap default.

use std::collections::{BTreeMap, BTreeSet};

use controlify_net::msg::{MouseButton, Msg};
use controlify_platform::keymap::{HID_LEFT_CTRL, HID_LEFT_GUI, swap_cmd_ctrl};
use gpui_kit::{Modifiers, ScrollDelta};

/// Pixels that make one scroll line.
pub const PIXELS_PER_LINE: f32 = 20.0;

const HID_LEFT_SHIFT: u16 = 0xE1;
const HID_LEFT_ALT: u16 = 0xE2;

fn button_rank(b: &MouseButton) -> u8 {
    match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
    }
}

/// Remembers what the remote side holds down, so an up matches its down,
/// modifier repeats are not forwarded, and everything can be released when
/// focus is lost.
pub struct InputTracker {
    swap: bool,
    /// Viewer usage -> usage sent while it is held, so an up undoes the
    /// down even if `swap` changed in between.
    keys: BTreeMap<u16, u16>,
    buttons: BTreeSet<u8>,
}

impl InputTracker {
    pub fn new(swap_cmd_ctrl: bool) -> Self {
        Self {
            swap: swap_cmd_ctrl,
            keys: BTreeMap::new(),
            buttons: BTreeSet::new(),
        }
    }

    pub fn set_swap(&mut self, swap: bool) {
        self.swap = swap;
    }

    /// A repeated down of a held key is forwarded with the usage its first
    /// down sent: injected downs do not auto-repeat on macOS or Windows, so
    /// held Backspace or arrows would act once. Modifiers (0xE0..=0xE7) are
    /// not repeated. `None` for those and for an up that was never down.
    pub fn key(&mut self, hid: u16, down: bool) -> Option<Msg> {
        let hid_usage = if down {
            if let Some(&sent) = self.keys.get(&hid) {
                return (!(0xE0..=0xE7).contains(&hid)).then_some(Msg::Key {
                    hid_usage: sent,
                    down: true,
                });
            }
            let sent = if self.swap { swap_cmd_ctrl(hid) } else { hid };
            self.keys.insert(hid, sent);
            sent
        } else {
            self.keys.remove(&hid)?
        };
        Some(Msg::Key { hid_usage, down })
    }

    pub fn button(&mut self, b: MouseButton, down: bool) -> Option<Msg> {
        let rank = button_rank(&b);
        let changed = if down {
            self.buttons.insert(rank)
        } else {
            self.buttons.remove(&rank)
        };
        changed.then_some(Msg::MouseButton { button: b, down })
    }

    /// True while any mouse button is down (a drag).
    pub fn buttons_held(&self) -> bool {
        !self.buttons.is_empty()
    }

    /// Key-ups first, then button-ups, for everything held.
    pub fn release_all(&mut self) -> Vec<Msg> {
        let keys = std::mem::take(&mut self.keys)
            .into_values()
            .map(|hid_usage| Msg::Key {
                hid_usage,
                down: false,
            });
        let buttons = std::mem::take(&mut self.buttons)
            .into_iter()
            .map(|r| Msg::MouseButton {
                button: match r {
                    0 => MouseButton::Left,
                    1 => MouseButton::Right,
                    _ => MouseButton::Middle,
                },
                down: false,
            });
        keys.chain(buttons).collect()
    }
}

/// GPUI `Keystroke.key` (as the backends spell it) to a HID usage on a US layout.
pub fn fallback_hid(key: &str) -> Option<u16> {
    let b = key.as_bytes();
    if b.len() == 1 {
        // xkb reports shifted keysyms; map to the base key (Shift is sent separately).
        let c = match b[0] {
            c @ b'A'..=b'Z' => c.to_ascii_lowercase(),
            b'!' => b'1',
            b'@' => b'2',
            b'#' => b'3',
            b'$' => b'4',
            b'%' => b'5',
            b'^' => b'6',
            b'&' => b'7',
            b'*' => b'8',
            b'(' => b'9',
            b')' => b'0',
            b'_' => b'-',
            b'+' => b'=',
            b'{' => b'[',
            b'}' => b']',
            b'|' => b'\\',
            b':' => b';',
            b'"' => b'\'',
            b'~' => b'`',
            b'<' => b',',
            b'>' => b'.',
            b'?' => b'/',
            c => c,
        };
        return match c {
            c @ b'a'..=b'z' => Some(0x04 + u16::from(c - b'a')),
            c @ b'1'..=b'9' => Some(0x1E + u16::from(c - b'1')),
            b'0' => Some(0x27),
            b' ' => Some(0x2C),
            b'-' => Some(0x2D),
            b'=' => Some(0x2E),
            b'[' => Some(0x2F),
            b']' => Some(0x30),
            b'\\' => Some(0x31),
            b';' => Some(0x33),
            b'\'' => Some(0x34),
            b'`' => Some(0x35),
            b',' => Some(0x36),
            b'.' => Some(0x37),
            b'/' => Some(0x38),
            _ => None,
        };
    }
    if let Some(n) = key.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=12).contains(&n).then(|| 0x3A + n - 1);
    }
    Some(match key {
        "enter" => 0x28,
        "escape" => 0x29,
        "backspace" => 0x2A,
        "tab" => 0x2B,
        "space" => 0x2C,
        "insert" => 0x49,
        "home" => 0x4A,
        "pageup" => 0x4B,
        "delete" => 0x4C,
        "end" => 0x4D,
        "pagedown" => 0x4E,
        "right" => 0x4F,
        "left" => 0x50,
        "down" => 0x51,
        "up" => 0x52,
        _ => return None,
    })
}

/// Left Ctrl/Shift/Alt/GUI and whether each is down, for the fallback path.
pub fn modifier_hids(m: &Modifiers) -> [(u16, bool); 4] {
    [
        (HID_LEFT_CTRL, m.control),
        (HID_LEFT_SHIFT, m.shift),
        (HID_LEFT_ALT, m.alt),
        (HID_LEFT_GUI, m.platform),
    ]
}

/// GPUI deltas are content motion (scroll down = negative); the injector wants
/// positive = down/right, so both axes are negated.
pub fn scroll_lines(delta: ScrollDelta) -> (f32, f32) {
    match delta {
        ScrollDelta::Lines(p) => (-p.x, -p.y),
        ScrollDelta::Pixels(p) => (
            -p.x.as_f32() / PIXELS_PER_LINE,
            -p.y.as_f32() / PIXELS_PER_LINE,
        ),
    }
}

/// Swap Cmd/Ctrl by default only between macOS and a known non-macOS peer.
pub fn default_swap(local_os: &str, peer_os: Option<&str>) -> bool {
    peer_os.is_some_and(|p| (local_os == "macos") != (p == "macos"))
}
