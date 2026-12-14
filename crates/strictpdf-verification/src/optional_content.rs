//! Optional content configurations (ISO 32000-1 §8.11.4.3), and three
//! Catalog and page features PDF/A forbids: alternate presentations
//! (§13.5), presentation steps (§12.4.4.2) and requirements (§12.10).
//!
//! Names are compared as veraPDF compares them: an optional content group
//! is "in the Order array" when a dictionary in `/Order` (at any depth)
//! has the same `/Name` string, not by object identity.

use std::collections::BTreeSet;

use strictpdf_core::{Completeness, IncompleteReason, Provenance, WorkBudget};
use strictpdf_document::{
    CatalogError, Deref, Document, Field, ObjectOrigin, PageTreeLimits, ValueRef,
};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use crate::{Facts, Observation};

/// Deepest nesting of `/Order` arrays followed.
const ORDER_DEPTH: usize = 64;

/// Which configuration dictionary of `/OCProperties`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigPosition {
    /// `/D`, the default configuration.
    Default,
    /// Entry `index` of `/Configs`.
    Alternate { index: usize },
}

/// One optional content configuration dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionalContentConfigFact {
    pub position: ConfigPosition,
    /// `/Name`, when it is a string.
    pub name: Option<Vec<u8>>,
    /// An alternate configuration whose name equals that of the default
    /// or of an earlier alternate one.
    pub duplicate_name: bool,
    /// When `/Order` is an array: the names of the groups in `/OCGs` that
    /// no dictionary in it carries (a group without a name counts as the
    /// empty name). Empty otherwise.
    pub groups_not_in_order: Vec<Vec<u8>>,
    /// The dictionary has an `/AS` (auto state) entry that is not null.
    pub has_auto_state: bool,
}

/// Catalog features, one observation when the Catalog can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogFeaturesFact {
    /// The `/Names` dictionary has a non-null `/AlternatePresentations`.
    pub alternate_presentations: bool,
    /// `/Requirements` is an array or a dictionary.
    pub requirements: bool,
}

/// A page with a non-null `/PresSteps` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationStepsFact {
    /// Index of the page in document order.
    pub page: usize,
}

#[derive(Debug)]
pub(crate) struct FeatureFacts {
    pub configs: Facts<OptionalContentConfigFact>,
    pub catalog: Facts<CatalogFeaturesFact>,
    pub presentation_steps: Facts<PresentationStepsFact>,
}

/// The first gap of a family.
#[derive(Default)]
struct Gap(Option<IncompleteReason>);

impl Gap {
    fn note(&mut self, reason: IncompleteReason) {
        self.0.get_or_insert(reason);
    }

    fn facts<T>(self, observations: Vec<Observation<T>>) -> Facts<T> {
        Facts {
            observations,
            completeness: self
                .0
                .map_or(Completeness::Complete, Completeness::Incomplete),
        }
    }
}

/// Reads `key` through references: `None` when absent or null, or when
/// it could not be read (the gap is noted).
fn read<'v>(
    document: &Document<'_>,
    dictionary: &'v Dictionary,
    key: &[u8],
    origin: ObjectOrigin,
    gap: &mut Gap,
    budget: &mut WorkBudget,
) -> Option<ValueRef<'v>> {
    match document.field(dictionary, key, budget) {
        Field::Present(_, Deref::Value(value)) => Some(value),
        Field::Absent | Field::Present(_, Deref::Null(_)) => None,
        Field::Duplicate(first, _) => {
            gap.note(IncompleteReason::Malformed {
                at: origin.provenance_of(first.key_span),
                detail: "dictionary key given twice",
            });
            None
        }
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
            gap.note(reason);
            None
        }
        _ => {
            gap.note(IncompleteReason::Unsupported {
                feature: "unknown field outcome",
            });
            None
        }
    }
}

fn dictionary_of<'v>(value: &'v ValueRef<'_>) -> Option<&'v Dictionary> {
    value
        .value()
        .as_dictionary()
        .filter(|_| value.object().is_none_or(|o| o.stream.is_none()))
}

fn origin_of(value: &ValueRef<'_>, container: ObjectOrigin) -> ObjectOrigin {
    value.object().map_or(container, |o| o.origin)
}

