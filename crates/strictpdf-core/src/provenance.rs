use crate::{ByteSpan, ObjRef, RevisionId};

/// A location inside a decoded stream: the stream object and a span in its
/// decoded bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DecodedSpan {
    pub stream: ObjRef,
    pub span: ByteSpan,
}

/// Where a fact came from. Every field is optional because not every fact
/// has every coordinate, but a fact should carry all that are known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Provenance {
    /// Span in the original input.
    pub span: Option<ByteSpan>,
    pub object: Option<ObjRef>,
    pub revision: Option<RevisionId>,
    /// Span inside a decoded stream (content stream, object stream member).
    pub decoded: Option<DecodedSpan>,
}

impl Provenance {
    pub fn at(span: ByteSpan) -> Self {
        Self {
            span: Some(span),
            ..Self::default()
        }
    }

    pub fn with_object(mut self, object: ObjRef) -> Self {
        self.object = Some(object);
        self
    }

    pub fn with_revision(mut self, revision: RevisionId) -> Self {
        self.revision = Some(revision);
        self
    }

    pub fn with_decoded(mut self, decoded: DecodedSpan) -> Self {
        self.decoded = Some(decoded);
        self
    }
}
