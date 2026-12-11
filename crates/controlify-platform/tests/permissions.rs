use controlify_platform::permissions::{Capabilities, Limitation, Pane, capabilities_for, granted};

#[test]
fn wayland_is_view_only() {
    assert_eq!(
        capabilities_for("linux", Some("wayland")),
        Capabilities {
            capture: true,
            input: false,
            note: Some(Limitation::WaylandViewOnly)
        }
    );
}

#[test]
fn x11_full() {
    let full = Capabilities {
        capture: true,
        input: true,
        note: None,
    };
    assert_eq!(capabilities_for("linux", Some("x11")), full);
    assert_eq!(capabilities_for("linux", None), full);
}

#[test]
fn windows_notes_uipi() {
    assert_eq!(
        capabilities_for("windows", None),
        Capabilities {
            capture: true,
            input: true,
            note: Some(Limitation::WindowsElevatedWindows)
        }
    );
}

#[test]
fn macos_full() {
    assert_eq!(
        capabilities_for("macos", None),
        Capabilities {
            capture: true,
            input: true,
            note: None
        }
    );
}

#[test]
#[ignore = "queries macOS privacy settings"]
fn granted_returns_without_prompt() {
    println!("screen recording: {}", granted(Pane::ScreenRecording));
    println!("accessibility: {}", granted(Pane::Accessibility));
}
