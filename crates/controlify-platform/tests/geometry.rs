use controlify_platform::geometry::{Letterbox, Rect, denormalize, virtual_desk_abs};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn letterbox_pillarbox() {
    let lb = Letterbox::fit((1920, 1080), (1000.0, 1000.0));
    assert!(close(lb.x, 0.0));
    assert!(close(lb.width, 1000.0));
    assert!(close(lb.height, 562.5));
    assert!(close(lb.y, 218.75));
}

#[test]
fn letterbox_round_trip() {
    let lb = Letterbox::fit((1920, 1080), (1000.0, 1000.0));
    let (x, y) = lb.to_normalized(500.0, 500.0).unwrap();
    assert!(close(x, 0.5) && close(y, 0.5));
    assert_eq!(lb.to_normalized(500.0, 100.0), None);
    let (x, y) = lb.to_normalized(0.0, 218.75).unwrap();
    assert!((x - 0.0).abs() < 1e-4 && (y - 0.0).abs() < 1e-4);
    let (x, y) = lb.to_normalized(1000.0, 781.25).unwrap();
    assert!((x - 1.0).abs() < 1e-4 && (y - 1.0).abs() < 1e-4);
}

#[test]
fn denormalize_negative_origin() {
    let r = Rect {
        x: -1920,
        y: -200,
        width: 1920,
        height: 1080,
    };
    assert_eq!(denormalize(&r, 0.0, 0.0), Some((-1920, -200)));
    assert_eq!(denormalize(&r, 1.0, 1.0), Some((-1, 879)));
}

#[test]
fn denormalize_rejects_nan_and_clamps() {
    let r = Rect {
        x: 0,
        y: 0,
        width: 100,
        height: 50,
    };
    assert_eq!(denormalize(&r, f32::NAN, 0.5), None);
    assert_eq!(denormalize(&r, 0.5, f32::INFINITY), None);
    assert_eq!(denormalize(&r, 1.7, -0.3), Some((99, 0)));
}

#[test]
fn virtual_desk_maps_corners() {
    let desk = Rect {
        x: -1920,
        y: 0,
        width: 3840,
        height: 1080,
    };
    assert_eq!(virtual_desk_abs(-1920, 0, &desk), (0, 0));
    assert_eq!(virtual_desk_abs(1919, 1079, &desk), (65535, 65535));
}

#[test]
fn scale_rect_to_physical() {
    use controlify_platform::geometry::scale_rect;
    let logical = Rect {
        x: -960,
        y: 0,
        width: 960,
        height: 540,
    };
    assert_eq!(
        scale_rect(logical, 2.0),
        Rect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080
        }
    );
    assert_eq!(scale_rect(logical, 1.0), logical);
}
