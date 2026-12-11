//! Captured RGBA frames.

/// One captured frame, tightly packed RGBA8. `PartialEq` is the
/// unchanged-frame check (a byte compare of a 1080p frame takes ~1 ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    /// Halves both sides with a 2×2 box average; an odd last row or column is dropped.
    pub fn downscale_half(&self) -> Frame {
        let (w, nw, nh) = (
            self.width as usize,
            (self.width / 2) as usize,
            (self.height / 2) as usize,
        );
        let mut rgba = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            let top = &self.rgba[(2 * y * w) * 4..];
            let bottom = &self.rgba[((2 * y + 1) * w) * 4..];
            for x in 0..nw {
                for c in 0..4 {
                    let i = 8 * x + c;
                    let sum = u16::from(top[i])
                        + u16::from(top[i + 4])
                        + u16::from(bottom[i])
                        + u16::from(bottom[i + 4]);
                    rgba[(y * nw + x) * 4 + c] = (sum / 4) as u8;
                }
            }
        }
        Frame {
            width: nw as u32,
            height: nh as u32,
            rgba,
        }
    }
}
