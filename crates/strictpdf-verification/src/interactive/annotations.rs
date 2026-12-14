//! Annotations (ISO 32000-1 §12.5): the dictionaries in each page's
//! `/Annots`, with the entries PDF/A-style checks look at.

use std::collections::HashSet;

use strictpdf_core::{ObjRef, WorkBudget};
use strictpdf_document::{Deref, ObjectOrigin};
use strictpdf_parser::{Dictionary, Lookup, ValueKind};

use super::actions::ANNOTATION_EVENTS;
use super::{
    ActionSource, Collector, Family, NameEntry, Read, Stop, dictionary_of, has_key, origin_of,
    provenance,
};
use crate::Observation;

/// Longest `/Parent` chain followed for an inherited `/FT`.
const PARENT_DEPTH: usize = 32;

/// The annotation flags, `/F` (§12.5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnnotationFlags {
    /// Absent or null.
    Absent,
    Value(i64),
    /// Not an integer, or out of range.
    Malformed,
}

/// The normal appearance, `/AP /N`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NormalAppearance {
    /// No `/N`, or null.
    Missing,
    Stream,
    /// A dictionary of appearance states; `streams` of its values are
    /// streams.
    States {
        streams: usize,
    },
    /// Neither a stream nor a dictionary.
    Other,
}

/// The appearance dictionary, `/AP` (§12.5.5).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Appearance {
    /// Absent or null.
    Absent,
    /// Present, but not a dictionary.
    NotDictionary,
    Dictionary {
        /// The keys, in order, each once.
        keys: Vec<Vec<u8>>,
        normal: NormalAppearance,
    },
}

/// One annotation of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationFact {
    /// Index of the page in document order.
    pub page: usize,
    /// The annotation object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    pub subtype: NameEntry,
    pub flags: AnnotationFlags,
    /// `/Rect` has zero width and zero height; `None` when it is not an
    /// array of four numbers.
    pub zero_size: Option<bool>,
    pub appearance: Appearance,
    /// For a `Widget`, its field type `/FT`, inherited through `/Parent`
    /// (§12.7.3.1); `Absent` for other annotations.
    pub field_type: NameEntry,
    /// The dictionary has an `/A` key.
    pub has_action: bool,
    /// The dictionary has an `/AA` key.
    pub has_additional_actions: bool,
}

impl Collector<'_, '_> {
    /// Records the annotations of page `index` and the actions they hold.
    pub(super) fn page_annotations(
        &mut self,
        index: usize,
        page: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let annots = match self.read(Family::Annotations, page, b"Annots", origin, budget)? {
            Read::Value(value) => value,
            Read::None => return Ok(()),
            Read::Unknown => {
                // The annotations' actions are unknown too.
                return self.malformed(
                    &[Family::Actions],
                    origin.provenance(),
                    "page Annots could not be read",
                );
            }
        };
        let Some(items) = annots.value().as_array() else {
            return Ok(());
        };
        let array_origin = origin_of(&annots, origin);
        for item in items {
            self.charge(1, budget)?;
            let annotation = match self.document.deref(item, budget) {
                Deref::Value(annotation) => annotation,
                Deref::Incomplete(reason) => {
                    self.gap(&[Family::Annotations, Family::Actions], reason)?;
                    continue;
                }
                _ => continue,
            };
            let Some(dictionary) = dictionary_of(&annotation) else {
                continue;
            };
            let origin = origin_of(&annotation, array_origin);
            let Some(fact) = self.annotation(index, dictionary, origin, budget)? else {
                continue;
            };
            self.annotations.push(Observation {
                fact: AnnotationFact {
                    object: annotation.object().map(|o| o.origin.id),
                    ..fact
                },
                provenance: provenance(&annotation, array_origin),
            });
            match dictionary.get(b"A") {
                Lookup::Unique(entry) => self.action(
                    &entry.value,
                    origin,
                    ActionSource::Annotation { page: index },
                    0,
                    budget,
                )?,
                Lookup::Duplicate(first, _) => self.malformed(
                    &[Family::Actions],
                    origin.provenance_of(first.key_span),
                    "annotation A given twice",
                )?,
                Lookup::Missing => {}
            }
            self.events(
                dictionary,
                origin,
                ANNOTATION_EVENTS,
                ActionSource::AnnotationEvent { page: index },
                budget,
            )?;
        }
        Ok(())
    }

