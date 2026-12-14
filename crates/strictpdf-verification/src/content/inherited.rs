//! Resource names a content stream takes from resources that are not
//! explicitly its own (ISO 32000-1 §7.8.3; TN0010 A002, A003, A028), as
//! veraPDF's `PDResourcesHandler` records them in
//! `inheritedResourceNames`.
//!
//! Page content uses the page's resources; they count as inherited when
//! the page takes `/Resources` from an ancestor in the page tree. Every
//! other stream (Form XObject, tiling pattern, Type 3 glyph, annotation
//! appearance, soft-mask group) looks a name up in its own resources
//! (for a Type 3 glyph without them, the font's) and, when it is not there,
//! in the resources of the page it is run for; a name found there is
//! inherited. Device colour space names and names found nowhere are not.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{CategoryLookup, Deref, Document, Field, ResourceCategory};

use super::ContentContext;
use super::discovery::Scope;
use super::fonts::FontKey;
use super::paint::{Child, Gathered, StreamResources};
use crate::{Facts, Observation};

/// Deepest chain of streams followed from a page.
const CHAIN_DEPTH: usize = 32;

/// A resource name a content stream uses from resources it does not own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InheritedResourceFact {
    pub context: ContentContext,
    /// The resource category key, such as `Font` or `XObject`.
    pub category: Vec<u8>,
    pub name: Vec<u8>,
}

pub(super) struct Inputs<'w> {
    pub page_resources: &'w HashMap<usize, (Option<Arc<Scope>>, bool)>,
    pub explicit: &'w HashMap<ObjRef, Option<Arc<Scope>>>,
    pub appearances: &'w [(usize, ObjRef)],
    pub type3_glyphs: &'w HashMap<FontKey, Vec<ObjRef>>,
}

struct Resolver<'g, 'd, 'a> {
    document: &'d Document<'a>,
    gathered: &'g Gathered<StreamResources>,
    inputs: &'g Inputs<'g>,
    visited: HashSet<(ObjRef, usize)>,
    seen: HashSet<(ObjRef, ResourceCategory, Vec<u8>)>,
    facts: Vec<Observation<InheritedResourceFact>>,
    gap: Option<IncompleteReason>,
}

impl Resolver<'_, '_, '_> {
    /// Whether `scope` defines `name` in `category` (a non-null entry).
    fn defines(
        &mut self,
        scope: Option<&Arc<Scope>>,
        category: ResourceCategory,
        name: &[u8],
        budget: &mut WorkBudget,
    ) -> bool {
        let Some(scope) = scope else {
            return false;
        };
        let resources = scope.resources();
        let entries = match self
            .document
            .resource_category(&resources, category, budget)
        {
            CategoryLookup::Present(value) => value,
            CategoryLookup::Incomplete(reason) => {
                self.gap.get_or_insert(reason);
                return false;
            }
            _ => return false,
        };
        let Some(entries) = entries.value.value().as_dictionary() else {
            return false;
        };
        match self.document.field(entries, name, budget) {
            Field::Present(_, Deref::Value(_)) => true,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap.get_or_insert(reason);
                false
            }
            _ => false,
        }
    }

    fn page(&mut self, index: usize, budget: &mut WorkBudget) {
        let (page_scope, inherited) = self
            .inputs
            .page_resources
            .get(&index)
            .cloned()
            .unwrap_or((None, false));
        let Some(found) = self.gathered.pages.get(&index) else {
            self.gap.get_or_insert(IncompleteReason::Unsupported {
                feature: "page content that could not be scanned",
            });
            return;
        };
        if inherited {
            for (category, name, at) in &found.names {
                if self.defines(page_scope.as_ref(), *category, name, budget) {
                    self.facts.push(Observation {
                        fact: InheritedResourceFact {
                            context: ContentContext::Page { index },
                            category: category.key().to_vec(),
                            name: name.clone(),
                        },
                        provenance: *at,
                    });
                }
            }
        }
        for child in found.children.clone() {
            self.child(&child, index, page_scope.as_ref(), 0, budget);
        }
        let appearances: Vec<ObjRef> = self
            .inputs
            .appearances
            .iter()
            .filter(|(p, _)| *p == index)
            .map(|(_, object)| *object)
            .collect();
        for appearance in appearances {
            self.stream(appearance, index, page_scope.as_ref(), 0, budget);
        }
    }

    fn child(
        &mut self,
        child: &Child,
        page: usize,
        page_scope: Option<&Arc<Scope>>,
        depth: usize,
        budget: &mut WorkBudget,
    ) {
        match child {
            Child::XObject(object) => {
                // Images are not content streams.
                if self.gathered.streams.contains_key(object) {
                    self.stream(*object, page, page_scope, depth, budget);
                }
            }
            Child::Pattern(object) | Child::SoftMask(object) => {
                self.stream(*object, page, page_scope, depth, budget);
            }
            Child::Type3(font) => {
                let glyphs = self
                    .inputs
                    .type3_glyphs
                    .get(font)
                    .cloned()
                    .unwrap_or_default();
                for glyph in glyphs {
                    self.stream(glyph, page, page_scope, depth, budget);
                }
            }
        }
    }

    fn stream(
        &mut self,
        object: ObjRef,
        page: usize,
        page_scope: Option<&Arc<Scope>>,
        depth: usize,
        budget: &mut WorkBudget,
    ) {
        if !self.visited.insert((object, page)) {
            return;
        }
        let Some(found) = self.gathered.streams.get(&object) else {
            self.gap.get_or_insert(IncompleteReason::Unsupported {
                feature: "content stream that could not be scanned",
            });
            return;
        };
        if depth > CHAIN_DEPTH {
            self.gap.get_or_insert(IncompleteReason::Unsupported {
                feature: "deeply nested content streams",
            });
            return;
        }
        let own = self.inputs.explicit.get(&object).cloned().flatten();
        let context = found.context.clone().unwrap_or(ContentContext::Form);
        for (category, name, at) in &found.names {
            if !self.defines(own.as_ref(), *category, name, budget)
                && self.defines(page_scope, *category, name, budget)
                && self.seen.insert((object, *category, name.clone()))
            {
                self.facts.push(Observation {
                    fact: InheritedResourceFact {
                        context: context.clone(),
                        category: category.key().to_vec(),
                        name: name.clone(),
                    },
                    provenance: *at,
                });
            }
        }
        for child in found.children.clone() {
            self.child(&child, page, page_scope, depth + 1, budget);
        }
    }
}

/// Every inherited resource name, once all streams are scanned.
pub(super) fn collect(
    document: &Document<'_>,
    gathered: &Gathered<StreamResources>,
    inputs: &Inputs<'_>,
    completeness: &Completeness,
    budget: &mut WorkBudget,
) -> Facts<InheritedResourceFact> {
    let mut resolver = Resolver {
        document,
        gathered,
        inputs,
        visited: HashSet::new(),
        seen: HashSet::new(),
        facts: Vec::new(),
        gap: None,
    };
    let mut pages: Vec<usize> = inputs.page_resources.keys().copied().collect();
    pages.sort_unstable();
    for page in pages {
        resolver.page(page, budget);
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
