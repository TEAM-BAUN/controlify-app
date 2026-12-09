//! Coordinate mapping between the viewer's window, the wire's normalized
//! 0..=1 range and a monitor's OS input coordinates.

/// A monitor's bounds in the OS input coordinate space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

const EDGE_EPSILON: f32 = 1e-4;

/// Where a frame is drawn inside a view when its aspect ratio is kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Letterbox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Letterbox {
    /// Fits `content` (pixels) into `view`, centered, keeping the aspect ratio.
    pub fn fit(content: (u32, u32), view: (f32, f32)) -> Letterbox {
        let (cw, ch) = (content.0.max(1) as f32, content.1.max(1) as f32);
        let scale = (view.0 / cw).min(view.1 / ch);
        let (width, height) = (cw * scale, ch * scale);
        Letterbox {
            x: (view.0 - width) / 2.0,
            y: (view.1 - height) / 2.0,
            width,
            height,
        }
    }

    /// Maps a view point to 0..=1 within the image; `None` on the black bars.
    pub fn to_normalized(&self, px: f32, py: f32) -> Option<(f32, f32)> {
        let x = (px - self.x) / self.width;
        let y = (py - self.y) / self.height;
        // Tolerate float error on the exact image edge.
        let inside = |v: f32| (-EDGE_EPSILON..=1.0 + EDGE_EPSILON).contains(&v);
        (inside(x) && inside(y)).then(|| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
    }
}

/// Scales a logical rectangle to physical pixels (Linux HiDPI: xcap reports
/// logical geometry, XTest injects physical pixels).
pub fn scale_rect(rect: Rect, scale: f32) -> Rect {
    let s = |v: f32| (v * scale).round();
    Rect {
        x: s(rect.x as f32) as i32,
        y: s(rect.y as f32) as i32,
        width: s(rect.width as f32) as u32,
        height: s(rect.height as f32) as u32,
    }
}

/// Maps normalized coordinates into `rect`. Non-finite input is rejected,
/// out-of-range input is clamped to the monitor edge.
pub fn denormalize(rect: &Rect, x: f32, y: f32) -> Option<(i32, i32)> {
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let span = |v: f32, len: u32| (v.clamp(0.0, 1.0) * len.saturating_sub(1) as f32).round() as i32;
    Some((rect.x + span(x, rect.width), rect.y + span(y, rect.height)))
}

/// Maps a point to Windows' 0..=65535 absolute range over the virtual desktop
/// (`MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK`).
pub fn virtual_desk_abs(px: i32, py: i32, desk: &Rect) -> (i32, i32) {
    let map = |p: i32, origin: i32, len: u32| {
        let span = i64::from(len.saturating_sub(1).max(1));
        ((i64::from(p) - i64::from(origin)) * 65535 / span).clamp(0, 65535) as i32
    };
    (map(px, desk.x, desk.width), map(py, desk.y, desk.height))
}