    /// The annotation's entries; `None` when one could not be read.
    fn annotation(
        &mut self,
        page: usize,
        dictionary: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<AnnotationFact>, Stop> {
        const F: Family = Family::Annotations;
        let Some(subtype) = self.name(F, dictionary, b"Subtype", origin, budget)? else {
            return Ok(None);
        };
        let flags = match self.read(F, dictionary, b"F", origin, budget)? {
            Read::None => AnnotationFlags::Absent,
            Read::Value(value) => value
                .value()
                .as_integer()
                .map_or(AnnotationFlags::Malformed, AnnotationFlags::Value),
            Read::Unknown => return Ok(None),
        };
        let zero_size = match self.read(F, dictionary, b"Rect", origin, budget)? {
            Read::None => None,
            Read::Value(value) => match value.value().as_array() {
                Some(items) if items.len() == 4 => {
                    let mut numbers = [0.0; 4];
                    let mut valid = true;
                    for (number, item) in numbers.iter_mut().zip(items) {
                        match self.document.deref(item, budget) {
                            Deref::Value(v) => match &v.value().kind {
                                ValueKind::Integer(n) | ValueKind::Real(n) => match n.as_f64() {
                                    Some(value) => *number = value,
                                    None => valid = false,
                                },
                                _ => valid = false,
                            },
                            Deref::Incomplete(reason) => {
                                self.gap(&[F], reason)?;
                                return Ok(None);
                            }
                            _ => valid = false,
                        }
                    }
                    #[allow(clippy::float_cmp)] // veraPDF: width == 0 && height == 0
                    let zero = numbers[2] - numbers[0] == 0.0 && numbers[3] - numbers[1] == 0.0;
                    valid.then_some(zero)
                }
                _ => None,
            },
            Read::Unknown => return Ok(None),
        };
        let appearance = match self.read(F, dictionary, b"AP", origin, budget)? {
            Read::None => Appearance::Absent,
            Read::Value(value) => match dictionary_of(&value) {
                None => Appearance::NotDictionary,
                Some(ap) => {
                    let mut seen = HashSet::new();
                    let keys = ap
                        .iter()
                        .filter(|e| seen.insert(e.key.as_slice()))
                        .map(|e| e.key.clone())
                        .collect();
                    let ap_origin = origin_of(&value, origin);
                    let Some(normal) = self.normal(ap, ap_origin, budget)? else {
                        return Ok(None);
                    };
                    Appearance::Dictionary { keys, normal }
                }
            },
            Read::Unknown => return Ok(None),
        };
        let field_type = if subtype.is(b"Widget") {
            match self.field_type(dictionary, origin, budget)? {
                Some(field_type) => field_type,
                None => return Ok(None),
            }
        } else {
            NameEntry::Absent
        };
        Ok(Some(AnnotationFact {
            page,
            object: None,
            subtype,
            flags,
            zero_size,
            appearance,
            field_type,
            has_action: has_key(dictionary, b"A"),
            has_additional_actions: has_key(dictionary, b"AA"),
        }))
    }

    fn normal(
        &mut self,
        appearance: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<NormalAppearance>, Stop> {
        let normal = match self.read(Family::Annotations, appearance, b"N", origin, budget)? {
            Read::None => return Ok(Some(NormalAppearance::Missing)),
            Read::Value(value) => value,
            Read::Unknown => return Ok(None),
        };
        if normal.object().is_some_and(|o| o.stream.is_some()) {
            return Ok(Some(NormalAppearance::Stream));
        }
        let Some(states) = normal.value().as_dictionary() else {
            return Ok(Some(NormalAppearance::Other));
        };
        let mut streams = 0;
        for state in states.iter() {
            match self.document.deref(&state.value, budget) {
                Deref::Value(v) if v.object().is_some_and(|o| o.stream.is_some()) => streams += 1,
                Deref::Incomplete(reason) => {
                    self.gap(&[Family::Annotations], reason)?;
                    return Ok(None);
                }
                _ => {}
            }
        }
        Ok(Some(NormalAppearance::States { streams }))
    }

    /// The first `/FT` on the annotation or its `/Parent` chain.
    fn field_type(
        &mut self,
        dictionary: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<NameEntry>, Stop> {
        const F: Family = Family::Annotations;
        match self.name(F, dictionary, b"FT", origin, budget)? {
            Some(NameEntry::Absent) => {}
            found => return Ok(found),
        }
        let mut seen = HashSet::new();
        let mut parent = match dictionary.get(b"Parent") {
            Lookup::Unique(entry) => self.document.deref(&entry.value, budget),
            Lookup::Missing => return Ok(Some(NameEntry::Absent)),
            Lookup::Duplicate(first, _) => {
                self.malformed(
                    &[F],
                    origin.provenance_of(first.key_span),
                    "annotation Parent given twice",
                )?;
                return Ok(None);
            }
        };
        for _ in 0..PARENT_DEPTH {
            let node = match parent {
                Deref::Value(node) => node,
                Deref::Incomplete(reason) => {
                    self.gap(&[F], reason)?;
                    return Ok(None);
                }
                _ => return Ok(Some(NameEntry::Absent)),
            };
            let Some(object) = node.object() else {
                // §12.7.3.1: Parent is an indirect reference.
                return Ok(Some(NameEntry::Absent));
            };
            if !seen.insert(object.origin.id) {
                self.malformed(&[F], object.origin.provenance(), "field Parent chain loops")?;
                return Ok(None);
            }
            let Some(node_dictionary) = dictionary_of(&node) else {
                return Ok(Some(NameEntry::Absent));
            };
            let node_origin = object.origin;
            match self.name(F, node_dictionary, b"FT", node_origin, budget)? {
                Some(NameEntry::Absent) => {}
                found => return Ok(found),
            }
            parent = match node_dictionary.get(b"Parent") {
                Lookup::Unique(entry) => {
                    // Re-read through the document: `node` is dropped below.
                    match entry.value.as_reference() {
                        Some(reference) => match self.document.resolve(reference, budget) {
                            strictpdf_document::Resolution::Object(o) => {
                                Deref::Value(strictpdf_document::ValueRef::Indirect(o))
                            }
                            strictpdf_document::Resolution::Incomplete(reason) => {
                                Deref::Incomplete(reason)
                            }
                            _ => return Ok(Some(NameEntry::Absent)),
                        },
                        None => return Ok(Some(NameEntry::Absent)),
                    }
                }
                Lookup::Missing => return Ok(Some(NameEntry::Absent)),
                Lookup::Duplicate(first, _) => {
                    self.malformed(
                        &[F],
                        node_origin.provenance_of(first.key_span),
                        "field Parent given twice",
                    )?;
                    return Ok(None);
                }
            };
        }
        self.malformed(&[F], origin.provenance(), "field Parent chain too long")?;
        Ok(None)
    }
}
