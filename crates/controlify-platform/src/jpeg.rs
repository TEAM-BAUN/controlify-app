//! JPEG encode on the controlled side, decode to BGRA (GPUI `RenderImage`
//! order) on the viewing side.

use jpeg_encoder::{ColorType, Encoder};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::PlatformError;
use crate::frame::Frame;

/// Largest frame side the viewer accepts. A peer can declare any size in a
/// few header bytes, so this is checked before pixels are allocated.
pub const MAX_FRAME_SIDE: u32 = 8192;

/// A decoded frame, tightly packed BGRA8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bgra {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

pub fn encode(frame: &Frame, quality: u8) -> Result<Vec<u8>, PlatformError> {
    let side =
        |v: u32| u16::try_from(v).map_err(|_| PlatformError::Encode(format!("side {v} too large")));
    let (w, h) = (side(frame.width)?, side(frame.height)?);
    let mut out = Vec::with_capacity(frame.rgba.len() / 8);
    Encoder::new(&mut out, quality)
        .encode(&frame.rgba, w, h, ColorType::Rgba)
        .map_err(|e| PlatformError::Encode(e.to_string()))?;
    Ok(out)
}

pub fn decode(jpeg: &[u8]) -> Result<Bgra, PlatformError> {
    let err = |e: zune_jpeg::errors::DecodeErrors| PlatformError::Decode(e.to_string());
    // Let the decoder parse any u16 size so the cap below reports it as ours.
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::BGRA)
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX));
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    decoder.decode_headers().map_err(err)?;
    let info = decoder
        .info()
        .ok_or_else(|| PlatformError::Decode("no headers".into()))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    if width > MAX_FRAME_SIDE || height > MAX_FRAME_SIDE {
        return Err(PlatformError::FrameTooLarge { width, height });
    }
    let pixels = decoder.decode().map_err(err)?;
    Ok(Bgra {
        width,
        height,
        pixels,
    })
}
