//! Whether a page paints with transparency (ISO 32000-1 §11), as veraPDF
//! decides it for `PDPage.containsTransparency`.
//!
//! Each content stream is followed from a fresh transparency state (veraPDF
//! does not inherit it into forms, glyphs or patterns either): `gs` sets
//! the soft mask, blend mode and the stroking and non-stroking alpha, `q`
//! and `Q` save and restore them. At a painting operator the state counts
//! as transparent when it has a soft mask dictionary, a blend mode other
//! than `/Normal`, or, for the parts the operator paints, an alpha below 1.
//! What the operator paints with also counts: a Form XObject with a
//! transparency group or transparent content, an image with a soft mask
//! (`/SMask` stream or `/SMaskInData` above 0), a tiling pattern with
//! transparent content, and the glyphs of a Type 3 font.
//!
//! One simplification: a Type 3 font counts when any of its glyph
//! procedures is transparent, whichever character codes the text shows.

use std::collections::{HashMap, HashSet};

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{
    CategoryLookup, Deref, Document, Field, PageTreeLimits, Resolution, ResourceCategory, ValueRef,
};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use super::discovery::Scope;
use super::fonts::FontKey;
use crate::{Facts, Observation};

/// The transparency of one page: its content and its annotations'
/// appearances.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageTransparencyFact {
    /// Index of the page in document order.
    pub page: usize,
    /// Something on the page is painted with transparency.
    pub transparency: bool,
    /// The page's `/Group` dictionary has a non-null `/CS`.
    pub group_colour_space: bool,
}

/// What a painting operator painted with, to be judged once every stream
/// is scanned.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Painted {
    XObject(ObjRef),
    Pattern(ObjRef),
    Type3(FontKey),
}

/// What one scanned stream contributes.
#[derive(Debug, Default, Clone)]
pub(super) struct StreamTransparency {
    /// A painting operator ran in a transparent state.
    pub direct: bool,
    pub painted: HashSet<Painted>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Base {
    soft_mask: bool,
    blend: bool,
}

#[derive(Debug, Clone, Default)]
struct State {
    base: Base,
    stroke_alpha: bool,
    fill_alpha: bool,
    fill_pattern: Option<ObjRef>,
    stroke_pattern: Option<ObjRef>,
    font: Option<FontKey>,
    mode: i64,
}

/// Which parts an operator paints.
#[derive(Debug, Clone, Copy)]
struct Paints {
    fill: bool,
    stroke: bool,
}

fn paints(operator: &[u8]) -> Option<Paints> {
    let (fill, stroke) = match operator {
        b"S" | b"s" => (false, true),
        b"f" | b"F" | b"f*" | b"sh" | b"Do" => (true, false),
        b"B" | b"B*" | b"b" | b"b*" => (true, true),
        _ => return None,
    };
    Some(Paints { fill, stroke })
}

/// What a text rendering mode paints; modes 3 and 7 and unknown modes
/// paint nothing.
fn text_paints(mode: i64) -> Option<Paints> {
    let (fill, stroke) = match mode {
        0 | 4 => (true, false),
        1 | 5 => (false, true),
        2 | 6 => (true, true),
        _ => return None,
    };
    Some(Paints { fill, stroke })
}

fn below_one(value: &Value) -> Option<bool> {
    match &value.kind {
        ValueKind::Integer(n) | ValueKind::Real(n) => n.as_f64().map(|v| v < 1.0),
        _ => None,
    }
}

type Result_<T> = Result<T, IncompleteReason>;

fn value_of<'v>(
    document: &Document<'_>,
    dictionary: &'v Dictionary,
    key: &[u8],
    budget: &mut WorkBudget,
) -> Result_<Option<ValueRef<'v>>> {
    match document.field(dictionary, key, budget) {
        Field::Present(_, Deref::Value(v)) => Ok(Some(v)),
        Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => Err(reason),
        _ => Ok(None),
    }
}

pub(super) struct TransparencyTracker<'u, 'd, 'a> {
    document: &'d Document<'a>,
    scope: Option<&'u Scope>,
    state: State,
    saved: Vec<State>,
    pub result: StreamTransparency,
}

impl<'u, 'd, 'a> TransparencyTracker<'u, 'd, 'a> {
    pub fn new(document: &'d Document<'a>, scope: Option<&'u Scope>) -> Self {
        Self {
            document,
            scope,
            state: State::default(),
            saved: Vec::new(),
            result: StreamTransparency::default(),
        }
    }

