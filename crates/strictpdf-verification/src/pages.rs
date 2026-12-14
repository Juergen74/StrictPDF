//! Page boundaries (ISO 32000-1 §14.11.2): the boxes of every page, as
//! veraPDF reads them. `/MediaBox` and `/CropBox` are inherited through
//! the page tree; `/BleedBox`, `/TrimBox` and `/ArtBox` are the page's
//! own.

use strictpdf_core::{Completeness, IncompleteReason, WorkBudget};
use strictpdf_document::{Deref, Document, Field, PageTreeLimits};
use strictpdf_parser::{Value, ValueKind};

use crate::{Facts, Observation};

/// A page boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PageBox {
    Media,
    Crop,
    Bleed,
    Trim,
    Art,
}

impl PageBox {
    pub fn key(self) -> &'static [u8] {
        match self {
            Self::Media => b"MediaBox",
            Self::Crop => b"CropBox",
            Self::Bleed => b"BleedBox",
            Self::Trim => b"TrimBox",
            Self::Art => b"ArtBox",
        }
    }

    fn inherited(self) -> bool {
        matches!(self, Self::Media | Self::Crop)
    }
}

/// One boundary of a page that has it as an array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageBoxFact {
    /// Index of the page in document order.
    pub page: usize,
    pub kind: PageBox,
    /// The first four entries as numbers in a normal decimal spelling
    /// (no sign for zero, no superfluous zeros); `None` when the array has
    /// fewer than four entries or one of them is not a number.
    pub corners: Option<[String; 4]>,
}

const KINDS: [PageBox; 5] = [
    PageBox::Media,
    PageBox::Crop,
    PageBox::Bleed,
    PageBox::Trim,
    PageBox::Art,
];

fn number(value: &Value) -> Option<String> {
    match &value.kind {
        ValueKind::Integer(n) | ValueKind::Real(n) => {
            Some(crate::content::spot::normal_number(n.spelling()))
        }
        _ => None,
    }
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<PageBoxFact> {
    let tree = document.page_tree(PageTreeLimits::default(), budget);
    let mut gap: Option<IncompleteReason> = match &tree.completeness {
        Completeness::Incomplete(reason) => Some(reason.clone()),
        _ => None,
    };
    let mut observations = Vec::new();
    for (page, &node) in tree.pages.iter().enumerate() {
        for kind in KINDS {
            // The nearest node with the key decides; a value that is not
            // an array gives no box.
            let mut found = None;
            for holder in tree.lineage(node) {
                match document.field(holder.dictionary(), kind.key(), budget) {
                    Field::Absent | Field::Present(_, Deref::Null(_)) => {}
                    Field::Present(_, Deref::Value(value)) => {
                        found = Some((
                            value.value().clone(),
                            holder.object.origin.provenance_of(value.value().span),
                        ));
                        break;
                    }
                    Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => {
                        gap.get_or_insert(reason);
                        break;
                    }
                    Field::Duplicate(first, _) => {
                        gap.get_or_insert(IncompleteReason::Malformed {
                            at: holder.object.origin.provenance_of(first.key_span),
                            detail: "dictionary key given twice",
                        });
                        break;
                    }
                    _ => break,
                }
                if !kind.inherited() {
                    break;
                }
            }
            let Some((value, at)) = found else {
                continue;
            };
            let Some(items) = value.as_array() else {
                continue;
            };
            let mut corners: [String; 4] = Default::default();
            let mut read = items.len() >= 4;
            for (slot, item) in corners.iter_mut().zip(items) {
                match document.deref(item, budget).value().and_then(number) {
                    Some(n) => *slot = n,
                    None => read = false,
                }
            }
            observations.push(Observation {
                fact: PageBoxFact {
                    page,
                    kind,
                    corners: read.then_some(corners),
                },
                provenance: at,
            });
        }
    }
    Facts {
        observations,
        completeness: gap.map_or(Completeness::Complete, Completeness::Incomplete),
    }
}
