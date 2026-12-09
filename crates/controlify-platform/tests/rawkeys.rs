use controlify_platform::keymap::os_key;
use controlify_platform::rawkeys::{mac_flags_changed, windows_key_down, windows_scan_code};

// Device-dependent NSEvent modifier bits (NX_DEVICE*KEYMASK).
const L_CTRL: u64 = 0x01;
const L_SHIFT: u64 = 0x02;
const R_SHIFT: u64 = 0x04;
const L_CMD: u64 = 0x08;
const R_CMD: u64 = 0x10;
const L_ALT: u64 = 0x20;
const R_ALT: u64 = 0x40;
const R_CTRL: u64 = 0x2000;
// Device-independent bits that are set alongside them.
const SHIFT: u64 = 1 << 17;
const CAPS: u64 = 1 << 16;

#[test]
fn modifier_down_and_up_follow_the_device_bit() {
    // Left Shift (0x38) pressed, then released.
    assert_eq!(mac_flags_changed(0x38, SHIFT | L_SHIFT), &[true]);
    assert_eq!(mac_flags_changed(0x38, 0), &[false]);
    // Right Shift released while Left Shift is still held: the shared Shift bit
    // stays set, only the right-hand device bit decides.
    assert_eq!(mac_flags_changed(0x3C, SHIFT | L_SHIFT), &[false]);
    assert_eq!(mac_flags_changed(0x3C, SHIFT | L_SHIFT | R_SHIFT), &[true]);
}

#[test]
fn every_modifier_has_its_own_bit() {
    let cases = [
        (0x3B, L_CTRL),
        (0x3E, R_CTRL),
        (0x38, L_SHIFT),
        (0x3C, R_SHIFT),
        (0x3A, L_ALT),
        (0x3D, R_ALT),
        (0x37, L_CMD),
        (0x36, R_CMD),
    ];
    for (code, bit) in cases {
        assert_eq!(mac_flags_changed(code, bit), &[true], "code {code:#x}");
        let others = (L_CTRL | R_CTRL | L_SHIFT | R_SHIFT | L_ALT | R_ALT | L_CMD | R_CMD) & !bit;
        assert_eq!(mac_flags_changed(code, others), &[false], "code {code:#x}");
    }
}

#[test]
fn mac_modifier_codes_match_the_keymap() {
    if !cfg!(target_os = "macos") {
        return;
    }
    // HID 0xE0..=0xE7: LCtrl LShift LAlt LGui RCtrl RShift RAlt RGui.
    let codes = [0x3B, 0x38, 0x3A, 0x37, 0x3E, 0x3C, 0x3D, 0x36];
    for (hid, code) in (0xE0..=0xE7).zip(codes) {
        assert_eq!(os_key(hid), Some(code), "hid {hid:#x}");
    }
}

#[test]
fn caps_lock_sends_down_then_up_on_each_toggle() {
    assert_eq!(mac_flags_changed(0x39, CAPS), &[true, false]);
    assert_eq!(mac_flags_changed(0x39, 0), &[true, false]);
}

#[test]
fn other_flag_changes_send_nothing() {
    // Fn (0x3F) has no device bit in the table.
    assert!(mac_flags_changed(0x3F, 1 << 23).is_empty());
}

#[test]
fn windows_scan_code_from_lparam() {
    // 'A': scan 0x1E, repeat count 1.
    assert_eq!(windows_scan_code(0x001E_0001), Some(0x1E));
    // Right arrow: scan 0x4D with the extended bit (24).
    assert_eq!(windows_scan_code(0x014D_0001), Some(0xE04D));
    // Key-up transition and previous-state bits (31, 30) do not leak in.
    assert_eq!(
        windows_scan_code(0xC01E_0001_u32 as i32 as isize),
        Some(0x1E)
    );
    assert_eq!(
        windows_scan_code(0xC11D_0001_u32 as i32 as isize),
        Some(0xE01D)
    );
    // Injected keys without a scan code are skipped.
    assert_eq!(windows_scan_code(0x0000_0001), None);
    assert_eq!(windows_scan_code(0x0100_0001), None);
}

#[test]
fn windows_key_messages_give_down_or_up() {
    // WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP.
    assert_eq!(windows_key_down(0x0100), Some(true));
    assert_eq!(windows_key_down(0x0101), Some(false));
    assert_eq!(windows_key_down(0x0104), Some(true));
    assert_eq!(windows_key_down(0x0105), Some(false));
    // WM_CHAR, WM_SYSCHAR, WM_NULL and mouse messages are left alone.
    for msg in [0x0102, 0x0106, 0x0000, 0x0201] {
        assert_eq!(windows_key_down(msg), None, "msg {msg:#x}");
    }
}