    /// The named entry of a resource category, resolved.
    fn resource(
        &self,
        category: ResourceCategory,
        name: &[u8],
        budget: &mut WorkBudget,
    ) -> Result_<Option<(Value, Option<ObjRef>, bool)>> {
        let Some(scope) = self.scope else {
            return Ok(None);
        };
        let resources = scope.resources();
        let found = match self
            .document
            .resource_category(&resources, category, budget)
        {
            CategoryLookup::Present(value) => value,
            CategoryLookup::Incomplete(reason) => return Err(reason),
            _ => return Ok(None),
        };
        let Some(entries) = found.value.value().as_dictionary() else {
            return Ok(None);
        };
        Ok(value_of(self.document, entries, name, budget)?.map(|v| {
            let object = v.object();
            (
                v.value().clone(),
                object.map(|o| o.origin.id),
                object.is_some_and(|o| o.stream.is_some()),
            )
        }))
    }

    fn ext_gstate(&mut self, name: &[u8], budget: &mut WorkBudget) -> Result_<()> {
        let Some((value, _, _)) = self.resource(ResourceCategory::ExtGState, name, budget)? else {
            return Ok(());
        };
        let Some(state) = value.as_dictionary() else {
            return Ok(());
        };
        let document = self.document;
        if let Some(mask) = value_of(document, state, b"SMask", budget)? {
            self.state.base.soft_mask = mask.value().as_dictionary().is_some();
        }
        if let Some(blend) = value_of(document, state, b"BM", budget)? {
            let normal = |v: &Value| v.as_name() == Some(b"Normal".as_slice());
            self.state.base.blend = match &blend.value().kind {
                ValueKind::Name(_) => !normal(blend.value()),
                ValueKind::Array(items) => match items.as_slice() {
                    [only] => match document.deref(only, budget) {
                        Deref::Value(v) => v.value().as_name().is_some_and(|_| !normal(v.value())),
                        Deref::Incomplete(reason) => return Err(reason),
                        _ => false,
                    },
                    _ => true,
                },
                _ => true,
            };
        }
        if let Some(alpha) = value_of(document, state, b"CA", budget)?
            && let Some(below) = below_one(alpha.value())
        {
            self.state.stroke_alpha = below;
        }
        if let Some(alpha) = value_of(document, state, b"ca", budget)?
            && let Some(below) = below_one(alpha.value())
        {
            self.state.fill_alpha = below;
        }
        Ok(())
    }

    fn font(&self, name: &[u8], budget: &mut WorkBudget) -> Result_<Option<FontKey>> {
        let Some(scope) = self.scope else {
            return Ok(None);
        };
        let resources = scope.resources();
        let category =
            match self
                .document
                .resource_category(&resources, ResourceCategory::Font, budget)
            {
                CategoryLookup::Present(value) => value,
                CategoryLookup::Incomplete(reason) => return Err(reason),
                _ => return Ok(None),
            };
        let Some(fonts) = category.value.value().as_dictionary() else {
            return Ok(None);
        };
        Ok(value_of(self.document, fonts, name, budget)?
            .filter(|v| v.value().as_dictionary().is_some())
            .map(|v| match v.object() {
                Some(object) => FontKey::Object(object.origin.id),
                None => FontKey::Direct {
                    container: category.origin.id,
                    span: v.value().span,
                },
            }))
    }

    fn paint(&mut self, paints: Paints) {
        let state = &self.state;
        let transparent = state.base.soft_mask
            || state.base.blend
            || (paints.fill && state.fill_alpha)
            || (paints.stroke && state.stroke_alpha);
        self.result.direct |= transparent;
        if paints.fill
            && let Some(pattern) = state.fill_pattern
        {
            self.result.painted.insert(Painted::Pattern(pattern));
        }
        if paints.stroke
            && let Some(pattern) = state.stroke_pattern
        {
            self.result.painted.insert(Painted::Pattern(pattern));
        }
    }

