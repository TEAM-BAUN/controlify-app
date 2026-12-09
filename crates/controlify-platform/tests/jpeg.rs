use controlify_platform::PlatformError;
use controlify_platform::frame::Frame;
use controlify_platform::jpeg::{decode, encode};

fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Frame {
    Frame {
        width,
        height,
        rgba: rgba.repeat((width * height) as usize),
    }
}

#[test]
fn round_trip_solid_color() {
    let jpeg = encode(&solid(64, 32, [200, 40, 10, 255]), 90).unwrap();
    let img = decode(&jpeg).unwrap();
    assert_eq!((img.width, img.height), (64, 32));
    assert_eq!(img.pixels.len(), 64 * 32 * 4);
    for px in img.pixels.as_chunks::<4>().0 {
        for (got, want) in px[..3].iter().zip([10u8, 40, 200]) {
            assert!(got.abs_diff(want) <= 8, "pixel {px:?}");
        }
        assert_eq!(px[3], 255);
    }
}

#[test]
fn decode_rejects_garbage() {
    assert!(matches!(
        decode(b"not a jpeg"),
        Err(PlatformError::Decode(_))
    ));
}

#[test]
fn decode_rejects_huge_header() {
    let mut jpeg = encode(&solid(16, 16, [1, 2, 3, 255]), 80).unwrap();
    let sof = jpeg
        .windows(2)
        .position(|w| w == [0xFF, 0xC0])
        .expect("SOF0");
    jpeg[sof + 5..sof + 7].copy_from_slice(&60000u16.to_be_bytes());
    jpeg[sof + 7..sof + 9].copy_from_slice(&60000u16.to_be_bytes());
    assert_eq!(
        decode(&jpeg),
        Err(PlatformError::FrameTooLarge {
            width: 60000,
            height: 60000
        })
    );
}

#[test]
fn downscale_half_averages() {
    let mut rgba = Vec::new();
    for v in [0u8, 100, 100, 200] {
        rgba.extend([v; 4]);
    }
    let small = Frame {
        width: 2,
        height: 2,
        rgba,
    }
    .downscale_half();
    assert_eq!((small.width, small.height), (1, 1));
    assert_eq!(small.rgba, vec![100; 4]);
}
