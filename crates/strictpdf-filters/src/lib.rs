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

pub mod flate;
mod predictor;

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
}

impl DecodeError {
    /// True when the failure is a limit, not a defect in the data.
    pub fn is_resource_limit(self) -> bool {
        matches!(self, Self::ResourceLimit(_))
    }
}
