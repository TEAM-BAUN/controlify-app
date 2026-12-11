use controlify_platform::keymap::{
    HID_LEFT_CTRL, HID_LEFT_GUI, HID_RIGHT_CTRL, HID_RIGHT_GUI, hid_from_os, os_key, swap_cmd_ctrl,
};

#[test]
fn swap_is_involution() {
    for h in 0..=0xFFu16 {
        assert_eq!(swap_cmd_ctrl(swap_cmd_ctrl(h)), h);
    }
    assert_eq!(swap_cmd_ctrl(HID_LEFT_CTRL), HID_LEFT_GUI);
    assert_eq!(swap_cmd_ctrl(HID_LEFT_GUI), HID_LEFT_CTRL);
    assert_eq!(swap_cmd_ctrl(HID_RIGHT_CTRL), HID_RIGHT_GUI);
    assert_eq!(swap_cmd_ctrl(HID_RIGHT_GUI), HID_RIGHT_CTRL);
    assert_eq!(swap_cmd_ctrl(0x04), 0x04);
}

#[test]
fn letter_a() {
    let want = if cfg!(target_os = "macos") {
        0x00
    } else if cfg!(target_os = "windows") {
        0x1E
    } else {
        0x26
    };
    assert_eq!(os_key(0x04), Some(want));
}

#[test]
fn arrow_right_is_extended() {
    let want = if cfg!(target_os = "macos") {
        0x7C
    } else if cfg!(target_os = "windows") {
        0xE04D
    } else {
        0x72
    };
    assert_eq!(os_key(0x4F), Some(want));
}

#[test]
fn left_gui() {
    let want = if cfg!(target_os = "macos") {
        0x37
    } else if cfg!(target_os = "windows") {
        0xE05B
    } else {
        0x85
    };
    assert_eq!(os_key(HID_LEFT_GUI), Some(want));
}

#[test]
fn unknown_usage() {
    assert_eq!(os_key(0x00), None);
    assert_eq!(os_key(0xFFFF), None);
    // Power has no macOS code; Lang1 has none on macOS either.
    if cfg!(target_os = "macos") {
        assert_eq!(os_key(0x66), None);
    }
}

#[test]
fn hid_from_os_round_trips() {
    let mut mapped = 0;
    for hid in 0x04..=0xE7u16 {
        if let Some(code) = os_key(hid) {
            mapped += 1;
            // Two usages may share a native code; the reverse must then give
            // a usage that maps to the same code.
            let back = hid_from_os(code).expect("reverse exists");
            assert_eq!(os_key(back), Some(code), "hid {hid:#x}");
        }
    }
    assert!(mapped > 100);
    assert_eq!(hid_from_os(os_key(0x04).unwrap()), Some(0x04));
    assert_eq!(hid_from_os(os_key(0x4F).unwrap()), Some(0x4F));
}
