//! `LZWDecode` (ISO 32000-1 §7.4.4): variable-length codes of 9 to 12 bits,
//! most significant bit first, with optional predictor.
//!
//! Code 256 clears the table, code 257 ends the data. With `/EarlyChange 1`
//! (the default) the code length grows one code early. Strict: a code that
//! is not yet in the table, a missing end-of-data code, or bytes after the
//! byte that holds it are errors.

use crate::predictor::reverse_predictor_counted;
use crate::{DecodeError, Predictor};

const CLEAR: u16 = 256;
const END: u16 = 257;
const FIRST_ENTRY: usize = 258;
const TABLE_SIZE: usize = 4096;

const INVALID: fn(&'static str) -> DecodeError = DecodeError::InvalidData;

/// LZW parameters from a stream's `DecodeParms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LzwParams {
    /// `/EarlyChange`: true (the default) for 1, false for 0.
    pub early_change: bool,
    pub predictor: Predictor,
}

impl Default for LzwParams {
    fn default() -> Self {
        Self {
            early_change: true,
            predictor: Predictor::NONE,
        }
    }
}

/// Decodes `encoded` and undoes the predictor. Output never exceeds `limit`.
/// Also returns the work done, in bytes: input read, bytes the LZW stage
/// wrote and bytes a predictor wrote, also on failure. Never more than
/// [`crate::max_work_bytes`] for the same input, predictor and limit.
pub fn decode_counted(
    encoded: &[u8],
    params: LzwParams,
    limit: usize,
) -> (Result<Vec<u8>, DecodeError>, usize) {
    let intermediate = match crate::intermediate_limit(params.predictor, limit) {
        Ok(intermediate) => intermediate,
        Err(error) => return (Err(error), 0),
    };
    let mut expanded = Vec::new();
    let (end, read) = run(
        encoded,
        params.early_change,
        intermediate,
        usize::MAX,
        &mut expanded,
    );
    let work = read.saturating_add(expanded.len());
    match end {
        Err(error) => return (Err(error), work),
        Ok(end) if end != encoded.len() => {
            return (Err(INVALID("data after LZW end-of-data code")), work);
        }
        Ok(_) => {}
    }
    let (output, written) = reverse_predictor_counted(expanded, params.predictor, limit);
    (output, work.saturating_add(written))
}

/// As [`decode_counted`], without the work count.
pub fn decode(encoded: &[u8], params: LzwParams, limit: usize) -> Result<Vec<u8>, DecodeError> {
    decode_counted(encoded, params, limit).0
}

/// Finds where the LZW data at the start of `encoded` ends: the input bytes
/// up to and including the byte that holds the end-of-data code. For inline
/// images (ISO 32000-1 §8.9.7). Stops with [`DecodeError::ResourceLimit`]
/// once the expanded data passes `output_limit` or the work passes
/// `work_limit`. Also returns the work done: input read plus bytes expanded,
/// also on failure; it exceeds `work_limit` by at most one code's string.
pub fn prefix_extent(
    encoded: &[u8],
    early_change: bool,
    output_limit: usize,
    work_limit: usize,
) -> (Result<usize, DecodeError>, usize) {
    let mut expanded = Vec::new();
    let (end, read) = run(
        encoded,
        early_change,
        output_limit,
        work_limit,
        &mut expanded,
    );
    (end, read.saturating_add(expanded.len()))
}

