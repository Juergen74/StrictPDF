//! `ASCIIHexDecode` (ISO 32000-1 §7.4.2).
//!
//! Pairs of hexadecimal digits, white space ignored, ended by `>`. A final
//! odd digit is followed by an implied `0`. Strict like the other decoders:
//! any other byte, a missing end-of-data marker, or anything but white space
//! after it is an error.

use crate::{DecodeError, is_white_space};

const INVALID: fn(&'static str) -> DecodeError = DecodeError::InvalidData;

/// Decodes `encoded`. Output never exceeds `limit` bytes. Also returns the
/// work done, in bytes: input read plus output written, also on failure.
pub fn decode_counted(encoded: &[u8], limit: usize) -> (Result<Vec<u8>, DecodeError>, usize) {
    let mut output = Vec::new();
    let result = run(encoded, limit, &mut output);
    let read = match result {
        Ok(read) | Err((_, read)) => read,
    };
    let work = read.saturating_add(output.len());
    match result {
        Ok(_) => (Ok(output), work),
        Err((error, _)) => (Err(error), work),
    }
}

/// Decodes `encoded`. Output never exceeds `limit` bytes.
pub fn decode(encoded: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    decode_counted(encoded, limit).0
}

/// The input bytes up to and including the end-of-data marker of the data
/// at the start of `data`, which may be followed by other bytes. For inline
/// images (ISO 32000-1 §8.9.7). Does not check the digits.
pub fn data_end(data: &[u8]) -> Result<usize, DecodeError> {
    data.iter()
        .position(|byte| *byte == b'>')
        .map(|at| at + 1)
        .ok_or(INVALID("ASCIIHex data has no end-of-data marker"))
}

/// Returns the bytes read; on failure also the bytes read before it.
fn run(encoded: &[u8], limit: usize, output: &mut Vec<u8>) -> Result<usize, (DecodeError, usize)> {
    let mut high: Option<u8> = None;
    for (at, &byte) in encoded.iter().enumerate() {
        let read = at + 1;
        if byte == b'>' {
            if let Some(high) = high {
                push(output, high << 4, limit).map_err(|e| (e, read))?;
            }
            return crate::only_white_space_after(
                encoded,
                read,
                "data after ASCIIHex end-of-data marker",
            )
            .map_err(|e| (e, read));
        }
        if is_white_space(byte) {
            continue;
        }
        let Some(digit) = hex_value(byte) else {
            return Err((INVALID("ASCIIHex data contains a non-hex byte"), read));
        };
        match high.take() {
            None => high = Some(digit),
            Some(high) => push(output, high << 4 | digit, limit).map_err(|e| (e, read))?,
        }
    }
    Err((
        INVALID("ASCIIHex data has no end-of-data marker"),
        encoded.len(),
    ))
}

fn push(output: &mut Vec<u8>, byte: u8, limit: usize) -> Result<(), DecodeError> {
    crate::push_limited(output, &[byte], limit)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_pairs_white_space_and_odd_digit() {
        assert_eq!(decode(b"48 65\n6C6c 6F>", 10).unwrap(), b"Hello");
        assert_eq!(decode(b"7>", 10).unwrap(), [0x70]);
        assert_eq!(decode(b">", 10).unwrap(), b"");
        assert_eq!(decode(b"41>\r\n ", 10).unwrap(), b"A");
    }

    #[test]
    fn rejects_bad_bytes_missing_marker_and_trailing_data() {
        for data in [&b"4G>"[..], b"41", b"", b"41>x", b"41>>"] {
            assert!(
                matches!(decode(data, 10), Err(DecodeError::InvalidData(_))),
                "{data:?}"
            );
        }
    }

    #[test]
    fn stops_at_the_limit_and_counts_work() {
        assert!(decode(b"414243>", 2).unwrap_err().is_resource_limit());
        let (output, work) = decode_counted(b"4142>\n", 10);
        assert_eq!(output.unwrap(), b"AB");
        assert_eq!(work, 6 + 2);
        let (output, work) = decode_counted(b"41x>", 10);
        assert!(output.is_err());
        assert_eq!(work, 3 + 1);
    }

    #[test]
    fn data_end_includes_the_marker() {
        assert_eq!(data_end(b"41 42>\nEI"), Ok(6));
        assert!(data_end(b"4142").is_err());
    }
}
