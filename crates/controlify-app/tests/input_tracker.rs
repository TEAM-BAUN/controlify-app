use controlify_app::input_tracker::*;
use controlify_net::msg::{MouseButton, Msg};
use gpui_kit::{Modifiers, Point, ScrollDelta, px};

fn key(hid_usage: u16, down: bool) -> Option<Msg> {
    Some(Msg::Key { hid_usage, down })
}

/// Injected downs do not auto-repeat on macOS or Windows, so a held key's
/// repeats are forwarded; one up still releases it.
#[test]
fn key_repeat_forwarded_for_keys_not_modifiers() {
    let mut t = InputTracker::new(false);
    assert_eq!(t.key(0x04, true), key(0x04, true));
    assert_eq!(t.key(0x04, true), key(0x04, true));
    assert_eq!(t.key(0x04, false), key(0x04, false));
    assert_eq!(t.key(0x04, false), None);
    // Modifiers (0xE0..=0xE7) are sent once: the fallback path reports
    // every modifier on each change.
    assert_eq!(t.key(0xE1, true), key(0xE1, true));
    assert_eq!(t.key(0xE1, true), None);
    assert!(t.button(MouseButton::Left, true).is_some());
    assert_eq!(t.button(MouseButton::Left, true), None);
}

#[test]
fn up_without_down_dropped() {
    let mut t = InputTracker::new(false);
    assert_eq!(t.key(0x04, false), None);
    assert_eq!(t.button(MouseButton::Right, false), None);
}

#[test]
fn release_all_lists_every_held_key_and_button() {
    let mut t = InputTracker::new(false);
    t.key(0x05, true);
    t.key(0x04, true);
    t.button(MouseButton::Middle, true);
    t.button(MouseButton::Left, true);
    assert_eq!(
        t.release_all(),
        vec![
            Msg::Key {
                hid_usage: 0x04,
                down: false
            },
            Msg::Key {
                hid_usage: 0x05,
                down: false
            },
            Msg::MouseButton {
                button: MouseButton::Left,
                down: false
            },
            Msg::MouseButton {
                button: MouseButton::Middle,
                down: false
            },
        ]
    );
    assert!(t.release_all().is_empty());
}

#[test]
fn swap_applies_to_held_tracking() {
    let mut t = InputTracker::new(true);
    assert_eq!(t.key(0xE3, true), key(0xE0, true));
    t.set_swap(false);
    assert_eq!(t.key(0xE3, false), key(0xE0, false));
    assert_eq!(t.key(0xE3, false), None);
    t.set_swap(true);
    t.key(0xE0, true);
    t.set_swap(false);
    assert_eq!(
        t.release_all(),
        vec![Msg::Key {
            hid_usage: 0xE3,
            down: false
        }]
    );
}

#[test]
fn fallback_maps_letters_and_named_keys() {
    assert_eq!(fallback_hid("a"), Some(0x04));
    assert_eq!(fallback_hid("z"), Some(0x1D));
    assert_eq!(fallback_hid("1"), Some(0x1E));
    assert_eq!(fallback_hid("0"), Some(0x27));
    assert_eq!(fallback_hid("enter"), Some(0x28));
    assert_eq!(fallback_hid("space"), Some(0x2C));
    assert_eq!(fallback_hid(" "), Some(0x2C));
    assert_eq!(fallback_hid("f1"), Some(0x3A));
    assert_eq!(fallback_hid("f12"), Some(0x45));
    assert_eq!(fallback_hid("f13"), None);
    assert_eq!(fallback_hid("up"), Some(0x52));
    assert_eq!(fallback_hid("pagedown"), Some(0x4E));
    assert_eq!(fallback_hid("\\"), Some(0x31));
    assert_eq!(fallback_hid("ç"), None);
    assert_eq!(fallback_hid("f"), Some(0x09));
    let m = Modifiers {
        control: true,
        platform: true,
        ..Default::default()
    };
    assert_eq!(
        modifier_hids(&m),
        [(0xE0, true), (0xE1, false), (0xE2, false), (0xE3, true)]
    );
}

#[test]
fn scroll_pixels_scaled() {
    // GPUI scroll down = negative y; the injector treats positive as down.
    let d = ScrollDelta::Pixels(Point {
        x: px(0.0),
        y: px(-40.0),
    });
    assert_eq!(scroll_lines(d), (0.0, 2.0));
    let d = ScrollDelta::Lines(Point { x: 1.0, y: -3.0 });
    assert_eq!(scroll_lines(d), (-1.0, 3.0));
}

#[test]
fn default_swap_cases() {
    assert!(default_swap("macos", Some("windows")));
    assert!(default_swap("linux", Some("macos")));
    assert!(!default_swap("macos", Some("macos")));
    assert!(!default_swap("windows", Some("linux")));
    assert!(!default_swap("macos", None));
}

#[test]
fn fallback_maps_shifted_symbols() {
    // Linux/xkb reports the shifted keysym; shift itself comes via modifier_hids.
    for (shifted, base) in [
        ("!", "1"),
        ("@", "2"),
        ("#", "3"),
        ("$", "4"),
        ("%", "5"),
        ("^", "6"),
        ("&", "7"),
        ("*", "8"),
        ("(", "9"),
        (")", "0"),
        ("_", "-"),
        ("+", "="),
        ("{", "["),
        ("}", "]"),
        ("|", "\\"),
        (":", ";"),
        ("\"", "'"),
        ("~", "`"),
        ("<", ","),
        (">", "."),
        ("?", "/"),
    ] {
        assert!(fallback_hid(base).is_some());
        assert_eq!(fallback_hid(shifted), fallback_hid(base), "{shifted}");
    }
    assert_eq!(fallback_hid("A"), Some(0x04));
    assert_eq!(fallback_hid("Z"), Some(0x1D));
}
