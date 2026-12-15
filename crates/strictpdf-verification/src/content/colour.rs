//! Colour spaces content puts to use (ISO 32000-1 §8.6): which device
//! and ICC-based spaces painting relies on, after default colour spaces
//! (§8.6.5.6) are applied.
//!
//! A use is a colour operator (`g`, `rg`, `k` and their stroking forms),
//! a colour space selected with `cs`/`CS`, a painted image (`Do`, inline),
//! or a shading (`sh`). Spaces are followed into Indexed bases, Separation
//! and DeviceN alternates and the underlying space of a Pattern space.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{
    CategoryLookup, Deref, Document, Field, ResolvedObject, ResourceCategory,
};
use strictpdf_parser::Value;

use super::ContentContext;
use super::discovery::Scope;
use super::graphics::JpxData;
use super::paint::value_of;
use crate::Observation;
use crate::colour::icc::{IccHeader, profile_header};

use super::spot::{self, SpotColourFact, SpotSpace, Spots};

/// What colour tracking reports.
#[derive(Debug, Default)]
pub(super) struct ColourOut {
    pub uses: Vec<Observation<ColourUseFact>>,
    pub spots: Vec<Observation<SpotColourFact>>,
}

/// A device colour space family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeviceFamily {
    Gray,
    Rgb,
    Cmyk,
}

/// A colour space that painting relies on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColourSpaceUse {
    /// A device space with no default colour space replacing it.
    Device(DeviceFamily),
    /// An ICCBased space; `components` is its `/N` when an integer.
    IccBased {
        profile: ObjRef,
        header: IccHeader,
        components: Option<i64>,
    },
}

/// How content puts a colour space to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ColourSource {
    /// `g`, `G`, `rg`, `RG`, `k`, `K`.
    ColourOperator,
    /// `cs` or `CS`.
    SelectedSpace,
    /// An image XObject painted with `Do`.
    Image,
    InlineImage,
    /// A shading painted with `sh`.
    Shading,
    /// The `/CS` of a page's or form's `/Group` (the blending colour space
    /// of a transparency group). Taken as written: default colour spaces do
    /// not replace it (veraPDF `PDGroup`).
    Group,
    /// Painting (a path, or text) with the initial colour, DeviceGray, in
    /// page content or an annotation appearance before any colour is set
    /// (ISO 32000-1 Table 52; veraPDF's path and text operators' colour
    /// spaces).
    InitialColour,
}

/// One colour space use, reported once per stream, space and source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColourUseFact {
    pub space: ColourSpaceUse,
    pub source: ColourSource,
    pub context: ContentContext,
}

/// Deepest nesting of colour spaces followed (Indexed in Separation …).
const DEPTH: usize = 8;

/// Colour state shared across the scan: decoded profile headers.
#[derive(Debug, Default)]
pub(super) struct Profiles {
    headers: HashMap<ObjRef, Result<IccHeader, IncompleteReason>>,
}

/// Per-unit colour tracking.
pub(super) struct Tracker<'u, 'd, 'a> {
    document: &'d Document<'a>,
    scope: Option<&'u Scope>,
    context: ContentContext,
    seen: HashSet<(ColourSpaceUse, ColourSource)>,
    /// Named resources already read, by category and name.
    named: HashMap<(ResourceCategory, Vec<u8>), Option<Named>>,
    spots: Spots,
    /// Whether the fill and the stroke colour are still the initial ones,
    /// with the states saved by `q`. Only tracked where the initial state
    /// is known (page content, appearances); elsewhere it is inherited.
    initial: Option<Initial>,
    saved: Vec<Option<Initial>>,
}

/// The initial-colour state of one graphics state.
#[derive(Debug, Clone, Copy)]
struct Initial {
    fill: bool,
    stroke: bool,
    text_mode: i64,
}

/// What a path painting operator paints: fill, stroke.
fn path_paints(operator: &[u8]) -> Option<(bool, bool)> {
    Some(match operator {
        b"S" | b"s" => (false, true),
        b"f" | b"F" | b"f*" => (true, false),
        b"B" | b"B*" | b"b" | b"b*" => (true, true),
        _ => return None,
    })
}

/// What a text rendering mode paints: fill, stroke.
fn text_paints(mode: i64) -> (bool, bool) {
    match mode {
        0 | 4 => (true, false),
        1 | 5 => (false, true),
        2 | 6 => (true, true),
        _ => (false, false),
    }
}

/// Content that starts from the initial graphics state rather than one
/// it inherits.
fn context_of_initial(context: &ContentContext) -> bool {
    matches!(
        context,
        ContentContext::Page { .. } | ContentContext::Appearance
    )
}

