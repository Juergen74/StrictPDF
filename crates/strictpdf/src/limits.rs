//! Resource limits for one validation run.

/// Limits for one validation run. When one is reached, the rules that
/// needed the rest of the work are indeterminate, never passed.
///
/// Every value has a default suitable for untrusted input. Build from
/// [`Limits::default`] and change single values:
///
/// ```
/// let limits = strictpdf::Limits::default().with_work(64 * 1024 * 1024);
/// let validator = strictpdf::Validator::pdfa3b().with_limits(limits);
/// # let _ = validator;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Limits {
    /// Abstract work units for the whole run: bytes read, tokens scanned,
    /// objects visited.
    pub work: u64,
    /// Bytes produced by stream decoding over the whole run.
    pub decoded_bytes: u64,
    /// Bytes held in memory at the same time, beyond the input itself.
    pub retained_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        let core = strictpdf_core::Limits::default();
        Self {
            work: core.work,
            decoded_bytes: core.decoded_bytes,
            retained_bytes: core.retained_bytes,
        }
    }
}

impl Limits {
    /// Effectively unlimited. For trusted input only.
    pub const fn unlimited() -> Self {
        Self {
            work: u64::MAX,
            decoded_bytes: u64::MAX,
            retained_bytes: usize::MAX,
        }
    }

    pub const fn with_work(mut self, work: u64) -> Self {
        self.work = work;
        self
    }

    pub const fn with_decoded_bytes(mut self, bytes: u64) -> Self {
        self.decoded_bytes = bytes;
        self
    }

    pub const fn with_retained_bytes(mut self, bytes: usize) -> Self {
        self.retained_bytes = bytes;
        self
    }

    pub(crate) fn budget(&self) -> strictpdf_core::Limits {
        strictpdf_core::Limits::default()
            .with_work(self.work)
            .with_decoded_bytes(self.decoded_bytes)
            .with_retained_bytes(self.retained_bytes)
    }
}
