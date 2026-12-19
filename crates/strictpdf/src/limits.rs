//! Resource limits for one validation run.

use strictpdf_document::PageTreeLimits;
use strictpdf_parser::StructureLimits;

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
    /// Largest indirect object in the file, stream data included.
    pub object_bytes: usize,
    /// Cross-reference entries of all revisions together: about the number
    /// of objects in the file.
    pub xref_entries: usize,
    /// Revisions: the original file plus its incremental updates.
    pub revisions: usize,
    /// Nodes of the page tree, pages and intermediate nodes together.
    pub page_tree_nodes: usize,
    /// Decoded bytes of embedded files returned with
    /// [`crate::Validator::with_associated_files`], all files together. A
    /// file that would exceed it is listed without its data. Decoding
    /// itself is bounded by [`Limits::decoded_bytes`] and the other
    /// budgets, like the rest of the run.
    pub associated_file_bytes: usize,
}

/// Default for [`Limits::associated_file_bytes`]: 64 MiB.
const ASSOCIATED_FILE_BYTES: usize = 64 * 1024 * 1024;

impl Default for Limits {
    fn default() -> Self {
        let core = strictpdf_core::Limits::default();
        let structure = StructureLimits::default();
        Self {
            work: core.work,
            decoded_bytes: core.decoded_bytes,
            retained_bytes: core.retained_bytes,
            object_bytes: structure.object_bytes,
            xref_entries: structure.xref_entries,
            revisions: structure.revisions,
            page_tree_nodes: PageTreeLimits::default().nodes,
            associated_file_bytes: ASSOCIATED_FILE_BYTES,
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
            object_bytes: usize::MAX,
            xref_entries: usize::MAX,
            revisions: usize::MAX,
            page_tree_nodes: usize::MAX,
            associated_file_bytes: usize::MAX,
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

    pub const fn with_object_bytes(mut self, bytes: usize) -> Self {
        self.object_bytes = bytes;
        self
    }

    pub const fn with_xref_entries(mut self, entries: usize) -> Self {
        self.xref_entries = entries;
        self
    }

    pub const fn with_revisions(mut self, revisions: usize) -> Self {
        self.revisions = revisions;
        self
    }

    pub const fn with_page_tree_nodes(mut self, nodes: usize) -> Self {
        self.page_tree_nodes = nodes;
        self
    }

    pub const fn with_associated_file_bytes(mut self, bytes: usize) -> Self {
        self.associated_file_bytes = bytes;
        self
    }

    /// The parser's structure limits: the named caps on top of its defaults.
    pub(crate) fn structure(&self) -> StructureLimits {
        let mut limits = StructureLimits::default();
        limits.object_bytes = self.object_bytes;
        // A stream cannot be larger than the object that holds it.
        limits.stream_bytes = self.object_bytes;
        limits.xref_entries = self.xref_entries;
        limits.revisions = self.revisions;
        limits
    }

    pub(crate) fn page_tree(&self) -> PageTreeLimits {
        let mut limits = PageTreeLimits::default();
        limits.nodes = self.page_tree_nodes;
        limits
    }

    pub(crate) fn budget(&self) -> strictpdf_core::Limits {
        strictpdf_core::Limits::default()
            .with_work(self.work)
            .with_decoded_bytes(self.decoded_bytes)
            .with_retained_bytes(self.retained_bytes)
    }
}
