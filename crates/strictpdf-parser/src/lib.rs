//! Bytes to syntactic PDF structures: lexer, objects, xref tables and streams,
//! object streams, incremental revisions and the physical object inventory.
//!
//! Knows nothing about document semantics or PDF/A. See `docs/ARCHITECTURE.md` section 4.3.
//!
//! Implemented so far: the [`lexer`], the object [`Parser`], the file header,
//! indirect objects and streams ([`parse_indirect_object`]), and classic
//! cross-reference sections with trailer and footer ([`parse_xref_section`]).

mod error;
pub mod lexer;
mod limits;
mod object;
mod parser;
mod structure;
mod xref;

pub use error::{SyntaxError, SyntaxErrorKind};
pub use limits::StructureLimits;
pub use object::{Dictionary, DictionaryEntry, Lookup, Number, PdfString, Value, ValueKind};
pub use parser::{HARD_DEPTH_LIMIT, ObjectLimits, Parser, parse_values};
pub use structure::{
    Header, IndirectLength, IndirectObject, ObjectParse, Stream, parse_header,
    parse_indirect_object, parse_indirect_object_with_length,
};
pub use xref::{
    EntryCheck, EntryKind, Footer, Subsection, XrefEntry, XrefSection, parse_final_xref_section,
    parse_footer, parse_historical_footer, parse_xref_section, verify_entries,
};

#[cfg(test)]
mod structure_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod xref_tests;
