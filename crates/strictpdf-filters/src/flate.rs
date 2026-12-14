//! `FlateDecode` (ISO 32000-1 §7.4.4): zlib/deflate with optional predictor.
//!
//! Strict by design: truncated streams, bad checksums and trailing bytes after
//! the zlib stream are all errors, never silently tolerated.

use flate2::{Decompress, FlushDecompress, Status};

use crate::{DecodeError, Predictor, reverse_predictor};

/// Size of the scratch buffer used per decompression step.
pub const CHUNK_BYTES: usize = 8192;

/// Inflates `encoded` and undoes `predictor`. Output never exceeds `limit`.
pub fn decode(encoded: &[u8], predictor: Predictor, limit: usize) -> Result<Vec<u8>, DecodeError> {
    let inflate_limit = intermediate_limit(predictor, limit)?;
    reverse_predictor(inflate(encoded, inflate_limit)?, predictor, limit)
}

/// Upper bound on the bytes [`decode`] touches for a given input and limit:
/// input, intermediate output, final output and one scratch chunk. Callers
/// charge this against their budget *before* decoding.
pub fn estimated_work_bytes(
    encoded_len: usize,
    predictor: Predictor,
    output_limit: usize,
) -> Result<usize, DecodeError> {
    let intermediate = intermediate_limit(predictor, output_limit)?;
    encoded_len
        .checked_add(intermediate)
        .and_then(|total| total.checked_add(output_limit))
        .and_then(|total| total.checked_add(CHUNK_BYTES))
        .ok_or(DecodeError::ResourceLimit(
            "Flate work reservation overflow",
        ))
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
    let mut decoder = Decompress::new(true);
    let mut output = Vec::new();
    let mut chunk = [0u8; CHUNK_BYTES];
    loop {
        let before_in = decoder.total_in();
        let before_out = decoder.total_out();
        let consumed = usize::try_from(before_in)
            .map_err(|_| DecodeError::ResourceLimit("Flate input count exceeds platform"))?;
        let remaining_input = encoded
            .get(consumed..)
            .ok_or(DecodeError::InvalidFlate("decoder consumed past input"))?;
        // One byte of headroom so that exceeding the limit is detected.
        let room = limit
            .saturating_sub(output.len())
            .saturating_add(1)
            .min(chunk.len());
        let status = decoder
            .decompress(remaining_input, &mut chunk[..room], FlushDecompress::None)
            .map_err(|_| DecodeError::InvalidFlate("malformed zlib stream or checksum"))?;
        let written = usize::try_from(decoder.total_out() - before_out)
            .map_err(|_| DecodeError::ResourceLimit("Flate output count exceeds platform"))?;
        if written > limit.saturating_sub(output.len()) {
            return Err(DecodeError::ResourceLimit(
                "Flate decoded output limit exceeded",
            ));
        }
        output
            .try_reserve(written)
            .map_err(|_| DecodeError::ResourceLimit("Flate output allocation failed"))?;
        output.extend_from_slice(chunk.get(..written).unwrap_or_default());
        if status == Status::StreamEnd {
            let consumed = usize::try_from(decoder.total_in())
                .map_err(|_| DecodeError::ResourceLimit("Flate input count exceeds platform"))?;
            return Ok((output, consumed));
        }
        if decoder.total_in() == before_in && decoder.total_out() == before_out {
            return Err(DecodeError::InvalidFlate("truncated zlib stream"));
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
    fn work_estimate_tracks_intermediate_limits_and_overflow() {
        assert_eq!(estimated_work_bytes(7, Predictor::NONE, 10).unwrap(), 8219);
        assert_eq!(
            estimated_work_bytes(7, predictor(10, 1, 8, 1), 10).unwrap(),
            8229
        );
        assert!(matches!(
            estimated_work_bytes(0, predictor(10, 1, 8, 1), usize::MAX),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            estimated_work_bytes(usize::MAX, Predictor::NONE, 1),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            decode(&[], predictor(10, 1, 8, 1), usize::MAX),
            Err(DecodeError::ResourceLimit(detail)) if detail.contains("overflow")
        ));
    }
}
