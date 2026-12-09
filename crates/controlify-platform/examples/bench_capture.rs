//! Measures capture, encode and decode times on this machine (plan Task 1 gate).
//!
//! Run: `cargo run --release -p controlify-platform --example bench_capture`

use std::time::{Duration, Instant};

use jpeg_encoder::{ColorType, Encoder};
use xcap::Monitor;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use xcap::{OutputSize, VideoRecorderOptions};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

const RUNS: usize = 30;

fn stats(mut d: Vec<Duration>) -> String {
    d.sort();
    let ms = |x: Duration| x.as_secs_f64() * 1000.0;
    format!(
        "median {:.1} ms, p90 {:.1} ms",
        ms(d[d.len() / 2]),
        ms(d[d.len() * 9 / 10])
    )
}

fn half(rgba: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = (w / 2, h / 2);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..4 {
                let p = |dx: u32, dy: u32| {
                    rgba[(((2 * y + dy) * w + 2 * x + dx) * 4 + c) as usize] as u32
                };
                out[((y * nw + x) * 4 + c) as usize] =
                    ((p(0, 0) + p(1, 0) + p(0, 1) + p(1, 1)) / 4) as u8;
            }
        }
    }
    (out, nw, nh)
}

fn encode(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    Encoder::new(&mut out, 70)
        .encode(rgba, w as u16, h as u16, ColorType::Rgba)
        .expect("encode");
    out
}

fn decode(jpeg: &[u8]) -> Vec<u8> {
    let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGRA);
    JpegDecoder::new_with_options(ZCursor::new(jpeg), opts)
        .decode()
        .expect("decode")
}

fn main() {
    let monitors = Monitor::all().expect("list monitors");
    for m in &monitors {
        println!(
            "monitor id={} name={:?} x={} y={} w={} h={} scale={} primary={} rotation={}",
            m.id().unwrap(),
            m.name().unwrap_or_default(),
            m.x().unwrap(),
            m.y().unwrap(),
            m.width().unwrap(),
            m.height().unwrap(),
            m.scale_factor().unwrap(),
            m.is_primary().unwrap(),
            m.rotation().unwrap_or_default(),
        );
    }
    let primary = monitors
        .iter()
        .find(|m| m.is_primary().unwrap_or(false))
        .unwrap_or(&monitors[0]);

    let (mut cap, mut enc, mut enc_half, mut dec) = (vec![], vec![], vec![], vec![]);
    let mut size = (0, 0, 0);
    for _ in 0..RUNS {
        let t = Instant::now();
        let img = primary.capture_image().expect("capture");
        cap.push(t.elapsed());
        let (w, h) = img.dimensions();
        let rgba = img.into_raw();

        let t = Instant::now();
        let full = encode(&rgba, w, h);
        enc.push(t.elapsed());

        let t = Instant::now();
        let (small, sw, sh) = half(&rgba, w, h);
        let jpeg = encode(&small, sw, sh);
        enc_half.push(t.elapsed());

        let t = Instant::now();
        decode(&full);
        dec.push(t.elapsed());
        size = (w, h, jpeg.len());
        let _ = full.len();
    }
    println!("frame {}x{} (half-size jpeg {} B)", size.0, size.1, size.2);
    println!("capture        : {}", stats(cap));
    println!("encode q70     : {}", stats(enc));
    println!("half+encode q70: {}", stats(enc_half));
    println!("decode BGRA    : {}", stats(dec));

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    stream(primary);
}

// xcap's recorder with options exists on macOS and Windows only; Linux polls.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn stream(primary: &Monitor) {
    // Streaming path: ScreenCaptureKit / DXGI scale to logical size on the GPU.
    let opts = VideoRecorderOptions::default()
        .fps(30)
        .output_size(OutputSize::Logical);
    let (rec, rx) = primary
        .video_recorder_with_options(opts)
        .expect("video recorder");
    rec.start().expect("start recorder");
    let (mut gaps, mut enc_rec) = (vec![], vec![]);
    let start = Instant::now();
    let mut last = Instant::now();
    let mut dims = (0, 0);
    while start.elapsed() < Duration::from_secs(5) {
        let Ok(frame) = rx.recv_timeout(Duration::from_millis(500)) else {
            continue;
        };
        gaps.push(last.elapsed());
        last = Instant::now();
        dims = (frame.width, frame.height);
        let t = Instant::now();
        encode(&frame.raw, frame.width, frame.height);
        enc_rec.push(t.elapsed());
    }
    rec.stop().expect("stop recorder");
    println!(
        "recorder frames in 5 s: {} at {}x{}",
        gaps.len(),
        dims.0,
        dims.1
    );
    if gaps.len() > 1 {
        println!("recorder gap   : {}", stats(gaps));
        println!("recorder enc   : {}", stats(enc_rec));
    }
}
