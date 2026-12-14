//! The painting state of one content stream: what veraPDF tracks for
//! transparency (soft mask, blend mode, alpha) and for overprinting (the
//! current fill and stroke colour spaces, `OP`, `op` and `OPM`), and what
//! each painting operator paints with.
//!
//! Transparency starts fresh in every stream, as in veraPDF. The
//! overprint state of a Form XObject or Type 3 glyph is inherited from the
//! content that paints it, so values the stream has not set itself stay
//! [`Sym::Inherited`] until the caller's state is known.

use std::collections::{HashMap, HashSet};

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CategoryLookup, Deref, Document, Field, ResourceCategory, ValueRef};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use super::ContentContext;
use super::discovery::Scope;
use super::fonts::FontKey;

/// What a painting operator painted with, to be judged once every stream
/// is scanned.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Painted {
    XObject(ObjRef),
    Pattern(ObjRef),
    Type3(FontKey),
}

/// What scanning gathered from every stream.
#[derive(Debug)]
pub(super) struct Gathered<T> {
    /// By page index.
    pub pages: HashMap<usize, T>,
    /// Other streams, by object.
    pub streams: HashMap<ObjRef, T>,
}

impl<T> Default for Gathered<T> {
    fn default() -> Self {
        Self {
            pages: HashMap::new(),
            streams: HashMap::new(),
        }
    }
}

impl<T> Gathered<T> {
    pub fn insert(&mut self, context: &ContentContext, stream: ObjRef, found: T) {
        match context {
            ContentContext::Page { index } => {
                self.pages.insert(*index, found);
            }
            _ => {
                self.streams.insert(stream, found);
            }
        }
    }
}

/// What one scanned stream contributes to transparency.
#[derive(Debug, Default, Clone)]
pub(super) struct StreamTransparency {
    /// A painting operator ran in a transparent state.
    pub direct: bool,
    pub painted: HashSet<Painted>,
}

/// A value of the overprint state: set in this stream, or taken from the
/// content that paints it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Sym<T> {
    Inherited,
    Known(T),
}

impl<T: Copy> Sym<T> {
    pub fn resolve(self, inherited: T) -> T {
        match self {
            Self::Inherited => inherited,
            Self::Known(value) => value,
        }
    }
}

/// A current colour space, as far as overprinting cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SpaceKind {
    /// An ICCBased space with `/N 4`, by its profile stream.
    IccCmyk(ObjRef),
    Other,
}

/// The overprint state of one painted side, or of a whole graphics state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct OverprintState {
    pub fill_space: Sym<SpaceKind>,
    pub stroke_space: Sym<SpaceKind>,
    pub fill_overprint: Sym<bool>,
    pub stroke_overprint: Sym<bool>,
    pub mode: Sym<i64>,
}

impl OverprintState {
    const INHERITED: Self = Self {
        fill_space: Sym::Inherited,
        stroke_space: Sym::Inherited,
        fill_overprint: Sym::Inherited,
        stroke_overprint: Sym::Inherited,
        mode: Sym::Inherited,
    };

    /// The initial graphics state (DeviceGray, no overprint, mode 0).
    pub const INITIAL: Concrete = Concrete {
        fill_space: SpaceKind::Other,
        stroke_space: SpaceKind::Other,
        fill_overprint: false,
        stroke_overprint: false,
        mode: 0,
    };

    pub fn resolve(&self, inherited: &Concrete) -> Concrete {
        Concrete {
            fill_space: self.fill_space.resolve(inherited.fill_space),
            stroke_space: self.stroke_space.resolve(inherited.stroke_space),
            fill_overprint: self.fill_overprint.resolve(inherited.fill_overprint),
            stroke_overprint: self.stroke_overprint.resolve(inherited.stroke_overprint),
            mode: self.mode.resolve(inherited.mode),
        }
    }
}

/// An overprint state with every value known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Concrete {
    pub fill_space: SpaceKind,
    pub stroke_space: SpaceKind,
    pub fill_overprint: bool,
    pub stroke_overprint: bool,
    pub mode: i64,
}

/// What a painting operator paints, and in which state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct OverprintPaint {
    pub fill: bool,
    pub stroke: bool,
    pub state: OverprintState,
}

/// Content that inherits the state it is painted in.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Invoked {
    Form(ObjRef),
    Type3(FontKey),
}

/// Content a stream causes to be run, with the page's resources as the
/// fallback for names its own resources lack.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Child {
    /// An XObject painted with `Do` (a form, when it is one).
    XObject(ObjRef),
    /// A tiling pattern selected with `scn`/`SCN`.
    Pattern(ObjRef),
    /// A Type 3 font text is shown with.
    Type3(FontKey),
    /// The group of a soft mask set with `gs`.
    SoftMask(ObjRef),
}

