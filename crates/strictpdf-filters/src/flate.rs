//! `FlateDecode` (ISO 32000-1 §7.4.4): zlib/deflate with optional predictor.
//!
//! Strict by design: truncated streams, bad checksums and trailing bytes after
//! the zlib stream are all errors, never silently tolerated.

use flate2::{Decompress, FlushDecompress, Status};

use crate::predictor::reverse_predictor_counted;
use crate::{DecodeError, Predictor};

/// Size of the scratch buffer used per decompression step.
pub const CHUNK_BYTES: usize = 8192;

/// Inflates `encoded` and undoes `predictor`. Output never exceeds `limit`.
pub fn decode(encoded: &[u8], predictor: Predictor, limit: usize) -> Result<Vec<u8>, DecodeError> {
    decode_counted(encoded, predictor, limit).0
}

/// As [`decode`], and also returns the work the decode did, in bytes: the
/// input the inflater read, the bytes it inflated and the bytes a predictor
/// wrote (none without one: the inflated data is the output). When decoding
/// fails it is the work done before the failure, so callers can charge what
/// was spent instead of a worst case. Never more than [`max_work_bytes`] for
/// the same input and limit.
pub fn decode_counted(
    encoded: &[u8],
    predictor: Predictor,
    limit: usize,
) -> (Result<Vec<u8>, DecodeError>, usize) {
    let inflate_limit = match intermediate_limit(predictor, limit) {
        Ok(inflate_limit) => inflate_limit,
        Err(error) => return (Err(error), 0),
    };
    let mut inflated = Vec::new();
    let mut sink = |chunk: &[u8]| push(&mut inflated, chunk);
    let (consumed, read) = run_inflate(encoded, inflate_limit, usize::MAX, &mut sink);
    match consumed {
        Err(error) => return (Err(error), read),
        Ok(consumed) if consumed != encoded.len() => {
            let error = DecodeError::InvalidFlate("trailing bytes after zlib stream");
            return (Err(error), read);
        }
        Ok(_) => {}
    }
    let (output, written) = reverse_predictor_counted(inflated, predictor, limit);
    (output, read.saturating_add(written))
}

/// Upper bound on the work [`decode_counted`] reports for an input of
/// `encoded_len` bytes and an output limit: input, inflated data and, with
/// a predictor, its output.
pub fn max_work_bytes(
    encoded_len: usize,
    predictor: Predictor,
    output_limit: usize,
) -> Result<usize, DecodeError> {
    let intermediate = intermediate_limit(predictor, output_limit)?;
    let written = if predictor.mode == 1 { 0 } else { output_limit };
    encoded_len
        .checked_add(intermediate)
        .and_then(|total| total.checked_add(written))
        .ok_or(DecodeError::ResourceLimit("Flate work bound overflow"))
}

/// The largest output limit whose [`max_work_bytes`] fits in `work`, or
/// `None` when not even the input fits. Lets a caller cap a decode by its
/// remaining work budget so the work it then charges can never exceed it.
pub fn output_limit_for_work(
    encoded_len: usize,
    predictor: Predictor,
    work: usize,
) -> Option<usize> {
    let per_output_byte = match predictor {
        p if p.mode == 1 => 1,
        p if p.is_png() => 3,
        _ => 2,
    };
    work.checked_sub(encoded_len)
        .map(|left| left / per_output_byte)
}

fn push(output: &mut Vec<u8>, chunk: &[u8]) -> Result<(), DecodeError> {
    output
        .try_reserve(chunk.len())
        .map_err(|_| DecodeError::ResourceLimit("Flate output allocation failed"))?;
    output.extend_from_slice(chunk);
    Ok(())
}

/// PNG predictors add one tag byte per row, so the inflated data may be
/// larger than the final output; allow up to twice the limit (a row of one
/// byte plus its tag is the worst case).
fn intermediate_limit(predictor: Predictor, limit: usize) -> Result<usize, DecodeError> {
    if predictor.is_png() {
        limit
            .checked_mul(2)
            .ok_or(DecodeError::ResourceLimit("Flate limit overflow"))
    } else {
        Ok(limit)
    }
}

/// Inflates a complete zlib stream. Output never exceeds `limit`.
pub fn inflate(encoded: &[u8], limit: usize) -> Result<Vec<u8>, DecodeError> {
    let (output, consumed) = inflate_prefix(encoded, limit)?;
    if consumed != encoded.len() {
        return Err(DecodeError::InvalidFlate(
            "trailing bytes after zlib stream",
        ));
    }
    Ok(output)
}

