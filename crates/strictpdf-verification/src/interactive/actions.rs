//! Actions (ISO 32000-1 §12.6): every action dictionary reachable from
//! the Catalog's `/OpenAction` and `/AA`, page `/AA`, annotation `/A` and
//! `/AA`, form field `/AA`, outline items' `/A`, and their `/Next` chains.
//!
//! Additional-action dictionaries are read for the trigger events §12.6.3
//! defines for their holder (tables 194–197); other keys are not actions.
//! An action object reached twice is recorded once, for the first route.
//! Values that are not dictionaries (destinations given as `/OpenAction`,
//! for example) are not actions.

use strictpdf_core::{ObjRef, WorkBudget};
use strictpdf_document::{Deref, ObjectOrigin};
use strictpdf_parser::{Dictionary, Lookup, Value};

use super::{Collector, Family, NameEntry, Read, Stop, dictionary_of, origin_of, provenance};
use crate::Observation;

pub(super) const CATALOG_EVENTS: &[&[u8]] = &[b"WC", b"WS", b"DS", b"WP", b"DP"];
pub(super) const PAGE_EVENTS: &[&[u8]] = &[b"O", b"C"];
pub(super) const ANNOTATION_EVENTS: &[&[u8]] = &[
    b"E", b"X", b"D", b"U", b"Fo", b"Bl", b"PO", b"PC", b"PV", b"PI",
];
pub(super) const FIELD_EVENTS: &[&[u8]] = &[b"K", b"F", b"V", b"C"];

/// Longest `/Next` chain followed.
const NEXT_DEPTH: usize = 32;
/// Deepest outline nesting followed.
const OUTLINE_DEPTH: usize = 256;

/// How an action was first reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionSource {
    /// The Catalog's `/OpenAction`.
    OpenAction,
    /// An event of the Catalog's `/AA`.
    CatalogEvent,
    /// An event of a page's `/AA`.
    PageEvent { page: usize },
    /// An annotation's `/A`.
    Annotation { page: usize },
    /// An event of an annotation's `/AA`.
    AnnotationEvent { page: usize },
    /// An event of a form field's `/AA`.
    FieldEvent,
    /// An outline item's `/A`.
    Outline,
    /// The `/Next` of another action.
    Next,
}

/// One action dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionFact {
    /// The action object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    pub source: ActionSource,
    /// The action type, `/S`.
    pub subtype: NameEntry,
    /// For a `Named` action, its `/N`; `None` for other types.
    pub named: Option<NameEntry>,
}

impl Collector<'_, '_> {
    /// Records the action `value` (if it is one) and its `/Next` chain.
    pub(super) fn action(
        &mut self,
        value: &Value,
        container: ObjectOrigin,
        source: ActionSource,
        depth: usize,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        self.charge(1, budget)?;
        let action = match self.document.deref(value, budget) {
            Deref::Value(action) => action,
            Deref::Incomplete(reason) => return self.gap(&[Family::Actions], reason),
            _ => return Ok(()),
        };
        if let Some(object) = action.object()
            && !self.seen_actions.insert(object.origin.id)
        {
            return Ok(());
        }
        let Some(dictionary) = dictionary_of(&action) else {
            return Ok(());
        };
        let origin = origin_of(&action, container);
        let Some(subtype) = self.name(Family::Actions, dictionary, b"S", origin, budget)? else {
            return Ok(());
        };
        let named = if subtype.is(b"Named") {
            match self.name(Family::Actions, dictionary, b"N", origin, budget)? {
                Some(named) => Some(named),
                None => return Ok(()),
            }
        } else {
            None
        };
        self.actions.push(Observation {
            fact: ActionFact {
                object: action.object().map(|o| o.origin.id),
                source,
                subtype,
                named,
            },
            provenance: provenance(&action, container),
        });
        self.next(dictionary, origin, depth, budget)
    }

    /// Follows `/Next`: one action or an array of them.
    fn next(
        &mut self,
        dictionary: &Dictionary,
        origin: ObjectOrigin,
        depth: usize,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let entry = match dictionary.get(b"Next") {
            Lookup::Missing => return Ok(()),
            Lookup::Unique(entry) => entry,
            Lookup::Duplicate(first, _) => {
                return self.malformed(
                    &[Family::Actions],
                    origin.provenance_of(first.key_span),
                    "action Next given twice",
                );
            }
        };
        if depth >= NEXT_DEPTH {
            return self.malformed(
                &[Family::Actions],
                origin.provenance_of(entry.value.span),
                "action Next chain too long",
            );
        }
        let next = match self.document.deref(&entry.value, budget) {
            Deref::Value(next) => next,
            Deref::Incomplete(reason) => return self.gap(&[Family::Actions], reason),
            _ => return Ok(()),
        };
        match next.value().as_array() {
            Some(items) => {
                let array_origin = origin_of(&next, origin);
                for item in items {
                    self.action(item, array_origin, ActionSource::Next, depth + 1, budget)?;
                }
                Ok(())
            }
            None => self.action(&entry.value, origin, ActionSource::Next, depth + 1, budget),
        }
    }

