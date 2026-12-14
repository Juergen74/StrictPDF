//! Document to verified facts with provenance. Produces observations, never
//! pass/fail judgements, and is independent of any conformance profile.
//!
//! A fact here should make sense to someone who has never heard of PDF/A:
//! "the header declares PDF 1.7", "the file trailer has no `/ID`", "the
//! Catalog's `/Metadata` is a stream". Profiles decide what those mean.
//!
//! See `docs/ARCHITECTURE.md` section 4.5.

mod evidence;
mod file_id;
mod header;
mod metadata;

pub use evidence::{EvidenceRequest, EvidenceSet, FactKind, Facts, Observation, Verifier};
pub use file_id::{FileId, FileIdFact};
pub use header::HeaderFact;
pub use metadata::CatalogMetadataFact;
