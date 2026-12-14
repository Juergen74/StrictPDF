//! Interactive features: annotations (ISO 32000-1 §12.5), actions
//! (§12.6), additional actions and the interactive form (§12.7).
//!
//! One walk collects all five fact families, because they share roots:
//! a page's `/Annots` yields annotations and the actions they trigger, the
//! form's field tree yields fields and theirs.
//!
//! Values that are not of the expected type are recorded as such
//! ([`NameEntry::Malformed`], [`AnnotationFlags::Malformed`]); a value that
//! cannot be read at all (budget, unresolvable object, a key given twice)
//! leaves the observation out and makes its family incomplete.

mod actions;
mod annotations;
mod forms;

use std::collections::HashSet;

use strictpdf_core::{BudgetKind, Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{
    CatalogError, Deref, Document, Field, ObjectOrigin, PageTreeLimits, ValueRef,
};
use strictpdf_parser::{Dictionary, Lookup};

pub use actions::{ActionFact, ActionSource};
pub use annotations::{AnnotationFact, AnnotationFlags, Appearance, NormalAppearance};
pub use forms::{AcroFormEntries, FormFieldFact, InteractiveFormFact};

use crate::{Facts, Observation};

fn facts<T>(observations: Vec<Observation<T>>, gap: Option<IncompleteReason>) -> Facts<T> {
    Facts {
        observations,
        completeness: gap.map_or(Completeness::Complete, Completeness::Incomplete),
    }
}

/// A name-valued key.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameEntry {
    /// Absent or null.
    Absent,
    Name(Vec<u8>),
    /// Present with a value that is not a name.
    Malformed,
}

impl NameEntry {
    pub fn is(&self, name: &[u8]) -> bool {
        matches!(self, Self::Name(n) if n == name)
    }
}

/// An object with an `/AA` (additional-actions) entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdditionalActionsHolder {
    Catalog,
    Page { index: usize },
}

/// The Catalog or a page has an `/AA` key (whatever its value).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdditionalActionsFact {
    pub holder: AdditionalActionsHolder,
}

/// The five families, collected together.
#[derive(Debug)]
pub(crate) struct InteractiveFacts {
    pub annotations: Facts<AnnotationFact>,
    pub actions: Facts<ActionFact>,
    pub additional_actions: Facts<AdditionalActionsFact>,
    pub form_fields: Facts<FormFieldFact>,
    pub form: Facts<InteractiveFormFact>,
}

#[derive(Debug, Clone, Copy)]
enum Family {
    Annotations = 0,
    Actions = 1,
    AdditionalActions = 2,
    FormFields = 3,
    Form = 4,
}

/// Budget exhausted: the walk stops, every family is incomplete.
struct Stop;

/// A key read through references.
enum Read<'v> {
    /// Absent or null.
    None,
    Value(ValueRef<'v>),
    /// Could not be read; the gap is recorded.
    Unknown,
}

struct Collector<'d, 'a> {
    document: &'d Document<'a>,
    annotations: Vec<Observation<AnnotationFact>>,
    actions: Vec<Observation<ActionFact>>,
    seen_actions: HashSet<ObjRef>,
    additional: Vec<Observation<AdditionalActionsFact>>,
    fields: Vec<Observation<FormFieldFact>>,
    seen_fields: HashSet<ObjRef>,
    form: Vec<Observation<InteractiveFormFact>>,
    gaps: [Option<IncompleteReason>; 5],
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> InteractiveFacts {
    let mut collector = Collector {
        document,
        annotations: Vec::new(),
        actions: Vec::new(),
        seen_actions: HashSet::new(),
        additional: Vec::new(),
        fields: Vec::new(),
        seen_fields: HashSet::new(),
        form: Vec::new(),
        gaps: Default::default(),
    };
    // A `Stop` has already recorded its gap in every family.
    let _ = collector.walk(budget);
    collector.finish()
}

/// Whether `key` is in the dictionary at all (veraPDF's `knownKey`).
fn has_key(dictionary: &Dictionary, key: &[u8]) -> bool {
    !matches!(dictionary.get(key), Lookup::Missing)
}

/// Where a value is: its object, or its span in the container.
fn provenance(value: &ValueRef<'_>, container: ObjectOrigin) -> Provenance {
    match value.object() {
        Some(object) => object.origin.provenance(),
        None => container.provenance_of(value.value().span),
    }
}

/// The origin of a value's own coordinates.
fn origin_of(value: &ValueRef<'_>, container: ObjectOrigin) -> ObjectOrigin {
    value.object().map_or(container, |o| o.origin)
}

/// A dictionary that is not a stream's.
fn dictionary_of<'v>(value: &'v ValueRef<'_>) -> Option<&'v Dictionary> {
    value
        .value()
        .as_dictionary()
        .filter(|_| value.object().is_none_or(|o| o.stream.is_none()))
}

impl<'d, 'a> Collector<'d, 'a> {
    fn finish(self) -> InteractiveFacts {
        let [annotations, actions, additional, fields, form] = self.gaps;
        InteractiveFacts {
            annotations: facts(self.annotations, annotations),
            actions: facts(self.actions, actions),
            additional_actions: facts(self.additional, additional),
            form_fields: facts(self.fields, fields),
            form: facts(self.form, form),
        }
    }

