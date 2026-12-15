//! Physical facts: what the bytes of the file look like around the
//! structures the parser established (header, objects, cross-reference
//! tables, the end of the file), and what the trailers of all revisions say.
//!
//! Every fact here is read from bytes the parser's inventory has assigned to
//! a structure (DESIGN_RATIONALE §1.2): nothing is found by scanning. The
//! exception is [`stop`]: the problem that kept the parser from building an
//! inventory at all.

pub(crate) mod census;
pub(crate) mod file_end;
pub(crate) mod file_id;
pub(crate) mod framing;
pub(crate) mod header;
pub(crate) mod history;
pub(crate) mod stop;
pub(crate) mod streams;
pub(crate) mod xref;

/// An end-of-line marker (ISO 32000-1 §7.2.2): CR, LF, or CR followed by LF.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Eol {
    Lf,
    Cr,
    CrLf,
}

impl Eol {
    /// The marker at the start of `bytes`, taking CR LF as one marker.
    pub fn at_start(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [b'\r', b'\n', ..] => Some(Self::CrLf),
            [b'\r', ..] => Some(Self::Cr),
            [b'\n', ..] => Some(Self::Lf),
            _ => None,
        }
    }

    /// Length in bytes.
    pub const fn len(self) -> usize {
        match self {
            Self::CrLf => 2,
            Self::Lf | Self::Cr => 1,
        }
    }

    /// Always false: a marker has at least one byte. Present for clippy's
    /// `len_without_is_empty`.
    pub const fn is_empty(self) -> bool {
        false
    }
}

/// True when the byte just before `offset` ends a line (CR or LF).
pub(crate) fn eol_before(input: &[u8], offset: usize) -> bool {
    offset
        .checked_sub(1)
        .and_then(|at| input.get(at))
        .is_some_and(|b| matches!(b, b'\r' | b'\n'))
}

/// The marker starting at `offset`.
pub(crate) fn eol_at(input: &[u8], offset: usize) -> Option<Eol> {
    input.get(offset..).and_then(Eol::at_start)
}

/// Documents opened at each revision on demand, for reading an object in
/// the cross-reference view of the revision whose bytes hold it.
pub(crate) struct RevisionViews<'d, 'a> {
    document: &'d strictpdf_document::Document<'a>,
    views: std::collections::BTreeMap<usize, Option<strictpdf_document::Document<'a>>>,
}

impl<'d, 'a> RevisionViews<'d, 'a> {
    pub(crate) fn new(document: &'d strictpdf_document::Document<'a>) -> Self {
        Self {
            document,
            views: std::collections::BTreeMap::new(),
        }
    }

    /// The document at revision `index`; `None` if it cannot be opened.
    pub(crate) fn get(&mut self, index: usize) -> Option<&strictpdf_document::Document<'a>> {
        let document = self.document;
        self.views
            .entry(index)
            .or_insert_with(|| {
                let id = strictpdf_core::RevisionId(u32::try_from(index).unwrap_or(u32::MAX));
                document.at_revision(id).ok()
            })
            .as_ref()
    }
}
