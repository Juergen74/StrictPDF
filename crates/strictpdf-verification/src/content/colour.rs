//! Colour spaces content puts to use (ISO 32000-1 §8.6): which device
//! and ICC-based spaces painting relies on, after default colour spaces
//! (§8.6.5.6) are applied.
//!
//! A use is a colour operator (`g`, `rg`, `k` and their stroking forms),
//! a colour space selected with `cs`/`CS`, a painted image (`Do`, inline),
//! or a shading (`sh`). Spaces are followed into Indexed bases, Separation
//! and DeviceN alternates and the underlying space of a Pattern space.

use std::collections::{HashMap, HashSet};

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{CategoryLookup, Deref, Document, Field, ResourceCategory};
use strictpdf_parser::Value;

use super::ContentContext;
use super::discovery::Scope;
use crate::Observation;
use crate::colour::icc::{IccHeader, profile_header};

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
}

/// A named resource, owned.
#[derive(Debug, Clone)]
struct Named {
    value: Value,
}

type Result_<T> = Result<T, IncompleteReason>;

impl<'u, 'd, 'a> Tracker<'u, 'd, 'a> {
    pub fn new(
        document: &'d Document<'a>,
        scope: Option<&'u Scope>,
        context: ContentContext,
    ) -> Self {
        Self {
            document,
            scope,
            context,
            seen: HashSet::new(),
            named: HashMap::new(),
        }
    }

    /// Records the spaces an operation uses. Errors are gaps in colour
    /// evidence only.
    pub fn operation(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        at: Provenance,
        profiles: &mut Profiles,
        out: &mut Vec<Observation<ColourUseFact>>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        let mut uses = Vec::new();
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
        out: &mut Vec<Observation<ColourUseFact>>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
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

    fn record(
        &mut self,
        uses: Vec<ColourSpaceUse>,
        source: ColourSource,
        at: Provenance,
        out: &mut Vec<Observation<ColourUseFact>>,
    ) {
        for space in uses {
            if self.seen.insert((space.clone(), source)) {
                out.push(Observation {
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
            b"Separation" | b"DeviceN" => match items.get(2) {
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
            },
            other if items.len() == 1 => {
                let name = other.to_vec();
                self.name(&name, inline, in_default, depth, profiles, uses, budget)
            }
            _ => Ok(()),
        }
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
            })),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => Err(reason),
            _ => Ok(None),
        }
    }
}
