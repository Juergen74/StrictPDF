//! Finding content streams (ISO 32000-1 §7.8): page contents, and every
//! content stream reachable through resources and annotation appearances.
//!
//! Resources are followed as dictionaries, whether or not a content
//! stream names them: a Form XObject that no page paints is still part of
//! the file. Each stream object is scanned once; each resource dictionary
//! is expanded once.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use strictpdf_core::{BudgetKind, ByteSpan, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{
    AttributeLookup, CategoryEntries, CategoryLookup, Deref, Discriminator, Document, Field,
    Inheritable, ObjectOrigin, PageTreeLimits, ResolvedObject, ResourceCategory, Resources,
};
use strictpdf_parser::{Dictionary, Value};

use super::ContentContext;
use super::fonts::FontKey;

/// A resource dictionary, owned, and the object it was read from.
#[derive(Debug)]
pub(super) struct Scope {
    pub dictionary: Dictionary,
    pub origin: ObjectOrigin,
    /// The dictionary's span in the origin's coordinates; with the origin
    /// it tells two direct dictionaries of one object apart.
    span: ByteSpan,
}

impl Scope {
    pub fn resources(&self) -> Resources<'_> {
        Resources {
            dictionary: &self.dictionary,
            origin: self.origin,
        }
    }

    fn key(&self) -> (ObjRef, ByteSpan) {
        (self.origin.id, self.span)
    }
}

/// A graphics resource found while expanding resource dictionaries.
#[derive(Debug)]
pub(super) enum FoundResource {
    /// An XObject stream.
    XObject(Arc<ResolvedObject>),
    /// A font dictionary, owned, and where it was read.
    Font {
        dictionary: Dictionary,
        object: Option<ObjRef>,
        origin: ObjectOrigin,
        span: ByteSpan,
    },
    /// An ExtGState dictionary, owned, and where it was read.
    ExtGState {
        dictionary: Dictionary,
        object: Option<ObjRef>,
        origin: ObjectOrigin,
        span: ByteSpan,
    },
}

/// A content stream to scan, with the resources it runs against.
#[derive(Debug)]
pub(super) struct Unit {
    pub context: ContentContext,
    /// For a page, its `/Contents` streams in order; otherwise one stream.
    pub streams: Vec<Arc<ResolvedObject>>,
    pub resources: Option<Arc<Scope>>,
    /// The object whose dictionary may hold a `/Group`: the page, or the
    /// stream itself.
    pub owner: Arc<ResolvedObject>,
}

pub(super) struct Walker<'d, 'a> {
    document: &'d Document<'a>,
    queue: VecDeque<Unit>,
    streams: HashSet<ObjRef>,
    scopes: HashSet<(ObjRef, ByteSpan)>,
    /// XObjects and ExtGStates of every expanded resource dictionary,
    /// each once.
    pub found: Vec<FoundResource>,
    found_keys: HashSet<(ObjRef, ByteSpan)>,
    /// The first reason part of the document could not be walked.
    problem: Option<IncompleteReason>,
    /// Annotation appearance streams, by page index.
    pub appearances: Vec<(usize, ObjRef)>,
    /// The glyph procedure streams of each Type 3 font.
    pub type3_glyphs: HashMap<FontKey, Vec<ObjRef>>,
    /// Each page's resources, and whether they are inherited from an
    /// ancestor in the page tree.
    pub page_resources: HashMap<usize, (Option<Arc<Scope>>, bool)>,
    /// The resources each stream other than page content has itself: its
    /// own `/Resources`, or for a Type 3 glyph without them the font's.
    pub explicit: HashMap<ObjRef, Option<Arc<Scope>>>,
}

fn exhausted(e: strictpdf_core::Exhausted) -> IncompleteReason {
    IncompleteReason::BudgetExhausted { resource: e.kind }
}

fn is_budget(reason: &IncompleteReason) -> bool {
    matches!(reason, IncompleteReason::BudgetExhausted { .. })
}