fn string_of(value: Option<ValueRef<'_>>) -> Option<Vec<u8>> {
    match &value?.value().kind {
        ValueKind::String(string) => Some(string.bytes.clone()),
        _ => None,
    }
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> FeatureFacts {
    let unknown = |reason: IncompleteReason| FeatureFacts {
        configs: Facts::unknown(reason.clone()),
        catalog: Facts::unknown(reason.clone()),
        presentation_steps: Facts::unknown(reason),
    };
    let catalog = match document.catalog(budget) {
        Ok(catalog) => catalog,
        Err(CatalogError::Incomplete(reason)) => return unknown(reason),
        Err(_) => {
            return unknown(IncompleteReason::Malformed {
                at: Provenance::default(),
                detail: "document has no usable Catalog",
            });
        }
    };
    let origin = catalog.object.origin;
    let dictionary = catalog.dictionary();

    let mut catalog_gap = Gap::default();
    let alternate_presentations = read(
        document,
        dictionary,
        b"Names",
        origin,
        &mut catalog_gap,
        budget,
    )
    .is_some_and(|names| {
        let names_origin = origin_of(&names, origin);
        names.value().as_dictionary().is_some_and(|names| {
            read(
                document,
                names,
                b"AlternatePresentations",
                names_origin,
                &mut catalog_gap,
                budget,
            )
            .is_some()
        })
    });
    let requirements = read(
        document,
        dictionary,
        b"Requirements",
        origin,
        &mut catalog_gap,
        budget,
    )
    .is_some_and(|value| value.value().as_array().is_some() || dictionary_of(&value).is_some());
    let catalog_facts = catalog_gap.facts(vec![Observation {
        fact: CatalogFeaturesFact {
            alternate_presentations,
            requirements,
        },
        provenance: origin.provenance(),
    }]);

    let mut config_gap = Gap::default();
    let configs = configs(document, dictionary, origin, &mut config_gap, budget);

    let mut steps_gap = Gap::default();
    let mut steps = Vec::new();
    let tree = document.page_tree(PageTreeLimits::default(), budget);
    if let Completeness::Incomplete(reason) = &tree.completeness {
        steps_gap.note(reason.clone());
    }
    for index in 0..tree.pages.len() {
        let Some(page) = tree.page(index) else {
            continue;
        };
        let Some(page_dictionary) = page.object.body.as_dictionary() else {
            continue;
        };
        if read(
            document,
            page_dictionary,
            b"PresSteps",
            page.object.origin,
            &mut steps_gap,
            budget,
        )
        .is_some()
        {
            steps.push(Observation {
                fact: PresentationStepsFact { page: index },
                provenance: page.object.origin.provenance(),
            });
        }
    }

    FeatureFacts {
        configs: config_gap.facts(configs),
        catalog: catalog_facts,
        presentation_steps: steps_gap.facts(steps),
    }
}

/// The configurations of the Catalog's `/OCProperties`.
fn configs(
    document: &Document<'_>,
    catalog: &Dictionary,
    origin: ObjectOrigin,
    gap: &mut Gap,
    budget: &mut WorkBudget,
) -> Vec<Observation<OptionalContentConfigFact>> {
    let mut found = Vec::new();
    let Some(properties) = read(document, catalog, b"OCProperties", origin, gap, budget) else {
        return found;
    };
    let Some(properties_dictionary) = dictionary_of(&properties) else {
        return found;
    };
    let origin = origin_of(&properties, origin);

    // Names of the groups in /OCGs; a group without a string name is "".
    let mut groups = Vec::new();
    if let Some(ocgs) = read(
        document,
        properties_dictionary,
        b"OCGs",
        origin,
        gap,
        budget,
    ) {
        let ocgs_origin = origin_of(&ocgs, origin);
        for item in ocgs.value().as_array().unwrap_or_default() {
            match document.deref(item, budget) {
                Deref::Value(group) => {
                    if let Some(group_dictionary) = dictionary_of(&group) {
                        let group_origin = origin_of(&group, ocgs_origin);
                        let name = read(
                            document,
                            group_dictionary,
                            b"Name",
                            group_origin,
                            gap,
                            budget,
                        );
                        groups.push(string_of(name).unwrap_or_default());
                    }
                }
                Deref::Incomplete(reason) => gap.note(reason),
                _ => {}
            }
        }
    }

    let mut names = Vec::new();
    if let Some(default) = read(document, properties_dictionary, b"D", origin, gap, budget)
        && let Some(fact) = config(
            document,
            &default,
            origin,
            ConfigPosition::Default,
            &groups,
            gap,
            budget,
        )
    {
        if let Some(name) = &fact.fact.name {
            names.push(name.clone());
        }
        found.push(fact);
    }
    if let Some(alternates) = read(
        document,
        properties_dictionary,
        b"Configs",
        origin,
        gap,
        budget,
    ) {
        let alternates_origin = origin_of(&alternates, origin);
        for (index, item) in alternates
            .value()
            .as_array()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let value = match document.deref(item, budget) {
                Deref::Value(value) => value,
                Deref::Incomplete(reason) => {
                    gap.note(reason);
                    continue;
                }
                _ => continue,
            };
            let position = ConfigPosition::Alternate { index };
            let Some(mut fact) = config(
                document,
                &value,
                alternates_origin,
                position,
                &groups,
                gap,
                budget,
            ) else {
                continue;
            };
            if let Some(name) = &fact.fact.name {
                fact.fact.duplicate_name = names.contains(name);
                names.push(name.clone());
            }
            found.push(fact);
        }
    }
    found
}

