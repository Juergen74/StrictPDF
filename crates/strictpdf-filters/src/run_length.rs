//! `RunLengthDecode` (ISO 32000-1 §7.4.5).
//!
//! A length byte n of 0 to 127 is followed by n + 1 bytes to copy; 129 to
//! 255 by one byte to repeat 257 - n times; 128 ends the data. Strict: a
//! run cut short, a missing end-of-data byte, or bytes after it are errors.

use crate::DecodeError;

const END: u8 = 128;

const INVALID: fn(&'static str) -> DecodeError = DecodeError::InvalidData;

/// Decodes `encoded`. Output never exceeds `limit` bytes. Also returns the
/// work done, in bytes: input read plus output written, also on failure.
pub fn decode_counted(encoded: &[u8], limit: usize) -> (Result<Vec<u8>, DecodeError>, usize) {
    let mut output = Vec::new();
    let (end, read) = run(encoded, limit, Some(&mut output));
    let work = read.saturating_add(output.len());
    match end {
        Ok(end) if end == encoded.len() => (Ok(output), work),
        Ok(_) => (Err(INVALID("data after RunLength end-of-data byte")), work),
        Err(error) => (Err(error), work),
    }
}

/// Decodes `encoded`. Output never exceeds `limit` bytes.
pub fn decode(encoded: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    decode_counted(encoded, limit).0
}

/// Finds where the run-length data at the start of `encoded` ends: the input
/// bytes up to and including the end-of-data byte. For inline images (ISO
/// 32000-1 §8.9.7). Nothing is expanded, so the work is the bytes read,
/// which is also returned on failure.
pub fn prefix_extent(encoded: &[u8]) -> (Result<usize, DecodeError>, usize) {
    run(encoded, usize::MAX, None)
}

/// Returns where the data ends and the input bytes read. Without `output`
/// only the structure is followed.
fn run(
    encoded: &[u8],
    limit: usize,
    mut output: Option<&mut Vec<u8>>,
) -> (Result<usize, DecodeError>, usize) {
    let mut at = 0usize;
    loop {
        let Some(&length) = encoded.get(at) else {
            return (Err(INVALID("RunLength data has no end-of-data byte")), at);
        };
        at += 1;
        let pushed = match length {
            END => return (Ok(at), at),
            0..END => {
                let count = usize::from(length) + 1;
                let Some(run) = encoded.get(at..at + count) else {
                    let error = INVALID("RunLength literal run is cut short");
                    return (Err(error), encoded.len());
                };
                at += count;
                output
                    .as_deref_mut()
                    .map_or(Ok(()), |output| push(output, run, limit))
            }
            _ => {
                let Some(&byte) = encoded.get(at) else {
                    let error = INVALID("RunLength repeat run is cut short");
                    return (Err(error), at);
                };
                at += 1;
                let count = 257 - usize::from(length);
                output
                    .as_deref_mut()
                    .map_or(Ok(()), |output| push(output, &[byte; 128][..count], limit))
            }
        };
        if let Err(error) = pushed {
            return (Err(error), at);
        }
    }
}

fn push(output: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), DecodeError> {
    crate::push_limited(output, bytes, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_literal_and_repeat_runs() {
        assert_eq!(
            decode(&[2, b'a', b'b', b'c', 254, b'x', 128], 10).unwrap(),
            b"abcxxx"
        );
        assert_eq!(decode(&[129, 0, 128], 200).unwrap(), [0; 128]);
        assert_eq!(decode(&[255, 7, 128], 200).unwrap(), [7, 7]);
        assert_eq!(decode(&[128], 0).unwrap(), b"");
    }

    #[test]
    fn rejects_short_runs_missing_end_and_trailing_data() {
        for data in [&[2, b'a'][..], &[200], &[0, b'a'], &[], &[128, b'\n']] {
            assert!(
                matches!(decode(data, 10), Err(DecodeError::InvalidData(_))),
                "{data:?}"
            );
        }
    }

    #[test]
    fn limits_work_and_extent() {
        assert!(decode(&[129, 0, 128], 127).unwrap_err().is_resource_limit());
        let (output, work) = decode_counted(&[129, 0, 1, b'a', b'b', 128], 200);
        assert_eq!(output.unwrap().len(), 130);
        assert_eq!(work, 6 + 130);
        let (end, work) = prefix_extent(&[129, 0, 1, b'a', b'b', 128, b'\n', b'E', b'I']);
        assert_eq!((end, work), (Ok(6), 6));
        assert!(prefix_extent(&[129, 0]).0.is_err());
    }
}
