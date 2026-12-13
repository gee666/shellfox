use crate::{validation::ensure, ValidationError};

use base64::{engine::general_purpose::STANDARD, Engine};

pub const FILE_CHUNK_BYTES: usize = 192 * 1024;
const MAX_ENCODED_BYTES: usize = FILE_CHUNK_BYTES / 3 * 4;
pub const FILE_TRANSFER_MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub const FILE_TRANSFER_DEFAULT_BYTES: u64 = 256 * 1024 * 1024;
pub const TERMINAL_UPLOAD_DEFAULT_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const FILE_TRANSFER_TTL_MS: u64 = 5 * 60_000;
pub fn transfer_size(value: u64) -> Result<(), ValidationError> {
    ensure(value <= FILE_TRANSFER_MAX_BYTES)
}

/// Canonical RFC 4648 base64, including zero unused padding bits.
pub fn chunk_size(data: &str, allow_empty: bool) -> Result<usize, ValidationError> {
    ensure(
        (allow_empty || !data.is_empty())
            && data.len() <= MAX_ENCODED_BYTES
            && data.len().is_multiple_of(4),
    )?;
    base64_size(data)
}
pub(crate) fn base64_size(data: &str) -> Result<usize, ValidationError> {
    let padding = if data.ends_with("==") {
        2
    } else if data.ends_with('=') {
        1
    } else {
        0
    };
    ensure(data.len().is_multiple_of(4) && data.len() >= padding)?;
    let content = &data.as_bytes()[..data.len() - padding];
    ensure(
        content
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(b)),
    )?;
    if padding == 2 {
        ensure(content.last().is_some_and(|b| b"AQgw".contains(b)))?;
    }
    if padding == 1 {
        ensure(
            content
                .last()
                .is_some_and(|b| b"AEIMQUYcgkosw048".contains(b)),
        )?;
    }
    Ok(data.len() / 4 * 3 - padding)
}

pub fn encode_chunk(bytes: &[u8]) -> Result<String, ValidationError> {
    ensure(bytes.len() <= FILE_CHUNK_BYTES)?;
    Ok(STANDARD.encode(bytes))
}

pub fn decode_chunk(data: &str) -> Result<Vec<u8>, ValidationError> {
    // Bound allocation first. STANDARD checks canonical padding and unused bits.
    ensure(data.len() <= MAX_ENCODED_BYTES)?;
    STANDARD.decode(data).map_err(|_| ValidationError)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_matches_chunk_validation() {
        for data in ["", "Zg==", "Zm8=", "Zm9v", "+/8="] {
            let bytes = decode_chunk(data).unwrap();
            assert_eq!(bytes.len(), chunk_size(data, true).unwrap());
            assert_eq!(encode_chunk(&bytes).unwrap(), data);
        }
        for data in [
            "Zh==", "Zm9=", "Zg", "Zg=", "Z=g=", "Zg==AAAA", "AAAA\n", "-_8=",
        ] {
            assert!(chunk_size(data, true).is_err(), "{data:?}");
            assert!(decode_chunk(data).is_err(), "{data:?}");
        }
        let mut maximum = "AAAA".repeat(FILE_CHUNK_BYTES / 3);
        assert_eq!(decode_chunk(&maximum).unwrap().len(), FILE_CHUNK_BYTES);
        maximum.push_str("AA==");
        assert!(decode_chunk(&maximum).is_err());
    }
}
