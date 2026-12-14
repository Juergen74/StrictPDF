//! ISO 19005-3 §6.10 and §6.11: alternate presentations, presentation
//! steps and requirements.

use strictpdf_verification::{EvidenceRequest, FactKind};

use super::{always_applies, each, single};

rule!(
    /// R-6.10-1: no alternate presentations.
    NoAlternatePresentations,
    "R-6.10-1",
    "6.10",
    "The document's name dictionary has no AlternatePresentations entry.",
    EvidenceRequest::of(FactKind::CatalogFeatures),
    |evidence| single(evidence.catalog_features.as_ref(), |f| {
        f.alternate_presentations
            .then(|| "the Names dictionary has AlternatePresentations".to_owned())
    })
);

rule!(
    /// R-6.10-2: no presentation steps.
    NoPresentationSteps,
    "R-6.10-2",
    "6.10",
    "No page dictionary has a PresSteps entry.",
    EvidenceRequest::of(FactKind::PresentationSteps),
    |evidence| always_applies(each(evidence.presentation_steps.as_ref(), |s| {
        Some(format!("page {} has PresSteps", s.page + 1))
    }))
);

rule!(
    /// R-6.11-1: no requirements.
    NoRequirements,
    "R-6.11-1",
    "6.11",
    "The document Catalog has no Requirements entry.",
    EvidenceRequest::of(FactKind::CatalogFeatures),
    |evidence| single(evidence.catalog_features.as_ref(), |f| {
        f.requirements
            .then(|| "the Catalog has Requirements".to_owned())
    })
);