    /// The actions of an `/AA` dictionary, for the holder's `events`.
    pub(super) fn events(
        &mut self,
        holder: &Dictionary,
        origin: ObjectOrigin,
        events: &[&[u8]],
        source: ActionSource,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let additional = match self.read(Family::Actions, holder, b"AA", origin, budget)? {
            Read::Value(value) => value,
            Read::None | Read::Unknown => return Ok(()),
        };
        let Some(dictionary) = dictionary_of(&additional) else {
            return Ok(());
        };
        let origin = origin_of(&additional, origin);
        for entry in dictionary.iter() {
            if events.contains(&entry.key.as_slice()) {
                self.action(&entry.value, origin, source, 0, budget)?;
            }
        }
        Ok(())
    }

    /// The Catalog's `/OpenAction` and `/AA`.
    pub(super) fn catalog_actions(
        &mut self,
        catalog: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        match catalog.get(b"OpenAction") {
            Lookup::Missing => {}
            Lookup::Unique(entry) => {
                self.action(&entry.value, origin, ActionSource::OpenAction, 0, budget)?;
            }
            Lookup::Duplicate(first, _) => self.malformed(
                &[Family::Actions],
                origin.provenance_of(first.key_span),
                "Catalog OpenAction given twice",
            )?,
        }
        self.events(
            catalog,
            origin,
            CATALOG_EVENTS,
            ActionSource::CatalogEvent,
            budget,
        )
    }

    /// The `/A` of every outline item (§12.3.3).
    pub(super) fn outlines(
        &mut self,
        catalog: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let root = match self.read(Family::Actions, catalog, b"Outlines", origin, budget)? {
            Read::Value(value) => value,
            Read::None | Read::Unknown => return Ok(()),
        };
        let Some(dictionary) = dictionary_of(&root) else {
            return Ok(());
        };
        let root_origin = origin_of(&root, origin);
        let mut seen = std::collections::HashSet::new();
        if let Some(object) = root.object() {
            seen.insert(object.origin.id);
        }
        // (first item of a level, its origin, depth)
        let mut stack = Vec::new();
        if let Some(first) = self.link(dictionary, b"First", root_origin)? {
            stack.push((first, 1));
        }
        while let Some((reference, depth)) = stack.pop() {
            self.charge(1, budget)?;
            if !seen.insert(reference) {
                continue;
            }
            if depth > OUTLINE_DEPTH {
                return self.malformed(
                    &[Family::Actions],
                    root_origin.provenance(),
                    "outline nested too deeply",
                );
            }
            let item = match self.document.resolve(reference, budget) {
                strictpdf_document::Resolution::Object(object) => object,
                strictpdf_document::Resolution::Incomplete(reason) => {
                    self.gap(&[Family::Actions], reason)?;
                    continue;
                }
                _ => continue,
            };
            let Some(dictionary) = item.body.as_dictionary().filter(|_| item.stream.is_none())
            else {
                continue;
            };
            let origin = item.origin;
            match dictionary.get(b"A") {
                Lookup::Unique(entry) => {
                    self.action(&entry.value, origin, ActionSource::Outline, 0, budget)?;
                }
                Lookup::Duplicate(first, _) => self.malformed(
                    &[Family::Actions],
                    origin.provenance_of(first.key_span),
                    "outline item A given twice",
                )?,
                Lookup::Missing => {}
            }
            if let Some(next) = self.link(dictionary, b"Next", origin)? {
                stack.push((next, depth));
            }
            if let Some(first) = self.link(dictionary, b"First", origin)? {
                stack.push((first, depth + 1));
            }
        }
        Ok(())
    }

    /// An outline link: an indirect reference (§12.3.3 requires them).
    fn link(
        &mut self,
        dictionary: &Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
    ) -> Result<Option<ObjRef>, Stop> {
        match dictionary.get(key) {
            Lookup::Missing => Ok(None),
            Lookup::Unique(entry) => Ok(entry.value.as_reference()),
            Lookup::Duplicate(first, _) => {
                self.malformed(
                    &[Family::Actions],
                    origin.provenance_of(first.key_span),
                    "outline link given twice",
                )?;
                Ok(None)
            }
        }
    }
}
