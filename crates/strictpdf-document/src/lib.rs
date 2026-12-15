//! Syntax to a resolved, revision-bound document: effective cross-reference
//! view and trailer, object resolution with provenance, the Catalog, stream
//! access, the page tree with inherited attributes and boxes, resources,
//! and the effective version with extensions.
//!
//! Knows nothing about PDF/A. It answers "what does this reference point to
//! in the selected revision, and where did it come from?", and says
//! explicitly when it cannot. Streams can be read raw or decoded. See `docs/ARCHITECTURE.md` section 4.4.
//!
//! Everything starts from a physical [`Inventory`](strictpdf_parser::Inventory)
//! built by the parser: a [`Document`] is a view of one revision of it.
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

mod attributes;
mod catalog;
mod deref;
mod document;
mod pages;
mod resolve;
mod resources;
mod stream;
mod trailer;
mod version;
mod xref;

pub use attributes::{Attribute, AttributeLookup, BoxValue, Inheritable, PageBox, Rect};
pub use catalog::{Catalog, CatalogError, CatalogType};
pub use deref::{Deref, Field, NullCause, ValueRef};
pub use document::{Document, OpenError, OpenOptions, RevisionPolicy};
pub use pages::{NodeKind, PageNode, PageTree, PageTreeLimits, PageTreeProblem};
pub use resolve::{Location, ObjectOrigin, Resolution, ResolvedObject};
pub use resources::{
    CategoryEntries, CategoryLookup, CategoryValue, Discriminator, EntryProblem, ObjectKind,
    ProcSetItem, ResourceCategory, ResourceEntry, Resources, ResourcesError,
};
pub use stream::{DeclaredFilter, Decoded, DecodedStream, FilterChain, StreamAccess};
pub use trailer::{EffectiveTrailer, TrailerEntry, TrailerField};
pub use version::{
    CatalogVersion, DeveloperExtension, EffectiveVersion, ExtensionField, Extensions,
    ExtensionsProblem, PdfVersion,
};
pub use xref::{EffectiveEntry, FreeListCheck, FreeListProblem};

#[cfg(test)]
mod pages_tests;
#[cfg(test)]
mod resources_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod tests;
