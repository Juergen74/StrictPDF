//! Bytes to syntactic PDF structures: lexer, objects, xref tables and streams,
//! object streams, incremental revisions and the physical object inventory.
//!
//! Knows nothing about document semantics or PDF/A. See `docs/ARCHITECTURE.md` section 4.3.
//!
//! Contents: the [`lexer`], the object [`Parser`], the file header,
//! indirect objects and streams ([`parse_indirect_object`]), classic
//! cross-reference sections with trailer and footer ([`parse_xref_section`]),
//! cross-reference streams ([`parse_xref_stream`]), object streams
//! ([`parse_object_stream`]), incremental revisions ([`parse_revisions`]),
//! linearized files ([`MainSection`], [`Linearization`]), the physical
//! inventory of the whole file ([`build_inventory`]) and the content-stream
//! tokenizer ([`content`]).
//!
//! Internal to StrictPDF: this crate makes no stability promise. Use the
//! `strictpdf` crate, whose API is kept stable from 1.0.

pub mod content;
mod decode;
mod error;
mod inventory;
pub mod lexer;
mod limits;
mod object;
mod object_stream;
mod parser;
mod structure;
mod xref;
mod xref_stream;

pub use decode::{flate_predictor, lzw_parameters};
pub use error::{SyntaxError, SyntaxErrorKind};
pub use inventory::{
    CompressedMember, Inventory, Linearization, MainSection, ObjectRole, PhysicalObject, Region,
    RegionKind, Revision, Section, build_inventory, parse_revisions,
};
pub use limits::StructureLimits;
pub use object::{Dictionary, DictionaryEntry, Lookup, Number, PdfString, Value, ValueKind};
pub use object_stream::{CompressedObject, ObjectStream, parse_object_stream};
pub use parser::{HARD_DEPTH_LIMIT, ObjectLimits, Parser, parse_values};
pub use structure::{
    Header, IndirectLength, IndirectObject, ObjectParse, Stream, parse_header,
    parse_indirect_object, parse_indirect_object_with_length,
};
pub use xref::{
    EntryCheck, EntryKind, Footer, Subsection, XrefEntry, XrefSection, parse_final_xref_section,
    parse_footer, parse_historical_footer, parse_xref_section, verify_entries,
};
pub use xref_stream::{XrefStream, parse_companion_xref_stream, parse_xref_stream};

#[cfg(test)]
mod content_tests;
#[cfg(test)]
mod inventory_tests;
#[cfg(test)]
mod linearized_tests;
#[cfg(test)]
mod stream_tests;
#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod xref_tests;