impl<'d, 'a> Walker<'d, 'a> {
    pub fn new(document: &'d Document<'a>) -> Self {
        Self {
            document,
            queue: VecDeque::new(),
            streams: HashSet::new(),
            scopes: HashSet::new(),
            found: Vec::new(),
            found_keys: HashSet::new(),
            appearances: Vec::new(),
            type3_glyphs: HashMap::new(),
            page_resources: HashMap::new(),
            explicit: HashMap::new(),
            problem: None,
        }
    }

    pub fn next_unit(&mut self) -> Option<Unit> {
        self.queue.pop_front()
    }

    pub fn take_problem(&mut self) -> Option<IncompleteReason> {
        self.problem.take()
    }

    /// Records a gap. Budget exhaustion is returned, to stop the walk.
    fn gap(&mut self, reason: IncompleteReason) -> Result<(), IncompleteReason> {
        if is_budget(&reason) {
            return Err(reason);
        }
        if self.problem.is_none() {
            self.problem = Some(reason);
        }
        Ok(())
    }

    fn malformed(&mut self, origin: &ObjectOrigin, detail: &'static str) {
        if self.problem.is_none() {
            self.problem = Some(IncompleteReason::Malformed {
                at: origin.provenance(),
                detail,
            });
        }
    }

    /// Queues the pages, their contents and their annotation appearances.
    pub fn start(&mut self, budget: &mut WorkBudget) -> Result<(), IncompleteReason> {
        let document = self.document;
        let tree = document.page_tree(PageTreeLimits::default(), budget);
        if let strictpdf_core::Completeness::Incomplete(reason) = &tree.completeness {
            self.gap(reason.clone())?;
        }
        for index in 0..tree.pages.len() {
            budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
            let Some(page) = tree.page(index) else {
                continue;
            };
            let mut inherited = false;
            let resources =
                match document.page_attribute(&tree, index, Inheritable::Resources, budget) {
                    AttributeLookup::Found(attribute) => {
                        inherited = attribute.inherited;
                        document
                            .resources(&attribute.value, attribute.origin)
                            .ok()
                            .map(|r| scope(&r, attribute.value.value().span))
                    }
                    AttributeLookup::Absent => None,
                    AttributeLookup::Duplicate { .. } => {
                        self.malformed(&page.object.origin, "page Resources given twice");
                        None
                    }
                    AttributeLookup::Incomplete(reason) => {
                        self.gap(reason)?;
                        None
                    }
                    _ => None,
                };
            self.page_resources
                .insert(index, (resources.clone(), inherited));
            let streams = self.contents(&page.object, budget)?;
            self.queue.push_back(Unit {
                context: ContentContext::Page { index },
                streams,
                resources,
                owner: Arc::clone(&page.object),
            });
            self.annotations(index, &page.object, budget)?;
        }
        Ok(())
    }

    /// The streams of a page's `/Contents`.
    fn contents(
        &mut self,
        page: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<Vec<Arc<ResolvedObject>>, IncompleteReason> {
        let document = self.document;
        let Some(dictionary) = page.body.as_dictionary() else {
            return Ok(Vec::new());
        };
        let mut streams = Vec::new();
        match document.field(dictionary, b"Contents", budget) {
            Field::Absent | Field::Present(_, Deref::Null(_)) => {}
            Field::Duplicate(..) => self.malformed(&page.origin, "page Contents given twice"),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap(reason)?;
            }
            Field::Present(_, Deref::Value(value)) => match value.object() {
                Some(object) if object.stream.is_some() => streams.push(Arc::clone(object)),
                _ => match value.value().as_array() {
                    Some(items) => {
                        for item in items {
                            match document.deref(item, budget) {
                                Deref::Value(v) => match v.object() {
                                    Some(o) if o.stream.is_some() => streams.push(Arc::clone(o)),
                                    _ => self.malformed(
                                        &page.origin,
                                        "page Contents element is not a stream",
                                    ),
                                },
                                Deref::Incomplete(reason) => self.gap(reason)?,
                                _ => {}
                            }
                        }
                    }
                    None => self.malformed(&page.origin, "page Contents is not a stream or array"),
                },
            },
            _ => {}
        }
        Ok(streams)
    }

