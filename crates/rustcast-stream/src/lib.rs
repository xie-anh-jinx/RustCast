//! HTTP/ICY streaming engine, zero-copy broadcast fan-out, and ICY metadata framing.

pub mod hub;

use bytes::{BufMut, Bytes, BytesMut};

pub use hub::{ListenerSubscription, MountHub, MountState};

/// Default interval (in audio bytes) between ICY metadata frames.
pub const DEFAULT_ICY_METAINT: usize = 16_000;

/// Formats an ICY metadata block (`StreamTitle='...';`) padded to a multiple of 16 bytes,
/// prefixed with a single length byte (`length / 16`).
pub fn encode_icy_metadata(stream_title: &str) -> Vec<u8> {
    if stream_title.is_empty() {
        return vec![0];
    }

    let sanitized = stream_title.replace('\'', "");
    let payload = format!("StreamTitle='{sanitized}';");
    let raw_bytes = payload.as_bytes();

    // ICY metadata max length is 255 * 16 = 4080 bytes.
    let truncated_len = raw_bytes.len().min(4080);
    let blocks = truncated_len.div_ceil(16);
    let padded_len = blocks * 16;

    let mut out = Vec::with_capacity(1 + padded_len);
    out.push(blocks as u8);
    out.extend_from_slice(&raw_bytes[..truncated_len]);
    out.resize(1 + padded_len, 0);
    out
}

/// Stateful interleaver that injects ICY metadata blocks every `metaint` audio bytes.
///
/// Only transmits the full `StreamTitle='...';` block when the title changes (or on the
/// first interval); subsequent unchanged intervals emit a single `0x00` byte to save bandwidth.
#[derive(Debug)]
pub struct IcyInterleaver {
    metaint: usize,
    bytes_until_meta: usize,
    last_sent_title: Option<String>,
}

impl IcyInterleaver {
    pub fn new(metaint: usize) -> Self {
        let metaint = metaint.max(1);
        Self {
            metaint,
            bytes_until_meta: metaint,
            last_sent_title: None,
        }
    }

    /// Interleaves `audio_chunk` with ICY metadata frames using `current_title`.
    pub fn push_chunk(&mut self, mut audio_chunk: &[u8], current_title: &str) -> Bytes {
        if audio_chunk.is_empty() {
            return Bytes::new();
        }

        let mut out = BytesMut::with_capacity(audio_chunk.len() + 64);

        while !audio_chunk.is_empty() {
            if audio_chunk.len() < self.bytes_until_meta {
                out.put_slice(audio_chunk);
                self.bytes_until_meta -= audio_chunk.len();
                break;
            }

            let take = self.bytes_until_meta;
            out.put_slice(&audio_chunk[..take]);
            audio_chunk = &audio_chunk[take..];

            let should_send_full = self.last_sent_title.as_deref() != Some(current_title);
            if should_send_full {
                let block = encode_icy_metadata(current_title);
                out.put_slice(&block);
                self.last_sent_title = Some(current_title.to_string());
            } else {
                out.put_u8(0);
            }

            self.bytes_until_meta = self.metaint;
        }

        out.freeze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_title_returns_single_zero_byte() {
        assert_eq!(encode_icy_metadata(""), vec![0]);
    }

    #[test]
    fn encodes_padded_icy_metadata() {
        let block = encode_icy_metadata("Artist - Song");
        let len_byte = block[0] as usize;
        assert_eq!(block.len(), 1 + len_byte * 16);
        assert!(std::str::from_utf8(&block[1..])
            .unwrap()
            .starts_with("StreamTitle='Artist - Song';"));
    }

    #[test]
    fn interleaver_injects_metadata_at_exact_intervals() {
        let mut interleaver = IcyInterleaver::new(8);
        let first = interleaver.push_chunk(b"1234567890", "RustCast - Live");
        // First 8 bytes audio + metadata block + remaining 2 bytes ("90")
        assert_eq!(&first[..8], b"12345678");
        let meta_len = (first[8] as usize) * 16;
        let meta_end = 9 + meta_len;
        let meta_str = std::str::from_utf8(&first[9..meta_end]).unwrap();
        assert!(meta_str.starts_with("StreamTitle='RustCast - Live';"));
        assert_eq!(&first[meta_end..], b"90");

        // Next 6 bytes complete the second 8-byte interval; unchanged title -> 1 zero byte
        let second = interleaver.push_chunk(b"abcdef", "RustCast - Live");
        assert_eq!(&second[..], b"abcdef\0");
    }
}
