//! Requests for evidence and the facts collected for them.

use strictpdf_core::{Completeness, IncompleteReason, Provenance, WorkBudget};
use strictpdf_document::Document;

use crate::{CatalogMetadataFact, FileIdFact, HeaderFact};

/// A family of facts that can be requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum FactKind {
    /// The `%PDF-x.y` header line.
    FileHeader,
    /// The file identifier (`/ID`) of the file trailer.
    FileIdentifier,
    /// The Catalog's `/Metadata` entry.
    CatalogMetadata,
}

impl FactKind {
    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// A set of [`FactKind`]s. Only requested facts are collected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct EvidenceRequest {
    bits: u32,
}

impl EvidenceRequest {
    pub const fn none() -> Self {
        Self { bits: 0 }
    }

    pub const fn of(kind: FactKind) -> Self {
        Self { bits: kind.bit() }
    }

    pub const fn with(self, kind: FactKind) -> Self {
        Self {
            bits: self.bits | kind.bit(),
        }
    }

    pub const fn union(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    pub const fn contains(self, kind: FactKind) -> bool {
        self.bits & kind.bit() != 0
    }
}

/// One fact and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation<T> {
    pub fact: T,
    pub provenance: Provenance,
}

/// The facts of one kind. An empty list with `Complete` means "there are
/// none"; with `Incomplete` it means "we do not know".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts<T> {
    pub observations: Vec<Observation<T>>,
    pub completeness: Completeness,
}

impl<T> Facts<T> {
    pub fn complete(observations: Vec<Observation<T>>) -> Self {
        Self {
            observations,
            completeness: Completeness::Complete,
        }
    }

    pub fn one(fact: T, provenance: Provenance) -> Self {
        Self::complete(vec![Observation { fact, provenance }])
    }

    pub fn unknown(reason: IncompleteReason) -> Self {
        Self {
            observations: Vec::new(),
            completeness: Completeness::Incomplete(reason),
        }
    }
}

/// Collected facts, one field per [`FactKind`]; `None` = not requested.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct EvidenceSet {
    pub header: Option<Facts<HeaderFact>>,
    pub file_id: Option<Facts<FileIdFact>>,
    pub catalog_metadata: Option<Facts<CatalogMetadataFact>>,
}

/// Collects facts about one file.
///
/// The file's bytes are always available. The [`Document`] is not when the
/// parser could not account for the whole file; facts that need it are then
/// incomplete with the given reason, while facts from bytes alone (the
/// header) are still collected.
#[derive(Debug)]
pub struct Verifier<'d, 'a> {
    input: &'a [u8],
    document: Result<&'d Document<'a>, IncompleteReason>,
}

impl<'d, 'a> Verifier<'d, 'a> {
    pub fn new(input: &'a [u8], document: Result<&'d Document<'a>, IncompleteReason>) -> Self {
        Self { input, document }
    }

    /// Collects exactly the requested facts.
    pub fn collect(&mut self, request: &EvidenceRequest, budget: &mut WorkBudget) -> EvidenceSet {
        let mut set = EvidenceSet::default();
        if request.contains(FactKind::FileHeader) {
            set.header = Some(crate::header::collect(self.input));
        }
        if request.contains(FactKind::FileIdentifier) {
            set.file_id = Some(match &self.document {
                Ok(document) => crate::file_id::collect(document, budget),
                Err(reason) => Facts::unknown(reason.clone()),
            });
        }
        if request.contains(FactKind::CatalogMetadata) {
            set.catalog_metadata = Some(match &self.document {
                Ok(document) => crate::metadata::collect(document, budget),
                Err(reason) => Facts::unknown(reason.clone()),
            });
        }
        set
    }
}