/// Inflates the zlib stream at the start of `encoded`, which may be
/// followed by other bytes, and returns the output and the number of input
/// bytes the stream occupies. For data whose end is not declared, such as
/// inline images (ISO 32000-1 §8.9.7). Output never exceeds `limit`.
pub fn inflate_prefix(encoded: &[u8], limit: usize) -> Result<(Vec<u8>, usize), DecodeError> {
    let mut output = Vec::new();
    let consumed = inflate_into(encoded, limit, &mut output)?;
    Ok((output, consumed))
}

/// Inflates into `output`, which keeps what was inflated when this fails.
/// Returns the number of input bytes the zlib stream occupies.
fn inflate_into(encoded: &[u8], limit: usize, output: &mut Vec<u8>) -> Result<usize, DecodeError> {
    let mut sink = |chunk: &[u8]| push(output, chunk);
    run_inflate(encoded, limit, usize::MAX, &mut sink).0
}

/// Finds where the zlib stream at the start of `encoded` ends, as
/// [`inflate_prefix`], without keeping the inflated output. For inline
/// image data, whose end only the compressed stream marks.
///
/// Returns the input bytes the stream occupies, and the work done: input
/// read plus bytes inflated, also when it fails. Stops with
/// [`DecodeError::ResourceLimit`] once the output passes `output_limit` or
/// the work passes `work_limit`; the reported work then exceeds
/// `work_limit` by at most one step ([`CHUNK_BYTES`] in, [`CHUNK_BYTES`]
/// out).
pub fn prefix_extent(
    encoded: &[u8],
    output_limit: usize,
    work_limit: usize,
) -> (Result<usize, DecodeError>, usize) {
    run_inflate(encoded, output_limit, work_limit, &mut |_| Ok(()))
}