fn config(
    document: &Document<'_>,
    value: &ValueRef<'_>,
    container: ObjectOrigin,
    position: ConfigPosition,
    groups: &[Vec<u8>],
    gap: &mut Gap,
    budget: &mut WorkBudget,
) -> Option<Observation<OptionalContentConfigFact>> {
    let dictionary = dictionary_of(value)?;
    let origin = origin_of(value, container);
    let name = string_of(read(document, dictionary, b"Name", origin, gap, budget));
    let has_auto_state = read(document, dictionary, b"AS", origin, gap, budget).is_some();
    let mut groups_not_in_order = Vec::new();
    if let Some(order) = read(document, dictionary, b"Order", origin, gap, budget)
        && let Some(items) = order.value().as_array()
    {
        let mut missing: BTreeSet<Vec<u8>> = groups.iter().cloned().collect();
        let order_origin = origin_of(&order, origin);
        remove_ordered(document, items, order_origin, &mut missing, 0, gap, budget);
        groups_not_in_order = missing.into_iter().collect();
    }
    let provenance = match value.object() {
        Some(object) => object.origin.provenance(),
        None => container.provenance_of(value.value().span),
    };
    Some(Observation {
        fact: OptionalContentConfigFact {
            position,
            name,
            duplicate_name: false,
            groups_not_in_order,
            has_auto_state,
        },
        provenance,
    })
}

/// Removes from `missing` the name of every dictionary in `items`, at any
/// array depth.
fn remove_ordered(
    document: &Document<'_>,
    items: &[Value],
    origin: ObjectOrigin,
    missing: &mut BTreeSet<Vec<u8>>,
    depth: usize,
    gap: &mut Gap,
    budget: &mut WorkBudget,
) {
    if depth > ORDER_DEPTH {
        gap.note(IncompleteReason::Malformed {
            at: origin.provenance(),
            detail: "optional content Order nested too deeply",
        });
        return;
    }
    for item in items {
        let value = match document.deref(item, budget) {
            Deref::Value(value) => value,
            Deref::Incomplete(reason) => {
                gap.note(reason);
                continue;
            }
            _ => continue,
        };
        let item_origin = origin_of(&value, origin);
        if let Some(nested) = value.value().as_array() {
            remove_ordered(
                document,
                nested,
                item_origin,
                missing,
                depth + 1,
                gap,
                budget,
            );
        } else if let Some(dictionary) = dictionary_of(&value)
            && let Some(name) = string_of(read(
                document,
                dictionary,
                b"Name",
                item_origin,
                gap,
                budget,
            ))
        {
            missing.remove(&name);
        }
    }
}
