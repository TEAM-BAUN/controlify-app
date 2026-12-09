use controlify_net::msg::MonitorInfo;
use controlify_platform::PlatformError;
use controlify_platform::geometry::Rect;
use controlify_platform::monitor::{Capture, Monitor, XcapCapture, list};

#[test]
fn info_uses_stream_size() {
    let m = Monitor {
        id: 3,
        name: "Studio".into(),
        input_rect: Rect {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1440,
        },
        pixel_size: (2560, 1440),
        primary: false,
    };
    assert_eq!(
        m.info(),
        MonitorInfo {
            id: 3,
            name: "Studio".into(),
            width: 2560,
            height: 1440,
            primary: false
        }
    );
}

#[test]
#[ignore = "needs a display"]
fn lists_a_primary_monitor() {
    let monitors = list().unwrap();
    assert_eq!(monitors.iter().filter(|m| m.primary).count(), 1);
    for m in &monitors {
        assert!(m.input_rect.width > 0 && m.input_rect.height > 0);
    }
}

#[test]
#[ignore = "needs a display and Screen Recording permission"]
fn grab_matches_monitor_aspect() {
    let primary = list().unwrap().into_iter().find(|m| m.primary).unwrap();
    let mut capture = XcapCapture::new().unwrap();
    let frame = (0..60)
        .find_map(|_| capture.grab(primary.id).unwrap())
        .expect("a frame within 2 s (move the mouse if the screen is idle)");
    let want = primary.input_rect.width as f32 / primary.input_rect.height as f32;
    let got = frame.width as f32 / frame.height as f32;
    assert!((want - got).abs() / want < 0.01, "{want} vs {got}");
    assert_eq!((frame.width, frame.height), primary.pixel_size);
}

#[test]
#[ignore = "needs a display"]
fn unknown_monitor_is_error() {
    let mut capture = XcapCapture::new().unwrap();
    assert_eq!(
        capture.grab(u32::MAX),
        Err(PlatformError::NoMonitor(u32::MAX))
    );
}

#[test]
#[ignore = "needs a display and Screen Recording permission"]
fn reset_restarts_capture() {
    let primary = list().unwrap().into_iter().find(|m| m.primary).unwrap();
    let mut capture = XcapCapture::new().unwrap();
    assert!(
        (0..60)
            .find_map(|_| capture.grab(primary.id).unwrap())
            .is_some()
    );
    capture.reset();
    // A fresh recorder sends the current screen even when nothing changes.
    assert!(
        (0..60)
            .find_map(|_| capture.grab(primary.id).unwrap())
            .is_some()
    );
}
