use controlify_net::chunk::{CHUNK_PAYLOAD, ChunkError, Reassembler, split};
use controlify_net::msg::Stream;

#[test]
fn split_then_reassemble_large() {
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let chunks = split(Stream::Frame, &data);
    assert_eq!(chunks.len(), 4);
    assert!(chunks.iter().all(|c| c.len() <= CHUNK_PAYLOAD + 2));

    let mut r = Reassembler::new();
    for c in &chunks[..3] {
        assert_eq!(r.push(c), Ok(None));
    }
    assert_eq!(r.push(&chunks[3]), Ok(Some((Stream::Frame, data))));
}

#[test]
fn empty_message_is_single_last_chunk() {
    let chunks = split(Stream::Control, &[]);
    assert_eq!(chunks, vec![vec![Stream::Control as u8, 1]]);
    assert_eq!(
        Reassembler::new().push(&chunks[0]),
        Ok(Some((Stream::Control, vec![])))
    );
}

#[test]
fn interleaved_streams() {
    let file: Vec<u8> = vec![7; CHUNK_PAYLOAD + 10];
    let file_chunks = split(Stream::File, &file);
    assert_eq!(file_chunks.len(), 2);
    let control = split(Stream::Control, b"key");

    let mut r = Reassembler::new();
    assert_eq!(r.push(&file_chunks[0]), Ok(None));
    assert_eq!(
        r.push(&control[0]),
        Ok(Some((Stream::Control, b"key".to_vec())))
    );
    assert_eq!(r.push(&file_chunks[1]), Ok(Some((Stream::File, file))));
}

#[test]
fn oversized_message_rejected() {
    let mut chunk = vec![Stream::Control as u8, 0];
    chunk.extend(vec![0u8; 40_000]);

    let mut r = Reassembler::new();
    assert_eq!(r.push(&chunk), Ok(None));
    // 80_000 bytes buffered > 64 KiB: rejected on this push, before any final chunk.
    assert_eq!(r.push(&chunk), Err(ChunkError::TooLarge(Stream::Control)));
}

#[test]
fn unknown_stream_rejected() {
    assert_eq!(
        Reassembler::new().push(&[9, 1]),
        Err(ChunkError::UnknownStream(9))
    );
}

#[test]
fn empty_chunk_malformed() {
    assert_eq!(Reassembler::new().push(&[]), Err(ChunkError::Malformed));
    assert_eq!(Reassembler::new().push(&[0]), Err(ChunkError::Malformed));
}
