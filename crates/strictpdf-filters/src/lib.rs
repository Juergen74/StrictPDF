//! Bounded stream decoders. Pure functions over bytes; no knowledge of PDF
//! objects. The parser builds [`Predictor`] and other parameters from stream
//! dictionaries and calls in.
//!
//! Every decoder takes an explicit output limit and fails with
//! [`DecodeError::ResourceLimit`] rather than allocating past it.
//! See `docs/ARCHITECTURE.md` section 4.2.
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

pub mod ascii85;
pub mod ascii_hex;
pub mod dct;
pub mod flate;
pub mod lzw;
mod predictor;
pub mod run_length;

pub use predictor::{Predictor, reverse_predictor};

/// Why decoding failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DecodeError {
    /// The output limit or an arithmetic bound was reached.
    ResourceLimit(&'static str),
    /// The compressed data is corrupt, truncated or followed by trailing bytes.
    InvalidFlate(&'static str),
    /// The predictor parameters or predicted rows are invalid.
    InvalidPredictor(&'static str),
    /// The encoded data of another filter is invalid, truncated or
    /// followed by bytes it does not allow.
    InvalidData(&'static str),
}

impl DecodeError {
    /// True when the failure is a limit, not a defect in the data.
    pub fn is_resource_limit(self) -> bool {
        matches!(self, Self::ResourceLimit(_))
    }
}

/// White space as ISO 32000-1 §7.2.2 Table 1 defines it.
pub(crate) fn is_white_space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// `Ok(encoded.len())` when only white space follows `at`.
pub(crate) fn only_white_space_after(
    encoded: &[u8],
    at: usize,
    detail: &'static str,
) -> Result<usize, DecodeError> {
    if encoded
        .get(at..)
        .unwrap_or_default()
        .iter()
        .all(|b| is_white_space(*b))
    {
        Ok(encoded.len())
    } else {
        Err(DecodeError::InvalidData(detail))
    }
}

/// Makes room for `additional` more bytes in `output` without passing `limit`.
pub(crate) fn reserve_limited(
    output: &mut Vec<u8>,
    additional: usize,
    limit: usize,
) -> Result<(), DecodeError> {
    if additional > limit.saturating_sub(output.len()) {
        return Err(DecodeError::ResourceLimit("decoded output limit exceeded"));
    }
    output
        .try_reserve(additional)
        .map_err(|_| DecodeError::ResourceLimit("decoded output allocation failed"))
}

/// Appends `bytes` to `output` without passing `limit`.
pub(crate) fn push_limited(
    output: &mut Vec<u8>,
    bytes: &[u8],
    limit: usize,
) -> Result<(), DecodeError> {
    reserve_limited(output, bytes.len(), limit)?;
    output.extend_from_slice(bytes);
    Ok(())
}

/// PNG predictors add one tag byte per row, so the data before the
/// predictor may be larger than the final output; allow up to twice the
/// limit (a row of one byte plus its tag is the worst case).
pub(crate) fn intermediate_limit(predictor: Predictor, limit: usize) -> Result<usize, DecodeError> {
    if predictor.is_png() {
        limit
            .checked_mul(2)
            .ok_or(DecodeError::ResourceLimit("decode limit overflow"))
    } else {
        Ok(limit)
    }
}

/// Upper bound on the work a Flate or LZW decode reports for an input of
/// `encoded_len` bytes and an output limit: input, expanded data and, with
/// a predictor, its output. Also bounds the other decoders with
/// [`Predictor::NONE`].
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
        .ok_or(DecodeError::ResourceLimit("decode work bound overflow"))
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