    /// Records a gap in `families`. Budget exhaustion is recorded in every
    /// family and stops the walk.
    fn gap(&mut self, families: &[Family], reason: IncompleteReason) -> Result<(), Stop> {
        if matches!(reason, IncompleteReason::BudgetExhausted { .. }) {
            for gap in &mut self.gaps {
                gap.get_or_insert_with(|| reason.clone());
            }
            return Err(Stop);
        }
        for family in families {
            self.gaps[*family as usize].get_or_insert_with(|| reason.clone());
        }
        Ok(())
    }

    fn malformed(
        &mut self,
        families: &[Family],
        at: Provenance,
        detail: &'static str,
    ) -> Result<(), Stop> {
        self.gap(families, IncompleteReason::Malformed { at, detail })
    }

    fn charge(&mut self, units: u64, budget: &mut WorkBudget) -> Result<(), Stop> {
        match budget.charge(BudgetKind::Work, units) {
            Ok(()) => Ok(()),
            Err(e) => self.gap(&[], IncompleteReason::BudgetExhausted { resource: e.kind }),
        }
    }

    /// Reads `key`; a duplicate or unreadable key is a gap in `family`.
    fn read<'v>(
        &mut self,
        family: Family,
        dictionary: &'v Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Read<'v>, Stop> {
        match self.document.field(dictionary, key, budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => Ok(Read::None),
            Field::Present(_, Deref::Value(value)) => Ok(Read::Value(value)),
            Field::Duplicate(first, _) => {
                self.malformed(
                    &[family],
                    origin.provenance_of(first.key_span),
                    "dictionary key given twice",
                )?;
                Ok(Read::Unknown)
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap(&[family], reason)?;
                Ok(Read::Unknown)
            }
            _ => {
                self.gap(
                    &[family],
                    IncompleteReason::Unsupported {
                        feature: "unknown field outcome",
                    },
                )?;
                Ok(Read::Unknown)
            }
        }
    }

    /// Reads a name-valued key; `None` when it could not be read.
    fn name(
        &mut self,
        family: Family,
        dictionary: &Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<NameEntry>, Stop> {
        Ok(match self.read(family, dictionary, key, origin, budget)? {
            Read::None => Some(NameEntry::Absent),
            Read::Value(value) => Some(
                value
                    .value()
                    .as_name()
                    .map_or(NameEntry::Malformed, |n| NameEntry::Name(n.to_vec())),
            ),
            Read::Unknown => None,
        })
    }

    fn walk(&mut self, budget: &mut WorkBudget) -> Result<(), Stop> {
        let document = self.document;
        let all = [
            Family::Annotations,
            Family::Actions,
            Family::AdditionalActions,
            Family::FormFields,
            Family::Form,
        ];
        let catalog = match document.catalog(budget) {
            Ok(catalog) => catalog,
            Err(CatalogError::Incomplete(reason)) => return self.gap(&all, reason),
            Err(_) => {
                return self.malformed(
                    &all,
                    Provenance::default(),
                    "document has no usable Catalog",
                );
            }
        };
        let origin = catalog.object.origin;
        let dictionary = catalog.dictionary();
        if has_key(dictionary, b"AA") {
            self.additional.push(Observation {
                fact: AdditionalActionsFact {
                    holder: AdditionalActionsHolder::Catalog,
                },
                provenance: origin.provenance(),
            });
        }
        self.catalog_actions(dictionary, origin, budget)?;
        self.outlines(dictionary, origin, budget)?;
        self.form(dictionary, origin, budget)?;

        let tree = document.page_tree(PageTreeLimits::default(), budget);
        if let Completeness::Incomplete(reason) = &tree.completeness {
            self.gap(
                &[
                    Family::Annotations,
                    Family::Actions,
                    Family::AdditionalActions,
                ],
                reason.clone(),
            )?;
        }
        for index in 0..tree.pages.len() {
            self.charge(1, budget)?;
            let Some(page) = tree.page(index) else {
                continue;
            };
            let object = &page.object;
            let Some(dictionary) = object.body.as_dictionary() else {
                continue;
            };
            if has_key(dictionary, b"AA") {
                self.additional.push(Observation {
                    fact: AdditionalActionsFact {
                        holder: AdditionalActionsHolder::Page { index },
                    },
                    provenance: object.origin.provenance(),
                });
            }
            self.events(
                dictionary,
                object.origin,
                actions::PAGE_EVENTS,
                ActionSource::PageEvent { page: index },
                budget,
            )?;
            self.page_annotations(index, dictionary, object.origin, budget)?;
        }
        Ok(())
    }
}