/// The inflate loop. `sink` receives the output a chunk at a time. Input is
/// fed at most [`CHUNK_BYTES`] at a time so each step's work is bounded.
fn run_inflate(
    encoded: &[u8],
    limit: usize,
    work_limit: usize,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), DecodeError>,
) -> (Result<usize, DecodeError>, usize) {
    let mut decoder = Decompress::new(true);
    let mut chunk = [0u8; CHUNK_BYTES];
    let mut produced = 0usize;
    let work = |decoder: &Decompress| {
        usize::try_from(decoder.total_in().saturating_add(decoder.total_out()))
            .unwrap_or(usize::MAX)
    };
    loop {
        if work(&decoder) > work_limit {
            let error = DecodeError::ResourceLimit("Flate work limit reached");
            return (Err(error), work(&decoder));
        }
        let before_in = decoder.total_in();
        let before_out = decoder.total_out();
        let Some(remaining_input) = usize::try_from(before_in)
            .ok()
            .and_then(|consumed| encoded.get(consumed..))
        else {
            let error = DecodeError::InvalidFlate("decoder consumed past input");
            return (Err(error), work(&decoder));
        };
        let step_input = remaining_input
            .get(..CHUNK_BYTES)
            .unwrap_or(remaining_input);
        // One byte of headroom so that exceeding the limit is detected.
        let room = limit
            .saturating_sub(produced)
            .saturating_add(1)
            .min(chunk.len());
        let status = match decoder.decompress(step_input, &mut chunk[..room], FlushDecompress::None)
        {
            Ok(status) => status,
            Err(_) => {
                let error = DecodeError::InvalidFlate("malformed zlib stream or checksum");
                return (Err(error), work(&decoder));
            }
        };
        let written = usize::try_from(decoder.total_out() - before_out).unwrap_or(usize::MAX);
        if written > limit.saturating_sub(produced) {
            let error = DecodeError::ResourceLimit("Flate decoded output limit exceeded");
            return (Err(error), work(&decoder));
        }
        if let Err(error) = sink(chunk.get(..written).unwrap_or_default()) {
            return (Err(error), work(&decoder));
        }
        produced += written;
        if status == Status::StreamEnd {
            let consumed = usize::try_from(decoder.total_in()).unwrap_or(usize::MAX);
            return (Ok(consumed), work(&decoder));
        }
        if decoder.total_in() == before_in && decoder.total_out() == before_out {
            let error = DecodeError::InvalidFlate("truncated zlib stream");
            return (Err(error), work(&decoder));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::ZlibEncoder};

    use super::*;

    fn zip(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn predictor(mode: u64, colors: usize, bits: usize, columns: usize) -> Predictor {
        Predictor {
            mode,
            colors,
            bits,
            columns,
        }
    }

    #[test]
    fn inflate_prefix_reports_where_the_stream_ends() {
        let mut data = zip(b"image bytes");
        let length = data.len();
        data.extend_from_slice(b"\nEI Q");
        let (output, consumed) = inflate_prefix(&data, 100).unwrap();
        assert_eq!((output.as_slice(), consumed), (&b"image bytes"[..], length));
        assert!(inflate(&data, 100).is_err());
        assert!(inflate_prefix(&data[..length - 1], 100).is_err());
    }

    #[test]
    fn decode_handles_identity_and_png_at_supported_depths() {
        assert_eq!(
            decode(&zip(b"flate"), Predictor::NONE, 5).unwrap(),
            b"flate"
        );
        for (bits, columns, row_bytes) in [(1, 8, 1), (2, 4, 1), (4, 2, 1), (8, 2, 2), (16, 1, 2)] {
            for mode in 10..=15 {
                let encoded_row = vec![0; row_bytes + 1];
                assert_eq!(
                    decode(
                        &zip(&encoded_row),
                        predictor(mode, 1, bits, columns),
                        row_bytes
                    )
                    .unwrap(),
                    vec![0; row_bytes],
                    "mode {mode}, bit depth {bits}"
                );
            }
        }
    }

    #[test]
    fn decode_counts_the_work_it_did() {
        let none = Predictor::NONE;
        let data = zip(&[7u8; 100]);
        let (output, work) = decode_counted(&data, none, 1000);
        assert_eq!(output.unwrap().len(), 100);
        // Without a predictor the inflated data is the output.
        assert_eq!(work, data.len() + 100);
        assert!(work <= max_work_bytes(data.len(), none, 1000).unwrap());

        // PNG Up, 4 rows of 3 columns: 16 inflated bytes, 12 output bytes.
        let png = predictor(12, 1, 8, 3);
        let rows = zip(&[2, 1, 2, 3, 2, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0]);
        let (output, work) = decode_counted(&rows, png, 1000);
        assert_eq!(output.unwrap().len(), 12);
        assert_eq!(work, rows.len() + 16 + 12);

        // A failure reports what it read before stopping, not the input it
        // never reached.
        let big = zip(&(0..200_000u32)
            .map(|i| (i * 7919 % 251) as u8)
            .collect::<Vec<_>>());
        let (output, work) = decode_counted(&big, none, 10);
        assert!(output.unwrap_err().is_resource_limit());
        assert!(work <= max_work_bytes(big.len(), none, 10).unwrap());
        assert!(work < big.len() / 2, "{work} of {}", big.len());
        let (output, work) = decode_counted(&data[..data.len() - 1], none, 1000);
        assert!(output.is_err());
        assert_eq!(work, data.len() - 1 + 100);
        let mut trailing = data.clone();
        trailing.extend_from_slice(&[0u8; 5000]);
        let (output, work) = decode_counted(&trailing, none, 1000);
        assert!(output.is_err());
        assert_eq!(work, data.len() + 100);

        // A predictor that fails at the third row has written two rows.
        let bad = zip(&[2, 1, 2, 3, 2, 0, 0, 0, 9, 0, 0, 0, 2, 0, 0, 0]);
        let (output, work) = decode_counted(&bad, png, 1000);
        assert!(output.is_err());
        assert_eq!(work, bad.len() + 16 + 6);
    }

    #[test]
    fn prefix_extent_counts_work_and_stops_at_its_limit() {
        let data = zip(&[0u8; 100_000]);
        let mut followed = data.clone();
        followed.extend_from_slice(b"\nEI");
        let (end, work) = prefix_extent(&followed, 1 << 20, usize::MAX);
        assert_eq!(end, Ok(data.len()));
        assert_eq!(work, data.len() + 100_000);
        let (end, exact) = prefix_extent(&followed, 1 << 20, work);
        assert_eq!(exact, work);
        assert_eq!(end, Ok(data.len()));
        let (end, work) = prefix_extent(&followed, 1 << 20, 20_000);
        assert!(end.unwrap_err().is_resource_limit());
        assert!(work > 20_000 && work <= 20_000 + 2 * CHUNK_BYTES);
        let (end, _) = prefix_extent(&followed, 99_999, usize::MAX);
        assert!(end.unwrap_err().is_resource_limit());
        assert!(
            prefix_extent(&data[..data.len() - 1], 1 << 20, usize::MAX)
                .0
                .is_err()
        );
    }

    #[test]
    fn output_limits_for_work_respect_the_bound() {
        let none = Predictor::NONE;
        let png = predictor(12, 1, 8, 3);
        assert_eq!(output_limit_for_work(10, none, 9), None);
        assert_eq!(output_limit_for_work(10, none, 10), Some(0));
        for (p, work) in [(none, 1001), (png, 1001), (png, 12)] {
            let limit = output_limit_for_work(10, p, work).unwrap();
            assert!(max_work_bytes(10, p, limit).unwrap() <= work);
            assert!(max_work_bytes(10, p, limit + 1).unwrap() > work);
        }
    }

    #[test]
    fn zlib_boundaries_and_errors() {
        let encoded = zip(&[0; 1000]);
        assert_eq!(inflate(&encoded, 1000).unwrap(), vec![0; 1000]);
        assert!(matches!(
            inflate(&encoded, 999),
            Err(DecodeError::ResourceLimit(detail)) if detail.contains("limit")
        ));
        for data in [
            vec![],
            vec![0x78],
            vec![0xff, 0xff],
            vec![1, 2, 3, 4],
            encoded[..encoded.len() - 1].to_vec(),
            encoded[..encoded.len() - 4].to_vec(),
        ] {
            assert!(matches!(
                inflate(&data, 2000),
                Err(DecodeError::InvalidFlate(_))
            ));
        }
        let mut checksum = encoded.clone();
        *checksum.last_mut().unwrap() ^= 1;
        assert!(matches!(
            inflate(&checksum, 2000),
            Err(DecodeError::InvalidFlate(detail)) if detail.contains("checksum")
        ));
        let mut trailing = encoded;
        trailing.push(0);
        assert!(matches!(
            inflate(&trailing, 2000),
            Err(DecodeError::InvalidFlate(detail)) if detail.contains("trailing")
        ));
    }

    #[test]
    fn python_zlib_differential_fixture_and_trailing_policy() {
        let encoded = [
            120, 156, 43, 72, 73, 211, 173, 40, 74, 77, 99, 248, 15, 0, 21, 40, 4, 28,
        ];
        assert_eq!(inflate(&encoded, 10).unwrap(), b"pdf-xref\0\xff");
        let mut trailing = encoded.to_vec();
        trailing.extend_from_slice(b"garbage");
        assert!(matches!(
            inflate(&trailing, 100),
            Err(DecodeError::InvalidFlate(detail)) if detail.contains("trailing")
        ));
    }

    #[test]
    fn flushed_blocks_empty_output_and_exact_limits() {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"first").unwrap();
        encoder.flush().unwrap();
        encoder.write_all(b"second").unwrap();
        let encoded = encoder.finish().unwrap();
        assert_eq!(inflate(&encoded, 11).unwrap(), b"firstsecond");
        assert!(matches!(
            inflate(&encoded, 10),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert_eq!(inflate(&zip(b""), 0).unwrap(), b"");
        assert_eq!(
            decode(&zip(b"12345678"), Predictor::NONE, 8).unwrap(),
            b"12345678"
        );
        assert!(matches!(
            inflate(&zip(b"12345678"), 7),
            Err(DecodeError::ResourceLimit(_))
        ));
    }

    #[test]
    fn output_larger_than_one_chunk_is_reassembled() {
        let data: Vec<u8> = (0..3 * CHUNK_BYTES + 17).map(|i| (i % 251) as u8).collect();
        assert_eq!(inflate(&zip(&data), data.len()).unwrap(), data);
        assert!(inflate(&zip(&data), data.len() - 1).is_err());
    }

    #[test]
    fn work_bound_tracks_intermediate_limits_and_overflow() {
        assert_eq!(max_work_bytes(7, Predictor::NONE, 10).unwrap(), 17);
        assert_eq!(max_work_bytes(7, predictor(10, 1, 8, 1), 10).unwrap(), 37);
        assert!(matches!(
            max_work_bytes(0, predictor(10, 1, 8, 1), usize::MAX),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            max_work_bytes(usize::MAX, Predictor::NONE, 1),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            decode(&[], predictor(10, 1, 8, 1), usize::MAX),
            Err(DecodeError::ResourceLimit(detail)) if detail.contains("overflow")
        ));
    }
}
