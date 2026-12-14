use crate::ObjectLimits;

/// Limits for parsing file structure: indirect objects, streams and
/// cross-reference sections. Defaults match the 0.8 reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StructureLimits {
    pub object: ObjectLimits,
    /// Maximum source size of one indirect object, stream data included.
    pub object_bytes: usize,
    /// Maximum `/Length` of one stream.
    pub stream_bytes: usize,
    /// Highest accepted object number.
    pub object_number: u32,
    /// Highest accepted generation number.
    pub generation: u16,
    pub xref_subsections: usize,
    pub xref_entries: usize,
    pub xref_section_bytes: usize,
    pub trailer_bytes: usize,
    /// How far from the end of the file the `startxref`/`%%EOF` footer may start.
    pub footer_bytes: usize,
    /// Upper bound on `in-use entries × input length` for entry verification.
    pub verification_work: usize,
    /// Maximum number of incremental revisions (cross-reference sections).
    pub revisions: usize,
}

impl Default for StructureLimits {
    fn default() -> Self {
        Self {
            object: ObjectLimits::default(),
            object_bytes: 16 * 1024 * 1024,
            stream_bytes: 16 * 1024 * 1024,
            object_number: u32::MAX,
            generation: u16::MAX,
            xref_subsections: 10_000,
            xref_entries: 100_000,
            xref_section_bytes: 8 * 1024 * 1024,
            trailer_bytes: 1024 * 1024,
            footer_bytes: 4096,
            verification_work: 256 * 1024 * 1024,
            revisions: 256,
        }
    }
}