/// A named resource, owned.
#[derive(Debug, Clone)]
struct Named {
    value: Value,
    /// The indirect object the value is, when it is one.
    object: Option<Arc<ResolvedObject>>,
}

type Result_<T> = Result<T, IncompleteReason>;

/// The JPEG 2000 enumerated colour space CMYK (ISO/IEC 15444-2 M.11.7.2).
const JPX_CMYK: i64 = 12;

impl<'u, 'd, 'a> Tracker<'u, 'd, 'a> {
    pub fn new(
        document: &'d Document<'a>,
        scope: Option<&'u Scope>,
        context: ContentContext,
    ) -> Self {
        let initial = context_of_initial(&context);
        Self {
            document,
            scope,
            context,
            seen: HashSet::new(),
            named: HashMap::new(),
            spots: Spots::default(),
            initial: initial.then_some(Initial {
                fill: true,
                stroke: true,
                text_mode: 0,
            }),
            saved: Vec::new(),
        }
    }

    /// Follows `q`, `Q`, `Tr` and colour setting, and records the initial
    /// DeviceGray when something is painted with it.
    fn initial_colour(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        uses: &mut Vec<ColourSpaceUse>,
        profiles: &mut Profiles,
        budget: &mut WorkBudget,
    ) -> Result_<bool> {
        let painted = match operator {
            b"q" => {
                self.saved.push(self.initial);
                return Ok(false);
            }
            b"Q" => {
                if let Some(state) = self.saved.pop() {
                    self.initial = state;
                }
                return Ok(false);
            }
            _ => {
                let Some(state) = self.initial.as_mut() else {
                    return Ok(false);
                };
                match operator {
                    // `sc` and `scn` change the colour, not its space.
                    b"g" | b"rg" | b"k" | b"cs" => {
                        state.fill = false;
                        None
                    }
                    b"G" | b"RG" | b"K" | b"CS" => {
                        state.stroke = false;
                        None
                    }
                    b"Tr" => {
                        if let Some(mode) = operands.last().and_then(Value::as_integer) {
                            state.text_mode = mode;
                        }
                        None
                    }
                    b"Tj" | b"TJ" | b"'" | b"\"" => {
                        let (fill, stroke) = text_paints(state.text_mode);
                        Some((fill && state.fill) || (stroke && state.stroke))
                    }
                    _ => path_paints(operator)
                        .map(|(fill, stroke)| (fill && state.fill) || (stroke && state.stroke)),
                }
            }
        };
        if painted != Some(true) {
            return Ok(false);
        }
        self.device(DeviceFamily::Gray, false, profiles, uses, budget)?;
        Ok(true)
    }

    /// Records the spaces an operation uses. Errors are gaps in colour
    /// evidence only.
    pub fn operation(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        at: Provenance,
        profiles: &mut Profiles,
        out: &mut ColourOut,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        self.spots.pending.clear();
        let mut uses = Vec::new();
        if self.initial_colour(operator, operands, &mut uses, profiles, budget)? {
            self.record(uses, ColourSource::InitialColour, at, out);
            return Ok(());
        }
        let source = match operator {
            b"g" | b"G" => {
                self.device(DeviceFamily::Gray, false, profiles, &mut uses, budget)?;
                ColourSource::ColourOperator
            }
            b"rg" | b"RG" => {
                self.device(DeviceFamily::Rgb, false, profiles, &mut uses, budget)?;
                ColourSource::ColourOperator
            }
            b"k" | b"K" => {
                self.device(DeviceFamily::Cmyk, false, profiles, &mut uses, budget)?;
                ColourSource::ColourOperator
            }
            b"cs" | b"CS" => {
                if let Some(name) = operands.last().and_then(Value::as_name) {
                    self.name(name, false, false, 0, profiles, &mut uses, budget)?;
                }
                ColourSource::SelectedSpace
            }
            b"Do" => {
                let Some(name) = operands.last().and_then(Value::as_name) else {
                    return Ok(());
                };
                let Some(image) = self.lookup(ResourceCategory::XObject, name, budget)? else {
                    return Ok(());
                };
                let Some(dictionary) = image.value.as_dictionary() else {
                    return Ok(());
                };
                let field = |key: &[u8], budget: &mut WorkBudget| {
                    self.document
                        .field(dictionary, key, budget)
                        .value()
                        .cloned()
                };
                if field(b"Subtype", budget).as_ref().and_then(Value::as_name) != Some(b"Image") {
                    return Ok(());
                }
                if field(b"ImageMask", budget)
                    .is_some_and(|v| v.kind == strictpdf_parser::ValueKind::Boolean(true))
                {
                    return Ok(());
                }
                if let Some(space) = field(b"ColorSpace", budget) {
                    self.space(&space, false, false, 0, profiles, &mut uses, budget)?;
                } else if let Some(object) = &image.object
                    && let Some(JpxData::Read(header)) =
                        super::graphics::jpx(self.document, object, budget)
                    && header.colr_method == 1
                    && header.colr_enum_cs == Some(JPX_CMYK)
                {
                    // ISO 19005-3 §6.2.8.3: JPEG 2000 data in the
                    // enumerated CMYK space, with no /ColorSpace to
                    // override it, effectively uses DeviceCMYK, so
                    // §6.2.4.3 applies (veraPDF does not check this).
                    self.device(DeviceFamily::Cmyk, false, profiles, &mut uses, budget)?;
                }
                ColourSource::Image
            }
            b"sh" => {
                let Some(name) = operands.last().and_then(Value::as_name) else {
                    return Ok(());
                };
                let Some(shading) = self.lookup(ResourceCategory::Shading, name, budget)? else {
                    return Ok(());
                };
                let Some(dictionary) = shading.value.as_dictionary() else {
                    return Ok(());
                };
                if let Some(space) = self
                    .document
                    .field(dictionary, b"ColorSpace", budget)
                    .value()
                    .cloned()
                {
                    self.space(&space, false, false, 0, profiles, &mut uses, budget)?;
                }
                ColourSource::Shading
            }
            _ => return Ok(()),
        };
        self.record(uses, source, at, out);
        Ok(())
    }

