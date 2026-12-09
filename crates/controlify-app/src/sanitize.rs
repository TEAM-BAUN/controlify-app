//! Cleans peer-supplied names before they reach any event or screen.

use crate::config::clean_device_name;

/// Shown when a peer's name is empty after cleaning.
pub const UNKNOWN_DEVICE: &str = "Unknown device";

/// Strips control, bidi override/isolate and zero-width characters (a peer
/// could otherwise make "Allow" read backwards), trims and caps at 64 bytes.
pub fn display_name(raw: &str) -> String {
    let kept: String = raw.chars().filter(|&c| !hidden(c)).collect();
    clean_device_name(&kept).unwrap_or_else(|| UNKNOWN_DEVICE.to_owned())
}

fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200D}' | '\u{FEFF}')
}

/// Maps a peer's `os` to the values the UI knows.
pub fn os_name(raw: &str) -> &'static str {
    match raw {
        "macos" => "macos",
        "windows" => "windows",
        "linux" => "linux",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_control_characters() {
        assert_eq!(display_name("a\u{0}b\nc\u{7F}d\u{9B}"), "abcd");
    }

    #[test]
    fn strips_bidi_overrides_and_isolates() {
        let raw: String = ('\u{202A}'..='\u{202E}')
            .chain('\u{2066}'..='\u{2069}')
            .flat_map(|c| [c, 'x'])
            .collect();
        assert_eq!(display_name(&raw), "x".repeat(9));
    }

    #[test]
    fn strips_zero_width_characters() {
        assert_eq!(display_name("a\u{200B}b\u{200C}c\u{200D}d\u{FEFF}"), "abcd");
    }

    #[test]
    fn trims_and_caps_on_char_boundary() {
        assert_eq!(display_name("  Mac  "), "Mac");
        let long = "ğ".repeat(40); // 80 bytes
        let name = display_name(&long);
        assert_eq!(name, "ğ".repeat(32));
    }

    #[test]
    fn empty_falls_back() {
        assert_eq!(display_name(""), UNKNOWN_DEVICE);
        assert_eq!(display_name(" \u{202E}\u{200B}\t "), UNKNOWN_DEVICE);
    }

    #[test]
    fn os_is_whitelisted() {
        assert_eq!(os_name("macos"), "macos");
        assert_eq!(os_name("windows"), "windows");
        assert_eq!(os_name("linux"), "linux");
        assert_eq!(os_name("beos"), "other");
        assert_eq!(os_name("MacOS"), "other");
    }
}
