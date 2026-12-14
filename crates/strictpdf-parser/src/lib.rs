//! Bytes to syntactic PDF structures: lexer, objects, xref tables and streams,
//! object streams, incremental revisions and the physical object inventory.
//!
//! Knows nothing about document semantics or PDF/A. See `docs/ARCHITECTURE.md` section 4.3.
//!
//! Implemented so far (M1, PR 2): the [`lexer`] and the object [`Parser`].

mod error;
pub mod lexer;
mod object;
mod parser;

pub use error::{SyntaxError, SyntaxErrorKind};
pub use object::{Dictionary, DictionaryEntry, Lookup, Number, PdfString, Value, ValueKind};
pub use parser::{HARD_DEPTH_LIMIT, ObjectLimits, Parser, parse_values};

#[cfg(test)]
mod tests;