    /// Records the space of an inline image (`/CS` or `/ColorSpace`, with
    /// the abbreviations of Table 94).
    pub fn inline_image(
        &mut self,
        entries: &strictpdf_parser::Dictionary,
        at: Provenance,
        profiles: &mut Profiles,
        out: &mut ColourOut,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        self.spots.pending.clear();
        let mask = entries.iter().any(|e| {
            (e.key == b"IM" || e.key == b"ImageMask")
                && e.value.kind == strictpdf_parser::ValueKind::Boolean(true)
        });
        if mask {
            return Ok(());
        }
        let Some(space) = entries
            .iter()
            .find(|e| e.key == b"CS" || e.key == b"ColorSpace")
            .map(|e| e.value.clone())
        else {
            return Ok(());
        };
        let mut uses = Vec::new();
        self.space(&space, true, false, 0, profiles, &mut uses, budget)?;
        self.record(uses, ColourSource::InlineImage, at, out);
        Ok(())
    }

    /// Records the `/CS` of `owner`'s `/Group` dictionary, if any.
    pub fn group(
        &mut self,
        owner: &strictpdf_parser::Dictionary,
        at: Provenance,
        profiles: &mut Profiles,
        out: &mut ColourOut,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        self.spots.pending.clear();
        let Some(group) = value_of(self.document, owner, b"Group", budget)? else {
            return Ok(());
        };
        let Some(group) = group.value().as_dictionary() else {
            return Ok(());
        };
        let Some(space) = value_of(self.document, group, b"CS", budget)? else {
            return Ok(());
        };
        let space = space.value().clone();
        let mut uses = Vec::new();
        self.space(&space, false, true, 0, profiles, &mut uses, budget)?;
        self.record(uses, ColourSource::Group, at, out);
        Ok(())
    }

    fn record(
        &mut self,
        uses: Vec<ColourSpaceUse>,
        source: ColourSource,
        at: Provenance,
        out: &mut ColourOut,
    ) {
        for space in self.spots.pending.drain(..) {
            if self.spots.seen.insert(space.clone()) {
                out.spots.push(Observation {
                    fact: SpotColourFact {
                        space,
                        context: self.context.clone(),
                    },
                    provenance: at,
                });
            }
        }
        for space in uses {
            if self.seen.insert((space.clone(), source)) {
                out.uses.push(Observation {
                    fact: ColourUseFact {
                        space,
                        source,
                        context: self.context.clone(),
                    },
                    provenance: at,
                });
            }
        }
    }

