//! Shared test helpers: run the parser, open the document, collect facts.

#![allow(clippy::unwrap_used, dead_code)]

use strictpdf_core::{IncompleteReason, WorkBudget};
use strictpdf_document::{Document, OpenOptions, RevisionPolicy};
use strictpdf_parser::{StructureLimits, build_inventory};
use strictpdf_verification::{EvidenceRequest, EvidenceSet, FactKind, Verifier};

/// Collects `request` on `bytes`; without an inventory the document-based
/// facts are unknown.
pub fn collect_with(
    bytes: &[u8],
    request: EvidenceRequest,
    budget: &mut WorkBudget,
) -> EvidenceSet {
    match build_inventory(
        bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    ) {
        Ok(inventory) => {
            let document = Document::open(
                bytes,
                &inventory,
                RevisionPolicy::Latest,
                OpenOptions::default(),
            )
            .unwrap();
            Verifier::new(bytes, Ok(&document)).collect(&request, budget)
        }
        Err(problem) => Verifier::new(
            bytes,
            Err(IncompleteReason::Unsupported {
                feature: "no inventory",
            }),
        )
        .stopped_by(problem)
        .collect(&request, budget),
    }
}

pub fn collect(bytes: &[u8], kind: FactKind) -> EvidenceSet {
    collect_with(
        bytes,
        EvidenceRequest::of(kind),
        &mut WorkBudget::unlimited(),
    )
}