/// The resource names a stream looks up, and what it runs.
#[derive(Debug, Default, Clone)]
pub(super) struct StreamResources {
    pub context: Option<ContentContext>,
    /// Distinct names by category, with where each was first used.
    pub names: Vec<(ResourceCategory, Vec<u8>, Provenance)>,
    pub children: Vec<Child>,
}

/// What one scanned stream contributes to overprinting.
#[derive(Debug, Default, Clone)]
pub(super) struct StreamOverprint {
    pub context: Option<ContentContext>,
    /// Distinct paints, with where each was first seen.
    pub paints: Vec<(OverprintPaint, Provenance)>,
    pub invoked: Vec<(Invoked, OverprintState)>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Base {
    soft_mask: bool,
    blend: bool,
}

#[derive(Debug, Clone)]
struct State {
    base: Base,
    stroke_alpha: bool,
    fill_alpha: bool,
    fill_pattern: Option<ObjRef>,
    stroke_pattern: Option<ObjRef>,
    font: Option<FontKey>,
    text_mode: i64,
    overprint: OverprintState,
}

impl Default for State {
    fn default() -> Self {
        Self {
            base: Base::default(),
            stroke_alpha: false,
            fill_alpha: false,
            fill_pattern: None,
            stroke_pattern: None,
            font: None,
            text_mode: 0,
            overprint: OverprintState::INHERITED,
        }
    }
}

/// Which parts an operator paints.
#[derive(Debug, Clone, Copy)]
struct Paints {
    fill: bool,
    stroke: bool,
}

/// Path painting operators. `sh` and `Do` paint like a fill for
/// transparency but are not path painting for overprinting.
fn paints(operator: &[u8]) -> Option<(Paints, bool)> {
    let (fill, stroke, path) = match operator {
        b"S" | b"s" => (false, true, true),
        b"f" | b"F" | b"f*" => (true, false, true),
        b"sh" | b"Do" => (true, false, false),
        b"B" | b"B*" | b"b" | b"b*" => (true, true, true),
        _ => return None,
    };
    Some((Paints { fill, stroke }, path))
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

pub(super) fn value_of<'v>(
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

/// Colour space family names that need no resource.
fn is_family(name: &[u8]) -> bool {
    matches!(
        name,
        b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" | b"Pattern"
    )
}

/// Deepest chain of named colour spaces followed.
const SPACE_DEPTH: usize = 4;

pub(super) struct PaintTracker<'u, 'd, 'a> {
    document: &'d Document<'a>,
    scope: Option<&'u Scope>,
    state: State,
    saved: Vec<State>,
    pub transparency: StreamTransparency,
    pub overprint: StreamOverprint,
    seen_paints: HashSet<OverprintPaint>,
    seen_invoked: HashSet<(Invoked, OverprintState)>,
    pub resources: StreamResources,
    seen_names: HashSet<(ResourceCategory, Vec<u8>)>,
    seen_children: HashSet<Child>,
}

impl<'u, 'd, 'a> PaintTracker<'u, 'd, 'a> {
    pub fn new(
        document: &'d Document<'a>,
        scope: Option<&'u Scope>,
        context: ContentContext,
    ) -> Self {
        Self {
            document,
            scope,
            state: State::default(),
            saved: Vec::new(),
            transparency: StreamTransparency::default(),
            overprint: StreamOverprint {
                context: Some(context.clone()),
                ..StreamOverprint::default()
            },
            seen_paints: HashSet::new(),
            seen_invoked: HashSet::new(),
            resources: StreamResources {
                context: Some(context),
                ..StreamResources::default()
            },
            seen_names: HashSet::new(),
            seen_children: HashSet::new(),
        }
    }