    /// A device family, or the default colour space that replaces it in
    /// the stream's resources.
    #[allow(clippy::too_many_arguments)]
    fn device(
        &mut self,
        family: DeviceFamily,
        in_default: bool,
        profiles: &mut Profiles,
        uses: &mut Vec<ColourSpaceUse>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        if !in_default {
            let key: &[u8] = match family {
                DeviceFamily::Gray => b"DefaultGray",
                DeviceFamily::Rgb => b"DefaultRGB",
                DeviceFamily::Cmyk => b"DefaultCMYK",
            };
            if let Some(default) = self.lookup(ResourceCategory::ColorSpace, key, budget)? {
                // A device space inside the default is taken as written.
                return self.space(&default.value, false, true, 1, profiles, uses, budget);
            }
        }
        uses.push(ColourSpaceUse::Device(family));
        Ok(())
    }

    /// A colour space given by name: a family name, or a resource.
    #[allow(clippy::too_many_arguments)]
    fn name(
        &mut self,
        name: &[u8],
        inline: bool,
        in_default: bool,
        depth: usize,
        profiles: &mut Profiles,
        uses: &mut Vec<ColourSpaceUse>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        match (name, inline) {
            (b"DeviceGray", _) | (b"G", true) => {
                self.device(DeviceFamily::Gray, in_default, profiles, uses, budget)
            }
            (b"DeviceRGB", _) | (b"RGB", true) => {
                self.device(DeviceFamily::Rgb, in_default, profiles, uses, budget)
            }
            (b"DeviceCMYK", _) | (b"CMYK", true) => {
                self.device(DeviceFamily::Cmyk, in_default, profiles, uses, budget)
            }
            (b"Pattern" | b"CalGray" | b"CalRGB" | b"Lab", _) => Ok(()),
            _ => match self.lookup(ResourceCategory::ColorSpace, name, budget)? {
                Some(named) => self.space(
                    &named.value,
                    inline,
                    in_default,
                    depth + 1,
                    profiles,
                    uses,
                    budget,
                ),
                None => Ok(()),
            },
        }
    }

    /// A colour space value: a name or an array, possibly through a
    /// reference.
    #[allow(clippy::too_many_arguments)]
    fn space(
        &mut self,
        value: &Value,
        inline: bool,
        in_default: bool,
        depth: usize,
        profiles: &mut Profiles,
        uses: &mut Vec<ColourSpaceUse>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        if depth > DEPTH {
            return Err(IncompleteReason::Unsupported {
                feature: "colour spaces nested deeper than StrictPDF follows",
            });
        }
        let resolved = match self.document.deref(value, budget) {
            Deref::Value(v) => v,
            Deref::Incomplete(reason) => return Err(reason),
            _ => return Ok(()),
        };
        let space = resolved.value().clone();
        if let Some(name) = space.as_name() {
            return self.name(name, inline, in_default, depth, profiles, uses, budget);
        }
        let Some(items) = space.as_array() else {
            return Ok(());
        };
        let Some(family) = items.first().and_then(Value::as_name) else {
            return Ok(());
        };
        match family {
            b"ICCBased" => {
                let Some(stream) = items.get(1) else {
                    return Ok(());
                };
                let object = match self.document.deref(stream, budget) {
                    Deref::Value(v) => v.object().cloned(),
                    Deref::Incomplete(reason) => return Err(reason),
                    _ => None,
                };
                let Some(object) = object.filter(|o| o.stream.is_some()) else {
                    return Ok(());
                };
                let header = match profiles.headers.get(&object.origin.id) {
                    Some(known) => known.clone(),
                    None => {
                        let header = profile_header(self.document, &object, budget);
                        profiles.headers.insert(object.origin.id, header.clone());
                        header
                    }
                }?;
                let components = object.body.as_dictionary().and_then(|d| {
                    self.document
                        .field(d, b"N", budget)
                        .value()
                        .and_then(Value::as_integer)
                });
                uses.push(ColourSpaceUse::IccBased {
                    profile: object.origin.id,
                    header,
                    components,
                });
                Ok(())
            }
            b"Indexed" | b"I" | b"Pattern" => match items.get(1) {
                Some(base) => {
                    self.space(base, inline, in_default, depth + 1, profiles, uses, budget)
                }
                None => Ok(()),
            },
            b"Separation" | b"DeviceN" => {
                if family == b"Separation" {
                    self.separation(items, budget)?;
                } else {
                    self.device_n(items, inline, depth, profiles, budget)?;
                }
                match items.get(2) {
                    Some(alternate) => self.space(
                        alternate,
                        inline,
                        in_default,
                        depth + 1,
                        profiles,
                        uses,
                        budget,
                    ),
                    None => Ok(()),
                }
            }
            other if items.len() == 1 => {
                let name = other.to_vec();
                self.name(&name, inline, in_default, depth, profiles, uses, budget)
            }
            _ => Ok(()),
        }
    }

