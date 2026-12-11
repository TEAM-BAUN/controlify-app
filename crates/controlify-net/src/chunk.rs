//! Splits encoded messages into Noise-sized chunks and reassembles them.
//!
//! Chunk layout: `[stream u8][flags u8][payload]`; `flags & 1` marks the last
//! chunk of a message. Chunks of different streams may interleave, so each
//! stream has its own buffer.

use crate::msg::Stream;

/// Payload bytes per chunk; stays under the Noise plaintext limit (65519).
pub const CHUNK_PAYLOAD: usize = 61_440;

const LAST: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChunkError {
    #[error("malformed chunk")]
    Malformed,
    #[error("unknown stream {0}")]
    UnknownStream(u8),
    #[error("message on {0:?} stream exceeds its size limit")]
    TooLarge(Stream),
}

/// Largest reassembled message accepted per stream.
pub fn stream_limit(s: Stream) -> usize {
    match s {
        Stream::Control => 64 * 1024,
        Stream::Clipboard => 1024 * 1024 + 1024,
        Stream::Frame => 32 * 1024 * 1024,
        Stream::File => 64 * 1024,
    }
}

fn stream_from(byte: u8) -> Option<Stream> {
    match byte {
        0 => Some(Stream::Control),
        1 => Some(Stream::Clipboard),
        2 => Some(Stream::Frame),
        3 => Some(Stream::File),
        _ => None,
    }
}

pub fn split(stream: Stream, encoded: &[u8]) -> Vec<Vec<u8>> {
    if encoded.is_empty() {
        return vec![vec![stream as u8, LAST]];
    }
    let parts = encoded.chunks(CHUNK_PAYLOAD);
    let count = parts.len();
    parts
        .enumerate()
        .map(|(i, part)| {
            let mut chunk = Vec::with_capacity(part.len() + 2);
            chunk.push(stream as u8);
            chunk.push(if i + 1 == count { LAST } else { 0 });
            chunk.extend_from_slice(part);
            chunk
        })
        .collect()
}

#[derive(Default)]
pub struct Reassembler {
    buffers: [Vec<u8>; 4],
}

impl Reassembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<(Stream, Vec<u8>)>, ChunkError> {
        let [stream_byte, flags, payload @ ..] = chunk else {
            return Err(ChunkError::Malformed);
        };
        let stream = stream_from(*stream_byte).ok_or(ChunkError::UnknownStream(*stream_byte))?;
        let buf = &mut self.buffers[stream as usize];
        if buf.len() + payload.len() > stream_limit(stream) {
            buf.clear();
            return Err(ChunkError::TooLarge(stream));
        }
        buf.extend_from_slice(payload);
        if flags & LAST == 0 {
            return Ok(None);
        }
        Ok(Some((stream, std::mem::take(buf))))
    }
}