    /// The named entry of a resource category, resolved: its value, its
    /// object and whether that object is a stream.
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
            let mask = mask.value().as_dictionary().cloned();
            self.state.base.soft_mask = mask.is_some();
            if let Some(mask) = mask
                && let Some(group) = value_of(document, &mask, b"G", budget)?
                && let Some(object) = group.object().filter(|o| o.stream.is_some())
            {
                let id = object.origin.id;
                self.child(Child::SoftMask(id));
            }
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
        // veraPDF: /op falls back to /OP; values that are not booleans
        // (or, for /OPM, integers) leave the state as it was.
        let boolean = |v: Option<ValueRef<'_>>| match v.map(|v| v.value().kind.clone()) {
            Some(ValueKind::Boolean(b)) => Some(b),
            _ => None,
        };
        let stroke = boolean(value_of(document, state, b"OP", budget)?);
        let fill = boolean(value_of(document, state, b"op", budget)?).or(stroke);
        if let Some(stroke) = stroke {
            self.state.overprint.stroke_overprint = Sym::Known(stroke);
        }
        if let Some(fill) = fill {
            self.state.overprint.fill_overprint = Sym::Known(fill);
        }
        if let Some(mode) =
            value_of(document, state, b"OPM", budget)?.and_then(|v| v.value().as_integer())
        {
            self.state.overprint.mode = Sym::Known(mode);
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

    /// The space a `cs`/`CS` operand or a device operator selects. Device
    /// spaces are replaced by the default colour space of the resources.
    fn space_named(
        &self,
        name: &[u8],
        depth: usize,
        budget: &mut WorkBudget,
    ) -> Result_<SpaceKind> {
        if depth > SPACE_DEPTH {
            return Ok(SpaceKind::Other);
        }
        let lookup: &[u8] = match name {
            b"DeviceGray" => b"DefaultGray",
            b"DeviceRGB" => b"DefaultRGB",
            b"DeviceCMYK" => b"DefaultCMYK",
            b"Pattern" | b"CalGray" | b"CalRGB" | b"Lab" => return Ok(SpaceKind::Other),
            other => other,
        };
        match self.resource(ResourceCategory::ColorSpace, lookup, budget)? {
            Some((value, _, _)) => self.space_value(&value, depth + 1, budget),
            None => Ok(SpaceKind::Other),
        }
    }

    fn space_value(
        &self,
        value: &Value,
        depth: usize,
        budget: &mut WorkBudget,
    ) -> Result_<SpaceKind> {
        if let Some(name) = value.as_name() {
            // A device name inside a resource is taken as written.
            return match name {
                b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK" => Ok(SpaceKind::Other),
                _ => self.space_named(name, depth, budget),
            };
        }
        let Some(items) = value.as_array() else {
            return Ok(SpaceKind::Other);
        };
        let [family, profile, ..] = items else {
            return Ok(SpaceKind::Other);
        };
        let family = match self.document.deref(family, budget) {
            Deref::Value(v) => v.value().as_name().map(<[u8]>::to_vec),
            Deref::Incomplete(reason) => return Err(reason),
            _ => None,
        };
        if family.as_deref() != Some(b"ICCBased") {
            return Ok(SpaceKind::Other);
        }
        let Some(reference) = profile.as_reference() else {
            return Ok(SpaceKind::Other);
        };
        let stream = match self.document.deref(profile, budget) {
            Deref::Value(v) => v,
            Deref::Incomplete(reason) => return Err(reason),
            _ => return Ok(SpaceKind::Other),
        };
        let Some(dictionary) = stream.value().as_dictionary() else {
            return Ok(SpaceKind::Other);
        };
        let components =
            value_of(self.document, dictionary, b"N", budget)?.and_then(|n| n.value().as_integer());
        Ok(if components == Some(4) {
            SpaceKind::IccCmyk(reference)
        } else {
            SpaceKind::Other
        })
    }

    fn paint(&mut self, paints: Paints, overprint: bool, at: Provenance) {
        let state = &self.state;
        let transparent = state.base.soft_mask
            || state.base.blend
            || (paints.fill && state.fill_alpha)
            || (paints.stroke && state.stroke_alpha);
        self.transparency.direct |= transparent;
        if paints.fill
            && let Some(pattern) = state.fill_pattern
        {
            self.transparency.painted.insert(Painted::Pattern(pattern));
        }
        if paints.stroke
            && let Some(pattern) = state.stroke_pattern
        {
            self.transparency.painted.insert(Painted::Pattern(pattern));
        }
        if overprint {
            let paint = OverprintPaint {
                fill: paints.fill,
                stroke: paints.stroke,
                state: self.state.overprint,
            };
            if self.seen_paints.insert(paint) {
                self.overprint.paints.push((paint, at));
            }
        }
    }

    fn uses(&mut self, category: ResourceCategory, name: &[u8], at: Provenance) {
        if self.seen_names.insert((category, name.to_vec())) {
            self.resources.names.push((category, name.to_vec(), at));
        }
    }

    fn child(&mut self, child: Child) {
        if self.seen_children.insert(child.clone()) {
            self.resources.children.push(child);
        }
    }

    fn invoke(&mut self, invoked: Invoked) {
        let key = (invoked, self.state.overprint);
        if self.seen_invoked.insert(key.clone()) {
            self.overprint.invoked.push(key);
        }
    }

    /// Follows one operation. Errors are gaps in painting evidence.
    pub fn operation(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        at: Provenance,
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
                    self.uses(ResourceCategory::ExtGState, name, at);
                    self.ext_gstate(name, budget)?;
                }
            }
            b"sh" => {
                if let Some(name) = last_name {
                    self.uses(ResourceCategory::Shading, name, at);
                }
                self.paint(
                    Paints {
                        fill: true,
                        stroke: false,
                    },
                    false,
                    at,
                );
            }
            b"BDC" | b"DP" => {
                if let [_, properties] = operands
                    && let Some(name) = properties.as_name()
                {
                    self.uses(ResourceCategory::Properties, name, at);
                }
            }
            b"g" | b"rg" | b"k" | b"G" | b"RG" | b"K" => {
                let device: &[u8] = match operator {
                    b"g" | b"G" => b"DeviceGray",
                    b"rg" | b"RG" => b"DeviceRGB",
                    _ => b"DeviceCMYK",
                };
                let space = Sym::Known(self.space_named(device, 0, budget)?);
                if operator[0].is_ascii_lowercase() {
                    self.state.fill_pattern = None;
                    self.state.overprint.fill_space = space;
                } else {
                    self.state.stroke_pattern = None;
                    self.state.overprint.stroke_space = space;
                }
            }
            b"cs" | b"CS" => {
                if let Some(name) = last_name
                    && !is_family(name)
                {
                    self.uses(ResourceCategory::ColorSpace, name, at);
                }
                let space = Sym::Known(match last_name {
                    Some(name) => self.space_named(name, 0, budget)?,
                    None => SpaceKind::Other,
                });
                if operator == b"cs" {
                    self.state.fill_pattern = None;
                    self.state.overprint.fill_space = space;
                } else {
                    self.state.stroke_pattern = None;
                    self.state.overprint.stroke_space = space;
                }
            }
            b"scn" | b"SCN" => {
                if let Some(name) = last_name {
                    self.uses(ResourceCategory::Pattern, name, at);
                }
                let pattern = match last_name {
                    Some(name) => self
                        .resource(ResourceCategory::Pattern, name, budget)?
                        .and_then(|(_, object, stream)| object.filter(|_| stream)),
                    None => None,
                };
                if let Some(pattern) = pattern {
                    self.child(Child::Pattern(pattern));
                }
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
                    self.uses(ResourceCategory::Font, name, at);
                    self.state.font = self.font(name, budget)?;
                }
            }
            b"Tr" => {
                if let [mode] = operands
                    && let Some(mode) = mode.as_integer()
                {
                    self.state.text_mode = mode;
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if let Some(font) = self.state.font.clone() {
                    self.child(Child::Type3(font));
                }
                if let Some(paints) = text_paints(self.state.text_mode) {
                    self.paint(paints, true, at);
                    if let Some(font) = self.state.font.clone() {
                        self.transparency
                            .painted
                            .insert(Painted::Type3(font.clone()));
                        self.invoke(Invoked::Type3(font));
                    }
                }
            }
            b"Do" => {
                self.paint(
                    Paints {
                        fill: true,
                        stroke: false,
                    },
                    false,
                    at,
                );
                if let Some(name) = last_name {
                    self.uses(ResourceCategory::XObject, name, at);
                }
                if let Some(name) = last_name
                    && let Some((_, Some(object), true)) =
                        self.resource(ResourceCategory::XObject, name, budget)?
                {
                    self.transparency.painted.insert(Painted::XObject(object));
                    self.invoke(Invoked::Form(object));
                    self.child(Child::XObject(object));
                }
            }
            _ => {
                if let Some((paints, path)) = paints(operator) {
                    self.paint(paints, path, at);
                }
            }
        }
        Ok(())
    }

    /// An inline image paints like a fill; a colour space it names is a
    /// resource.
    pub fn inline_image(&mut self, entries: &Dictionary, at: Provenance) {
        if let Some(name) = entries
            .iter()
            .find(|e| e.key == b"CS" || e.key == b"ColorSpace")
            .and_then(|e| e.value.as_name())
            && !is_family(name)
            && !matches!(name, b"G" | b"RGB" | b"CMYK" | b"I" | b"Indexed")
        {
            self.uses(ResourceCategory::ColorSpace, name, at);
        }
        let base = self.state.base;
        self.transparency.direct |= base.soft_mask || base.blend || self.state.fill_alpha;
    }
}