    /// Records a Separation space with its definition.
    fn separation(&mut self, items: &[Value], budget: &mut WorkBudget) -> Result_<()> {
        let name = match items.get(1).map(|v| self.document.deref(v, budget)) {
            Some(Deref::Value(v)) => v.value().as_name().map(<[u8]>::to_vec),
            Some(Deref::Incomplete(reason)) => return Err(reason),
            _ => None,
        };
        let Some(name) = name else {
            return Ok(());
        };
        let alternate = spot::shape(self.document, items.get(2), budget)?;
        let tint_transform = spot::shape(self.document, items.get(3), budget)?;
        self.spots.pending.push(SpotSpace::Separation {
            name,
            alternate,
            tint_transform,
        });
        Ok(())
    }

    /// Records a DeviceN space with the colorants its attributes describe,
    /// and follows the Separation spaces of `/Colorants`. Spaces inside
    /// `/Colorants` are not uses of device or ICC-based spaces.
    fn device_n(
        &mut self,
        items: &[Value],
        inline: bool,
        depth: usize,
        profiles: &mut Profiles,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        let colorants = match items.get(1).map(|v| self.document.deref(v, budget)) {
            Some(Deref::Value(v)) => v.value().as_array().map(<[Value]>::to_vec),
            Some(Deref::Incomplete(reason)) => return Err(reason),
            _ => None,
        };
        let colorants = colorants.unwrap_or_default();
        let components = colorants.len();
        let colorants = colorants
            .iter()
            .filter_map(|v| self.document.deref(v, budget).value().cloned())
            .filter_map(|v| v.as_name().map(<[u8]>::to_vec))
            .collect();
        let mut described = Vec::new();
        let mut spaces = Vec::new();
        let attributes = match items.get(4).map(|v| self.document.deref(v, budget)) {
            Some(Deref::Value(v)) => v.value().as_dictionary().cloned(),
            Some(Deref::Incomplete(reason)) => return Err(reason),
            _ => None,
        };
        if let Some(attributes) = attributes {
            let colorant_spaces = self.document.field(&attributes, b"Colorants", budget);
            if let Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) =
                &colorant_spaces
            {
                return Err(reason.clone());
            }
            if let Some(dictionary) = colorant_spaces.value().and_then(Value::as_dictionary) {
                for entry in dictionary.iter() {
                    described.push(entry.key.clone());
                    spaces.push(entry.value.clone());
                }
            }
            let process = self.document.field(&attributes, b"Process", budget);
            if let Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) =
                &process
            {
                return Err(reason.clone());
            }
            if let Some(process) = process.value().and_then(Value::as_dictionary).cloned() {
                let components = self.document.field(&process, b"Components", budget);
                if let Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) =
                    &components
                {
                    return Err(reason.clone());
                }
                if let Some(components) = components.value().and_then(Value::as_array) {
                    described.extend(
                        components
                            .iter()
                            .filter_map(|v| v.as_name().map(<[u8]>::to_vec)),
                    );
                }
            }
        }
        self.spots.pending.push(SpotSpace::DeviceN {
            components,
            colorants,
            described,
        });
        let mut ignored = Vec::new();
        for space in spaces {
            self.space(
                &space,
                inline,
                true,
                depth + 1,
                profiles,
                &mut ignored,
                budget,
            )?;
        }
        Ok(())
    }

    /// A named resource of the stream's resources, cached per stream.
    fn lookup(
        &mut self,
        category: ResourceCategory,
        name: &[u8],
        budget: &mut WorkBudget,
    ) -> Result_<Option<Named>> {
        let key = (category, name.to_vec());
        if let Some(known) = self.named.get(&key) {
            return Ok(known.clone());
        }
        let found = self.read(category, name, budget)?;
        self.named.insert(key, found.clone());
        Ok(found)
    }

    fn read(
        &self,
        category: ResourceCategory,
        name: &[u8],
        budget: &mut WorkBudget,
    ) -> Result_<Option<Named>> {
        let Some(scope) = self.scope else {
            return Ok(None);
        };
        let resources = scope.resources();
        let value = match self
            .document
            .resource_category(&resources, category, budget)
        {
            CategoryLookup::Present(value) => value,
            CategoryLookup::Incomplete(reason) => return Err(reason),
            _ => return Ok(None),
        };
        let Some(dictionary) = value.value.value().as_dictionary() else {
            return Ok(None);
        };
        match self.document.field(dictionary, name, budget) {
            Field::Present(_, Deref::Value(v)) => Ok(Some(Named {
                value: v.value().clone(),
                object: v.object().cloned(),
            })),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => Err(reason),
            _ => Ok(None),
        }
    }
}
