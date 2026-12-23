//! HTTP/ICY streaming mount and metadata formatting for RustCast.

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
}