/// Expands into `output`. Returns where the data ends (after the byte that
/// holds the end-of-data code) and the input bytes read.
///
/// Table entries point into the output: each entry is the previous string
/// plus the first byte of the next, and that next string follows the
/// previous one in the output, so every entry is a contiguous run of it.
fn run(
    encoded: &[u8],
    early_change: bool,
    limit: usize,
    work_limit: usize,
    output: &mut Vec<u8>,
) -> (Result<usize, DecodeError>, usize) {
    let mut bits = BitReader {
        data: encoded,
        position: 0,
    };
    let early = usize::from(early_change);
    let mut table: Vec<(usize, usize)> = Vec::new();
    let mut previous: Option<(usize, usize)> = None;
    loop {
        if bits.bytes_read().saturating_add(output.len()) > work_limit {
            let error = DecodeError::ResourceLimit("LZW work limit reached");
            return (Err(error), bits.bytes_read());
        }
        let next = FIRST_ENTRY + table.len();
        let width = match next + early {
            ..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
        let Some(code) = bits.read(width) else {
            let error = INVALID("LZW data has no end-of-data code");
            return (Err(error), encoded.len());
        };
        let read = bits.bytes_read();
        let code_index = usize::from(code);
        let (start, length) = match code {
            CLEAR => {
                table.clear();
                previous = None;
                continue;
            }
            END => return (Ok(read), read),
            0..CLEAR => {
                let start = output.len();
                if let Err(error) = push(output, &[code.to_be_bytes()[1]], limit) {
                    return (Err(error), read);
                }
                (start, 1)
            }
            _ => {
                let start = output.len();
                let copied = match (table.get(code_index - FIRST_ENTRY), previous) {
                    (Some(&(from, length)), _) => copy_within(output, from, length, limit),
                    (None, Some((from, length))) if code_index == next => {
                        // The string being defined: previous plus its first byte.
                        copy_within(output, from, length, limit).and_then(|()| {
                            let first = output.get(from).copied().unwrap_or_default();
                            push(output, &[first], limit)
                        })
                    }
                    _ => Err(INVALID("LZW code is not in the table")),
                };
                if let Err(error) = copied {
                    return (Err(error), read);
                }
                (start, output.len() - start)
            }
        };
        if let Some((from, length)) = previous
            && next < TABLE_SIZE
        {
            table.push((from, length + 1));
        }
        previous = Some((start, length));
    }
}

fn push(output: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<(), DecodeError> {
    crate::push_limited(output, bytes, limit)
}

fn copy_within(
    output: &mut Vec<u8>,
    from: usize,
    length: usize,
    limit: usize,
) -> Result<(), DecodeError> {
    crate::reserve_limited(output, length, limit)?;
    output.extend_from_within(from..from + length);
    Ok(())
}

/// Reads codes most significant bit first.
struct BitReader<'a> {
    data: &'a [u8],
    /// In bits.
    position: usize,
}

impl BitReader<'_> {
    fn read(&mut self, width: usize) -> Option<u16> {
        let mut code = 0u16;
        for _ in 0..width {
            let byte = *self.data.get(self.position / 8)?;
            let bit = (byte >> (7 - self.position % 8)) & 1;
            code = code << 1 | u16::from(bit);
            self.position += 1;
        }
        Some(code)
    }

    /// Bytes touched so far, the last one perhaps partly.
    fn bytes_read(&self) -> usize {
        self.position.div_ceil(8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plain LZW encoder (9 to 12 bits, clear when full) for round trips.
    fn encode(data: &[u8], early_change: bool) -> Vec<u8> {
        let early = usize::from(early_change);
        let mut out = Vec::new();
        let (mut acc, mut nbits) = (0u32, 0u32);
        let mut emit = |code: u16, width: usize, out: &mut Vec<u8>| {
            acc = acc << width | u32::from(code);
            nbits += width as u32;
            while nbits >= 8 {
                out.push((acc >> (nbits - 8)) as u8);
                nbits -= 8;
            }
        };
        let width_for = |next: usize| match next + early {
            ..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
        let mut table = std::collections::HashMap::<Vec<u8>, u16>::new();
        let mut next = FIRST_ENTRY;
        emit(CLEAR, 9, &mut out);
        let mut current: Vec<u8> = Vec::new();
        for &byte in data {
            let mut extended = current.clone();
            extended.push(byte);
            if extended.len() == 1 || table.contains_key(&extended) {
                current = extended;
                continue;
            }
            let code = if current.len() == 1 {
                u16::from(current[0])
            } else {
                table[&current]
            };
            emit(code, width_for(next - 1), &mut out);
            if next < TABLE_SIZE {
                table.insert(extended, next as u16);
                next += 1;
            }
            if next + early >= TABLE_SIZE {
                emit(CLEAR, width_for(next - 1), &mut out);
                table.clear();
                next = FIRST_ENTRY;
            }
            current = vec![byte];
        }
        if !current.is_empty() {
            let code = if current.len() == 1 {
                u16::from(current[0])
            } else {
                table[&current]
            };
            emit(code, width_for(next - 1), &mut out);
            if next < TABLE_SIZE {
                next += 1;
            }
        }
        emit(END, width_for(next - 1), &mut out);
        if nbits > 0 {
            out.push((acc << (8 - nbits)) as u8);
        }
        out
    }

    fn params(early_change: bool) -> LzwParams {
        LzwParams {
            early_change,
            predictor: Predictor::NONE,
        }
    }

    #[test]
    fn iso_32000_example() {
        // ISO 32000-1 §7.4.4.2: 45 45 45 45 45 65 45 45 45 66 with
        // EarlyChange 1 encodes as 80 0B 60 50 22 0C 0C 85 01.
        let encoded = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
        assert_eq!(
            decode(&encoded, params(true), 100).unwrap(),
            [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]
        );
    }

    #[test]
    fn round_trips_across_code_widths_and_clears() {
        let mut data: Vec<u8> = (0..20_000u32).map(|i| (i * 7919 % 251) as u8).collect();
        data.extend(std::iter::repeat_n(b'a', 5000));
        data.extend((0..30_000u32).map(|i| (i / 3 % 256) as u8));
        for early in [true, false] {
            let encoded = encode(&data, early);
            assert_eq!(
                decode(&encoded, params(early), data.len()).unwrap(),
                data,
                "early change {early}"
            );
        }
        assert_eq!(decode(&encode(b"", true), params(true), 0).unwrap(), b"");
        assert_eq!(decode(&encode(b"x", true), params(true), 1).unwrap(), b"x");
    }

    #[test]
    fn rejects_unknown_codes_missing_end_and_trailing_data() {
        // CLEAR then code 300 (not in the table).
        let unknown = [0x80, 0x4B, 0x00];
        assert!(matches!(
            decode(&unknown, params(true), 100),
            Err(DecodeError::InvalidData(_))
        ));
        let encoded = encode(b"hello hello hello", true);
        assert!(decode(&encoded[..encoded.len() - 2], params(true), 100).is_err());
        let mut trailing = encoded.clone();
        trailing.push(b'\n');
        assert!(matches!(
            decode(&trailing, params(true), 100),
            Err(DecodeError::InvalidData(detail)) if detail.contains("after")
        ));
    }

    #[test]
    fn limits_work_and_extent() {
        let data = vec![b'q'; 10_000];
        let encoded = encode(&data, true);
        assert!(
            decode(&encoded, params(true), 9_999)
                .unwrap_err()
                .is_resource_limit()
        );
        let (output, work) = decode_counted(&encoded, params(true), 10_000);
        assert_eq!(output.unwrap().len(), 10_000);
        assert_eq!(work, encoded.len() + 10_000);
        assert!(work <= crate::max_work_bytes(encoded.len(), Predictor::NONE, 10_000).unwrap());

        let mut followed = encoded.clone();
        followed.extend_from_slice(b"\nEI Q");
        let (end, work) = prefix_extent(&followed, true, 10_000, usize::MAX);
        assert_eq!(end, Ok(encoded.len()));
        assert_eq!(work, encoded.len() + 10_000);
        let (end, exact) = prefix_extent(&followed, true, 10_000, work);
        assert_eq!((end, exact), (Ok(encoded.len()), work));
        let (end, work) = prefix_extent(&followed, true, 10_000, 2_000);
        assert!(end.unwrap_err().is_resource_limit());
        assert!(work > 2_000 && work < 2_000 + 200, "{work}");
        assert!(
            prefix_extent(&followed, true, 100, usize::MAX)
                .0
                .unwrap_err()
                .is_resource_limit()
        );
    }

    #[test]
    fn png_predictor_after_lzw() {
        let rows = [2, 1, 2, 3, 2, 0, 0, 0];
        let lzw = LzwParams {
            early_change: true,
            predictor: Predictor {
                mode: 12,
                colors: 1,
                bits: 8,
                columns: 3,
            },
        };
        let (output, work) = decode_counted(&encode(&rows, true), lzw, 100);
        assert_eq!(output.unwrap(), [1, 2, 3, 1, 2, 3]);
        assert_eq!(work, encode(&rows, true).len() + 8 + 6);
    }
}
