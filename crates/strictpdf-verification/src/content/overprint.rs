//! Overprinting with ICCBased CMYK colour (ISO 32000-1 §8.6.7), as
//! veraPDF reports it on `PDICCBasedCMYK`: at every path or text painting
//! operator, the current colour space of each painted side, with that
//! side's overprint flag (`/OP` for stroking, `/op` for non-stroking) and
//! the overprint mode (`/OPM`) of the graphics state.
//!
//! Pages, annotation appearances, tiling patterns and soft-mask groups
//! start from the initial graphics state. A Form XObject painted with `Do`
//! and the glyphs of a Type 3 font inherit the state they are painted in,
//! so their paints are resolved through each painting chain.

use std::collections::{HashMap, HashSet};

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{Document, Resolution};

use super::ContentContext;
use super::fonts::FontKey;
use super::paint::{
    Concrete, Gathered, Invoked, OverprintState, SpaceKind, StreamOverprint, value_of,
};
use crate::{Facts, Observation};

/// Deepest chain of forms and glyphs followed.
const CHAIN_DEPTH: usize = 32;

/// One painted side whose current colour space is ICCBased with four
/// components.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CmykOverprintFact {
    /// The stream whose operator paints.
    pub context: ContentContext,
    /// The ICC profile stream of the colour space.
    pub profile: ObjRef,
    /// The stroking side (otherwise the non-stroking side).
    pub stroke: bool,
    /// The side's overprint flag.
    pub overprint: bool,
    /// The overprint mode.
    pub mode: i64,
}

enum Key {
    Page(usize),
    Stream(ObjRef),
}

struct Resolver<'g, 'd, 'a> {
    document: &'d Document<'a>,
    gathered: &'g Gathered<StreamOverprint>,
    type3_glyphs: &'g HashMap<FontKey, Vec<ObjRef>>,
    visited: HashSet<(Option<ObjRef>, Option<usize>, Concrete)>,
    seen: HashSet<CmykOverprintFact>,
    facts: Vec<Observation<CmykOverprintFact>>,
    gap: Option<IncompleteReason>,
}

impl Resolver<'_, '_, '_> {
    fn stream(&mut self, key: Key, inherited: Concrete, depth: usize, budget: &mut WorkBudget) {
        let (found, visit) = match key {
            Key::Page(index) => (
                self.gathered.pages.get(&index),
                (None, Some(index), inherited),
            ),
            Key::Stream(object) => (
                self.gathered.streams.get(&object),
                (Some(object), None, inherited),
            ),
        };
        let Some(found) = found else {
            self.gap.get_or_insert(IncompleteReason::Unsupported {
                feature: "content stream that could not be scanned",
            });
            return;
        };
        if !self.visited.insert(visit) {
            return;
        }
        if depth > CHAIN_DEPTH {
            self.gap.get_or_insert(IncompleteReason::Unsupported {
                feature: "deeply nested forms",
            });
            return;
        }
        let context = found.context.clone().unwrap_or(ContentContext::Form);
        for (paint, at) in &found.paints {
            let state = paint.state.resolve(&inherited);
            let sides = [
                (paint.fill, false, state.fill_space, state.fill_overprint),
                (
                    paint.stroke,
                    true,
                    state.stroke_space,
                    state.stroke_overprint,
                ),
            ];
            for (painted, stroke, space, overprint) in sides {
                if let (true, SpaceKind::IccCmyk(profile)) = (painted, space) {
                    self.push(
                        CmykOverprintFact {
                            context: context.clone(),
                            profile,
                            stroke,
                            overprint,
                            mode: state.mode,
                        },
                        *at,
                    );
                }
            }
        }
        for (invoked, state) in &found.invoked {
            let state = resolve(state, &inherited);
            match invoked {
                Invoked::Form(object) => {
                    if self.gathered.streams.contains_key(object) {
                        self.stream(Key::Stream(*object), state, depth + 1, budget);
                    } else if self.is_form(*object, budget) {
                        self.gap.get_or_insert(IncompleteReason::Unsupported {
                            feature: "form XObject that could not be scanned",
                        });
                    }
                }
                Invoked::Type3(font) => {
                    let glyphs = self.type3_glyphs.get(font).cloned().unwrap_or_default();
                    for glyph in glyphs {
                        self.stream(Key::Stream(glyph), state, depth + 1, budget);
                    }
                }
            }
        }
    }

    fn push(&mut self, fact: CmykOverprintFact, at: Provenance) {
        if self.seen.insert(fact.clone()) {
            self.facts.push(Observation {
                fact,
                provenance: at,
            });
        }
    }

    fn is_form(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        let resolved = match self.document.resolve(object, budget) {
            Resolution::Object(resolved) => resolved,
            Resolution::Incomplete(reason) => {
                self.gap.get_or_insert(reason);
                return false;
            }
            _ => return false,
        };
        let Some(dictionary) = resolved.body.as_dictionary() else {
            return false;
        };
        match value_of(self.document, dictionary, b"Subtype", budget) {
            Ok(subtype) => subtype
                .and_then(|v| v.value().as_name().map(|n| n == b"Form"))
                .unwrap_or(false),
            Err(reason) => {
                self.gap.get_or_insert(reason);
                false
            }
        }
    }
}

fn resolve(state: &OverprintState, inherited: &Concrete) -> Concrete {
    state.resolve(inherited)
}

/// Every painted ICCBased CMYK side, once all streams are scanned.
pub(super) fn collect(
    document: &Document<'_>,
    gathered: &Gathered<StreamOverprint>,
    type3_glyphs: &HashMap<FontKey, Vec<ObjRef>>,
    completeness: &Completeness,
    budget: &mut WorkBudget,
) -> Facts<CmykOverprintFact> {
    let mut resolver = Resolver {
        document,
        gathered,
        type3_glyphs,
        visited: HashSet::new(),
        seen: HashSet::new(),
        facts: Vec::new(),
        gap: None,
    };
    let mut pages: Vec<usize> = gathered.pages.keys().copied().collect();
    pages.sort_unstable();
    for page in pages {
        resolver.stream(Key::Page(page), OverprintState::INITIAL, 0, budget);
    }
    let mut roots: Vec<ObjRef> = gathered
        .streams
        .iter()
        .filter(|(_, s)| {
            matches!(
                s.context,
                Some(
                    ContentContext::Appearance
                        | ContentContext::TilingPattern
                        | ContentContext::SoftMaskGroup
                )
            )
        })
        .map(|(object, _)| *object)
        .collect();
    roots.sort_unstable();
    for root in roots {
        resolver.stream(Key::Stream(root), OverprintState::INITIAL, 0, budget);
    }
    let completeness = match (completeness, resolver.gap) {
        (Completeness::Incomplete(reason), _) => Completeness::Incomplete(reason.clone()),
        (_, Some(reason)) => Completeness::Incomplete(reason),
        _ => Completeness::Complete,
    };
    Facts {
        observations: resolver.facts,
        completeness,
    }
}
