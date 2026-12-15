//! `ASCII85Decode` (ISO 32000-1 §7.4.3).
//!
//! Groups of five characters `!`..`u` encode four bytes in base 85, `z`
//! stands for four zero bytes, white space is ignored and `~>` ends the
//! data. A final partial group of n characters (2 to 4) yields n - 1 bytes.
//! Strict: any other byte, a `z` inside a group, a group above 2^32 - 1, a
//! final group of one character, a missing `~>`, or anything but white space
//! after it is an error.

use crate::{DecodeError, is_white_space};

const INVALID: fn(&'static str) -> DecodeError = DecodeError::InvalidData;

/// Decodes `encoded`. Output never exceeds `limit` bytes. Also returns the
/// work done, in bytes: input read plus output written, also on failure.
pub fn decode_counted(encoded: &[u8], limit: usize) -> (Result<Vec<u8>, DecodeError>, usize) {
    let mut output = Vec::new();
    let (result, read) = run(encoded, limit, &mut output);
    let work = read.saturating_add(output.len());
    (result.map(|()| output), work)
}

/// Decodes `encoded`. Output never exceeds `limit` bytes.
pub fn decode(encoded: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    decode_counted(encoded, limit).0
}

/// The input bytes up to and including the `~>` that ends the data at the
/// start of `data`, which may be followed by other bytes. For inline images
/// (ISO 32000-1 §8.9.7). Does not check the characters.
pub fn data_end(data: &[u8]) -> Result<usize, DecodeError> {
    data.windows(2)
        .position(|pair| pair == b"~>")
        .map(|at| at + 2)
        .ok_or(INVALID("ASCII85 data has no end-of-data marker"))
}

/// Decodes into `output`; returns the result and the input bytes read.
fn run(encoded: &[u8], limit: usize, output: &mut Vec<u8>) -> (Result<(), DecodeError>, usize) {
    let mut group = [0u8; 5];
    let mut filled = 0usize;
    let mut at = 0usize;
    while let Some(&byte) = encoded.get(at) {
        at += 1;
        match byte {
            b'~' => {
                if encoded.get(at) != Some(&b'>') {
                    return (Err(INVALID("ASCII85 ~ is not followed by >")), at);
                }
                at += 1;
                if filled == 1 {
                    return (Err(INVALID("ASCII85 final group has one character")), at);
                }
                if filled > 1 {
                    group[filled..].fill(b'u' - b'!');
                    let Some(bytes) = word(group) else {
                        return (Err(INVALID("ASCII85 group exceeds 2^32 - 1")), at);
                    };
                    if let Err(error) = push(output, &bytes[..filled - 1], limit) {
                        return (Err(error), at);
                    }
                }
                let rest = crate::only_white_space_after(
                    encoded,
                    at,
                    "data after ASCII85 end-of-data marker",
                );
                return (rest.map(|_| ()), at);
            }
            b'z' if filled == 0 => {
                if let Err(error) = push(output, &[0; 4], limit) {
                    return (Err(error), at);
                }
            }
            b'!'..=b'u' => {
                group[filled] = byte - b'!';
                filled += 1;
                if filled == 5 {
                    filled = 0;
                    let Some(bytes) = word(group) else {
                        return (Err(INVALID("ASCII85 group exceeds 2^32 - 1")), at);
                    };
                    if let Err(error) = push(output, &bytes, limit) {
                        return (Err(error), at);
                    }
                }
            }
            _ if is_white_space(byte) => {}
            b'z' => return (Err(INVALID("ASCII85 z inside a group")), at),
            _ => return (Err(INVALID("ASCII85 data contains an invalid byte")), at),
        }
    }
    (Err(INVALID("ASCII85 data has no end-of-data marker")), at)
}

/// The four bytes of a group of five base-85 digits, or `None` above 2^32 - 1.
fn word(group: [u8; 5]) -> Option<[u8; 4]> {
    let value = group
        .iter()
        .fold(0u64, |value, digit| value * 85 + u64::from(*digit));
    u32::try_from(value).ok().map(u32::to_be_bytes)
}

fn push(output: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), DecodeError> {
    crate::push_limited(output, bytes, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_groups_zeros_and_partial_groups() {
        // "Man " and "sure" from the Ascii85 reference examples.
        assert_eq!(decode(b"9jqo^F*2M7~>", 10).unwrap(), b"Man sure");
        assert_eq!(decode(b"9jq\no^ F*2M7 ~>\n", 10).unwrap(), b"Man sure");
        assert_eq!(decode(b"z~>", 10).unwrap(), [0; 4]);
        assert_eq!(decode(b"9jqo^z~>", 10).unwrap(), b"Man \0\0\0\0");
        // Partial groups of 2, 3 and 4 characters.
        assert_eq!(decode(b"9`~>", 10).unwrap(), b"M");
        assert_eq!(decode(b"9jn~>", 10).unwrap(), b"Ma");
        assert_eq!(decode(b"9jqo~>", 10).unwrap(), b"Man");
        assert_eq!(decode(b"~>", 10).unwrap(), b"");
        assert_eq!(decode(b"s8W-!~>", 10).unwrap(), [0xff; 4]);
    }

    #[test]
    fn rejects_invalid_data() {
        for data in [
            &b"9jqo^"[..],
            b"9~>",
            b"9jzqo~>",
            b"s8W-\"~>",
            b"9jqo^v~>",
            b"9jqo^~x",
            b"9jqo^~>x",
            b"<~9jqo^~>",
        ] {
            assert!(
                matches!(decode(data, 10), Err(DecodeError::InvalidData(_))),
                "{data:?}"
            );
        }
    }

    #[test]
    fn stops_at_the_limit_and_counts_work() {
        assert!(decode(b"9jqo^F*2M7~>", 7).unwrap_err().is_resource_limit());
        assert!(decode(b"zz~>", 7).unwrap_err().is_resource_limit());
        let (output, work) = decode_counted(b"9jqo^~>", 10);
        assert_eq!(output.unwrap(), b"Man ");
        assert_eq!(work, 7 + 4);
    }

    #[test]
    fn data_end_includes_the_marker() {
        assert_eq!(data_end(b"9jqo^~>\nEI"), Ok(7));
        assert!(data_end(b"9jqo^").is_err());
    }
}