    /// Queues the appearance streams of a page's annotations (§12.5.5).
    fn annotations(
        &mut self,
        index: usize,
        page: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let document = self.document;
        let Some(dictionary) = page.body.as_dictionary() else {
            return Ok(());
        };
        let annots = match document.field(dictionary, b"Annots", budget) {
            Field::Present(_, Deref::Value(value)) => value,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return self.gap(reason);
            }
            _ => return Ok(()),
        };
        let Some(items) = annots.value().as_array() else {
            return Ok(());
        };
        for item in items {
            budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
            let annotation = match document.deref(item, budget) {
                Deref::Value(v) => v,
                Deref::Incomplete(reason) => {
                    self.gap(reason)?;
                    continue;
                }
                _ => continue,
            };
            let Some(annotation) = annotation.value().as_dictionary() else {
                continue;
            };
            let appearance = match document.field(annotation, b"AP", budget) {
                Field::Present(_, Deref::Value(value)) => value,
                Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                    self.gap(reason)?;
                    continue;
                }
                _ => continue,
            };
            let Some(appearance) = appearance.value().as_dictionary() else {
                continue;
            };
            for key in [b"N", b"R", b"D"] {
                let value = match document.field(appearance, key, budget) {
                    Field::Present(_, Deref::Value(value)) => value,
                    Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                        self.gap(reason)?;
                        continue;
                    }
                    _ => continue,
                };
                if let Some(object) = value.object().filter(|o| o.stream.is_some()) {
                    self.appearances.push((index, object.origin.id));
                    self.push_stream(ContentContext::Appearance, object, None, budget)?;
                    continue;
                }
                // A subdictionary of appearance states.
                let Some(states) = value.value().as_dictionary() else {
                    continue;
                };
                for state in states.iter() {
                    match document.deref(&state.value, budget) {
                        Deref::Value(v) => {
                            if let Some(object) = v.object().filter(|o| o.stream.is_some()) {
                                self.appearances.push((index, object.origin.id));
                                self.push_stream(ContentContext::Appearance, object, None, budget)?;
                            }
                        }
                        Deref::Incomplete(reason) => self.gap(reason)?,
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    }

    /// Queues a stream with its own `/Resources`, or `inherited` when it
    /// has none. A stream already queued is skipped.
    fn push_stream(
        &mut self,
        context: ContentContext,
        object: &Arc<ResolvedObject>,
        inherited: Option<&Arc<Scope>>,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        if !self.streams.insert(object.origin.id) {
            return Ok(());
        }
        budget.charge(BudgetKind::Work, 1).map_err(exhausted)?;
        let own = self.own_resources(object, budget)?;
        let explicit = match (&own, &context) {
            (None, ContentContext::Type3Glyph) => inherited.cloned(),
            _ => own.clone(),
        };
        self.explicit.insert(object.origin.id, explicit);
        let resources = match own {
            Some(own) => Some(own),
            None => inherited.cloned(),
        };
        self.queue.push_back(Unit {
            context,
            streams: vec![Arc::clone(object)],
            resources,
            owner: Arc::clone(object),
        });
        Ok(())
    }

    /// The `/Resources` of a stream or dictionary object.
    fn own_resources(
        &mut self,
        object: &Arc<ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<Option<Arc<Scope>>, IncompleteReason> {
        let Some(dictionary) = object.body.as_dictionary() else {
            return Ok(None);
        };
        self.resources_in(dictionary, object.origin, budget)
    }

    fn resources_in(
        &mut self,
        dictionary: &Dictionary,
        container: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<Option<Arc<Scope>>, IncompleteReason> {
        match self.document.field(dictionary, b"Resources", budget) {
            Field::Present(_, Deref::Value(value)) => Ok(self
                .document
                .resources(&value, container)
                .ok()
                .map(|r| scope(&r, value.value().span))),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap(reason)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Queues the content streams the unit's resources hold: Form
    /// XObjects, tiling patterns, Type 3 glyphs and soft-mask groups.
    pub fn expand(&mut self, unit: &Unit, budget: &mut WorkBudget) -> Result<(), IncompleteReason> {
        let Some(scope) = &unit.resources else {
            return Ok(());
        };
        if !self.scopes.insert(scope.key()) {
            return Ok(());
        }
        let resources = scope.resources();
        for category in [
            ResourceCategory::XObject,
            ResourceCategory::Pattern,
            ResourceCategory::Font,
            ResourceCategory::ExtGState,
        ] {
            let value = match self
                .document
                .resource_category(&resources, category, budget)
            {
                CategoryLookup::Present(value) => value,
                CategoryLookup::Incomplete(reason) => {
                    self.gap(reason)?;
                    continue;
                }
                _ => continue,
            };
            let entries = match self.document.resource_entries(&value, budget) {
                CategoryEntries::Named(entries) => entries,
                CategoryEntries::Incomplete(reason) => {
                    self.gap(reason)?;
                    continue;
                }
                _ => continue,
            };
            for entry in entries {
                let object = match &entry.value {
                    Deref::Value(v) => v.object().cloned(),
                    Deref::Incomplete(reason) => {
                        self.gap(reason.clone())?;
                        continue;
                    }
                    _ => continue,
                };
                let dictionary = entry.value.value().and_then(Value::as_dictionary);
                self.record(category, &entry.value, object.as_ref(), value.origin);
                match category {
                    ResourceCategory::XObject => {
                        if let Some(object) = object.filter(|o| self.is_form(o, budget)) {
                            self.push_stream(ContentContext::Form, &object, Some(scope), budget)?;
                        }
                    }
                    ResourceCategory::Pattern => {
                        if let (Some(Discriminator::Valid(1)), Some(object)) =
                            (&entry.discriminator, object)
                            && object.stream.is_some()
                        {
                            self.push_stream(ContentContext::TilingPattern, &object, None, budget)?;
                        }
                    }
                    ResourceCategory::Font => {
                        if let Some(font) = dictionary {
                            let origin = object.as_ref().map_or(value.origin, |o| o.origin);
                            let key = match &object {
                                Some(object) => FontKey::Object(object.origin.id),
                                None => FontKey::Direct {
                                    container: value.origin.id,
                                    span: entry
                                        .value
                                        .value()
                                        .map_or(ByteSpan { start: 0, end: 0 }, |v| v.span),
                                },
                            };
                            self.type3(key, font, origin, scope, budget)?;
                        }
                    }
                    _ => {
                        if let Some(state) = dictionary {
                            self.soft_mask(state, budget)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Keeps an XObject, font or ExtGState for the resource facts.
    fn record(
        &mut self,
        category: ResourceCategory,
        value: &Deref<'_>,
        object: Option<&Arc<ResolvedObject>>,
        container: ObjectOrigin,
    ) {
        let Deref::Value(value) = value else {
            return;
        };
        let key = match object {
            Some(object) => (object.origin.id, object.body.span),
            None => (container.id, value.value().span),
        };
        match category {
            ResourceCategory::XObject => {
                if let Some(object) = object.filter(|o| o.stream.is_some())
                    && self.found_keys.insert(key)
                {
                    self.found.push(FoundResource::XObject(Arc::clone(object)));
                }
            }
            ResourceCategory::Font => {
                if let Some(dictionary) = value.value().as_dictionary()
                    && object.is_none_or(|o| o.stream.is_none())
                    && self.found_keys.insert(key)
                {
                    self.found.push(FoundResource::Font {
                        dictionary: dictionary.clone(),
                        object: object.map(|o| o.origin.id),
                        origin: object.map_or(container, |o| o.origin),
                        span: value.value().span,
                    });
                }
            }
            ResourceCategory::ExtGState => {
                if let Some(dictionary) = value.value().as_dictionary()
                    && object.is_none_or(|o| o.stream.is_none())
                    && self.found_keys.insert(key)
                {
                    self.found.push(FoundResource::ExtGState {
                        dictionary: dictionary.clone(),
                        object: object.map(|o| o.origin.id),
                        origin: object.map_or(container, |o| o.origin),
                        span: value.value().span,
                    });
                }
            }
            _ => {}
        }
    }

    fn is_form(&self, object: &Arc<ResolvedObject>, budget: &mut WorkBudget) -> bool {
        object.stream.is_some()
            && object.body.as_dictionary().is_some_and(|d| {
                self.document
                    .field(d, b"Subtype", budget)
                    .value()
                    .and_then(Value::as_name)
                    == Some(b"Form".as_slice())
            })
    }

    /// The glyph procedures of a Type 3 font (§9.6.5). Glyphs use the
    /// font's `/Resources`, or the resources the font was found in.
    fn type3(
        &mut self,
        key: FontKey,
        font: &Dictionary,
        origin: ObjectOrigin,
        parent: &Arc<Scope>,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let document = self.document;
        if document
            .field(font, b"Subtype", budget)
            .value()
            .and_then(Value::as_name)
            != Some(b"Type3".as_slice())
        {
            return Ok(());
        }
        let own = self.resources_in(font, origin, budget)?;
        let resources = own.as_ref().unwrap_or(parent);
        let procs = match document.field(font, b"CharProcs", budget) {
            Field::Present(_, Deref::Value(value)) => value,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return self.gap(reason);
            }
            _ => return Ok(()),
        };
        let Some(procs) = procs.value().as_dictionary() else {
            return Ok(());
        };
        for glyph in procs.iter() {
            match document.deref(&glyph.value, budget) {
                Deref::Value(v) => {
                    if let Some(object) = v.object().filter(|o| o.stream.is_some()) {
                        self.type3_glyphs
                            .entry(key.clone())
                            .or_default()
                            .push(object.origin.id);
                        self.push_stream(
                            ContentContext::Type3Glyph,
                            object,
                            Some(resources),
                            budget,
                        )?;
                        // Without its own /Resources, a glyph has the
                        // font's, not those the font was found in.
                        if own.is_none()
                            && let Some(explicit) = self.explicit.get_mut(&object.origin.id)
                            && explicit.as_ref().is_some_and(|s| Arc::ptr_eq(s, parent))
                        {
                            *explicit = None;
                        }
                    }
                }
                Deref::Incomplete(reason) => self.gap(reason)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// The transparency group of an ExtGState's soft mask (§11.6.5.2).
    fn soft_mask(
        &mut self,
        state: &Dictionary,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let document = self.document;
        let mask = match document.field(state, b"SMask", budget) {
            Field::Present(_, Deref::Value(value)) => value,
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return self.gap(reason);
            }
            _ => return Ok(()),
        };
        let Some(mask) = mask.value().as_dictionary() else {
            return Ok(());
        };
        match document.field(mask, b"G", budget) {
            Field::Present(_, Deref::Value(value)) => {
                if let Some(object) = value.object().filter(|o| o.stream.is_some()) {
                    let object = Arc::clone(object);
                    self.push_stream(ContentContext::SoftMaskGroup, &object, None, budget)?;
                }
                Ok(())
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.gap(reason)
            }
            _ => Ok(()),
        }
    }
}

fn scope(resources: &Resources<'_>, span: ByteSpan) -> Arc<Scope> {
    Arc::new(Scope {
        dictionary: resources.dictionary.clone(),
        origin: resources.origin,
        span,
    })
}