    /// Follows one operation. Errors are gaps in transparency evidence.
    pub fn operation(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        let last_name = operands.last().and_then(Value::as_name);
        match operator {
            b"q" => self.saved.push(self.state.clone()),
            b"Q" => {
                if let Some(state) = self.saved.pop() {
                    self.state = state;
                }
            }
            b"gs" => {
                if let Some(name) = last_name {
                    self.ext_gstate(name, budget)?;
                }
            }
            b"cs" | b"g" | b"rg" | b"k" => self.state.fill_pattern = None,
            b"CS" | b"G" | b"RG" | b"K" => self.state.stroke_pattern = None,
            b"scn" | b"SCN" => {
                let pattern = match last_name {
                    Some(name) => self
                        .resource(ResourceCategory::Pattern, name, budget)?
                        .and_then(|(_, object, stream)| object.filter(|_| stream)),
                    None => None,
                };
                if operator == b"scn" {
                    self.state.fill_pattern = pattern;
                } else {
                    self.state.stroke_pattern = pattern;
                }
            }
            b"Tf" => {
                if let [name, _] = operands
                    && let Some(name) = name.as_name()
                {
                    self.state.font = self.font(name, budget)?;
                }
            }
            b"Tr" => {
                if let [mode] = operands
                    && let Some(mode) = mode.as_integer()
                {
                    self.state.mode = mode;
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if let Some(paints) = text_paints(self.state.mode) {
                    self.paint(paints);
                    if let Some(font) = self.state.font.clone() {
                        self.result.painted.insert(Painted::Type3(font));
                    }
                }
            }
            b"Do" => {
                self.paint(Paints {
                    fill: true,
                    stroke: false,
                });
                if let Some(name) = last_name
                    && let Some((_, Some(object), true)) =
                        self.resource(ResourceCategory::XObject, name, budget)?
                {
                    self.result.painted.insert(Painted::XObject(object));
                }
            }
            _ => {
                if let Some(paints) = paints(operator) {
                    self.paint(paints);
                }
            }
        }
        Ok(())
    }

    /// An inline image paints like a fill.
    pub fn inline_image(&mut self) {
        let base = self.state.base;
        self.result.direct |= base.soft_mask || base.blend || self.state.fill_alpha;
    }
}

/// Everything the page judgement needs, gathered while scanning.
#[derive(Debug, Default)]
pub(super) struct Gathered {
    /// By page index.
    pub pages: HashMap<usize, StreamTransparency>,
    /// Other streams, by object.
    pub streams: HashMap<ObjRef, StreamTransparency>,
}

/// How far the judgement got.
enum Verdict {
    Transparent,
    Opaque,
    Unknown(IncompleteReason),
}

struct Judge<'g, 'd, 'a> {
    document: &'d Document<'a>,
    gathered: &'g Gathered,
    type3_glyphs: &'g HashMap<FontKey, Vec<ObjRef>>,
    memo: HashMap<Painted, bool>,
    /// What is being judged now; a loop back counts as opaque, as in
    /// veraPDF.
    active: HashSet<Painted>,
    gap: Option<IncompleteReason>,
}

impl Judge<'_, '_, '_> {
    fn stream(&mut self, stream: &StreamTransparency, budget: &mut WorkBudget) -> bool {
        if stream.direct {
            return true;
        }
        let mut painted: Vec<&Painted> = stream.painted.iter().collect();
        painted.sort_by_key(|p| format!("{p:?}"));
        painted.into_iter().any(|p| self.painted(p, budget))
    }

    fn object_stream(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        match self.gathered.streams.get(&object) {
            Some(stream) => self.stream(stream, budget),
            None => {
                self.gap.get_or_insert(IncompleteReason::Unsupported {
                    feature: "content stream that could not be scanned",
                });
                false
            }
        }
    }

    fn painted(&mut self, painted: &Painted, budget: &mut WorkBudget) -> bool {
        if let Some(&known) = self.memo.get(painted) {
            return known;
        }
        if !self.active.insert(painted.clone()) {
            return false;
        }
        let verdict = match painted {
            Painted::XObject(object) => self.xobject(*object, budget),
            Painted::Pattern(object) => self.object_stream(*object, budget),
            Painted::Type3(font) => match self.type3_glyphs.get(font) {
                Some(glyphs) => {
                    let glyphs = glyphs.clone();
                    glyphs.into_iter().any(|g| self.object_stream(g, budget))
                }
                None => false,
            },
        };
        self.active.remove(painted);
        self.memo.insert(painted.clone(), verdict);
        verdict
    }

    fn xobject(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        self.decide(object, false, budget)
    }

    /// An annotation appearance: a form, whatever its `/Subtype`.
    fn appearance(&mut self, object: ObjRef, budget: &mut WorkBudget) -> bool {
        self.decide(object, true, budget)
    }

    fn decide(&mut self, object: ObjRef, appearance: bool, budget: &mut WorkBudget) -> bool {
        match self.xobject_entries(object, appearance, budget) {
            Verdict::Transparent => true,
            Verdict::Opaque => false,
            Verdict::Unknown(reason) => {
                self.gap.get_or_insert(reason);
                false
            }
        }
    }

    fn xobject_entries(
        &mut self,
        object: ObjRef,
        appearance: bool,
        budget: &mut WorkBudget,
    ) -> Verdict {
        let document = self.document;
        let resolved = match document.resolve(object, budget) {
            Resolution::Object(resolved) => resolved,
            Resolution::Incomplete(reason) => return Verdict::Unknown(reason),
            _ => return Verdict::Opaque,
        };
        let Some(dictionary) = resolved.body.as_dictionary() else {
            return Verdict::Opaque;
        };
        let read =
            |key: &[u8], budget: &mut WorkBudget| value_of(document, dictionary, key, budget);
        let subtype = match read(b"Subtype", budget) {
            Ok(v) => v.and_then(|v| v.value().as_name().map(<[u8]>::to_vec)),
            Err(reason) => return Verdict::Unknown(reason),
        };
        let subtype = if appearance {
            Some(b"Form".to_vec())
        } else {
            subtype
        };
        match subtype.as_deref() {
            Some(b"Image") => {
                let mask = match read(b"SMask", budget) {
                    Ok(v) => v.is_some_and(|v| v.object().is_some_and(|o| o.stream.is_some())),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                let in_data = match read(b"SMaskInData", budget) {
                    Ok(v) => v.is_some_and(|v| match &v.value().kind {
                        ValueKind::Integer(n) | ValueKind::Real(n) => {
                            n.as_f64().is_some_and(|n| n > 0.0)
                        }
                        _ => false,
                    }),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                if mask || in_data {
                    Verdict::Transparent
                } else {
                    Verdict::Opaque
                }
            }
            Some(b"Form") => {
                let group = match read(b"Group", budget) {
                    Ok(v) => v.map(|v| v.value().clone()),
                    Err(reason) => return Verdict::Unknown(reason),
                };
                if let Some(group) = group.as_ref().and_then(Value::as_dictionary) {
                    match value_of(document, group, b"S", budget) {
                        Ok(Some(s)) if s.value().as_name() == Some(b"Transparency".as_slice()) => {
                            return Verdict::Transparent;
                        }
                        Err(reason) => return Verdict::Unknown(reason),
                        _ => {}
                    }
                }
                if self.object_stream(object, budget) {
                    Verdict::Transparent
                } else {
                    Verdict::Opaque
                }
            }
            _ => Verdict::Opaque,
        }
    }
}

/// The transparency of every page, once all streams are scanned.
pub(super) fn pages(
    document: &Document<'_>,
    gathered: &Gathered,
    appearances: &[(usize, ObjRef)],
    type3_glyphs: &HashMap<FontKey, Vec<ObjRef>>,
    completeness: &Completeness,
    budget: &mut WorkBudget,
) -> Facts<PageTransparencyFact> {
    let tree = document.page_tree(PageTreeLimits::default(), budget);
    let mut judge = Judge {
        document,
        gathered,
        type3_glyphs,
        memo: HashMap::new(),
        active: HashSet::new(),
        gap: None,
    };
    let mut observations = Vec::new();
    for index in 0..tree.pages.len() {
        let Some(page) = tree.page(index) else {
            continue;
        };
        let Some(dictionary) = page.object.body.as_dictionary() else {
            continue;
        };
        let group_colour_space = match value_of(document, dictionary, b"Group", budget) {
            Ok(Some(group)) => match group.value().as_dictionary() {
                Some(group) => match value_of(document, group, b"CS", budget) {
                    Ok(cs) => cs.is_some(),
                    Err(reason) => {
                        judge.gap.get_or_insert(reason);
                        false
                    }
                },
                None => false,
            },
            Ok(None) => false,
            Err(reason) => {
                judge.gap.get_or_insert(reason);
                false
            }
        };
        let content = match gathered.pages.get(&index) {
            Some(stream) => judge.stream(stream, budget),
            None => {
                judge.gap.get_or_insert(IncompleteReason::Unsupported {
                    feature: "page content that could not be scanned",
                });
                false
            }
        };
        let transparency = content
            || appearances
                .iter()
                .filter(|(p, _)| *p == index)
                .any(|(_, object)| judge.appearance(*object, budget));
        observations.push(Observation {
            fact: PageTransparencyFact {
                page: index,
                transparency,
                group_colour_space,
            },
            provenance: page.object.origin.provenance(),
        });
    }
    let completeness = match (&tree.completeness, completeness, judge.gap) {
        (Completeness::Incomplete(reason), _, _) | (_, Completeness::Incomplete(reason), _) => {
            Completeness::Incomplete(reason.clone())
        }
        (_, _, Some(reason)) => Completeness::Incomplete(reason),
        _ => Completeness::Complete,
    };
    Facts {
        observations,
        completeness,
    }
}
