//! Graphics resources (ISO 32000-1 §8.4.5, §8.8, §8.9, §8.10): the
//! XObjects and ExtGState dictionaries of every reachable resource
//! dictionary, and the rendering intents content and resources name.
//!
//! veraPDF reaches XObjects and graphics states through the content that
//! uses them; here every one in a reachable resource dictionary counts,
//! used or not (TN0010 A011 treats resources as in use).

use std::collections::HashSet;
use std::sync::Arc;

use strictpdf_core::{IncompleteReason, ObjRef, Provenance, WorkBudget};
use strictpdf_document::{Deref, Document, Field, ResolvedObject};
use strictpdf_parser::{Dictionary, Lookup, ValueKind};

use super::discovery::FoundResource;
use crate::{NameEntry, Observation};

/// How an image XObject was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageRole {
    /// An entry of an `/XObject` resource dictionary.
    XObject,
    /// The `/Mask` stream of an image (a stencil mask, §8.9.6.3).
    Mask,
    /// The `/SMask` stream of an image (§11.6.5.3).
    SoftMask,
}

/// Image XObject entries (§8.9.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageEntries {
    pub role: ImageRole,
    /// `/Interpolate` is `true`.
    pub interpolate: bool,
    /// `/BitsPerComponent`, when an integer.
    pub bits_per_component: Option<i64>,
    /// `/ColorSpace` is present and not null.
    pub has_colour_space: bool,
    /// The JPEG 2000 header, when a filter is `/JPXDecode`.
    pub jpx: Option<JpxData>,
}

/// The JPEG 2000 data of an image.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum JpxData {
    Read(super::jpx::JpxHeader),
    /// The data was not read: other filters before `/JPXDecode`, an
    /// encrypted document, or data in an external file.
    Unread,
}

/// Form XObject entries (§8.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormEntries {
    /// `/Subtype2`.
    pub subtype2: NameEntry,
    /// The dictionary has a `/PS` key.
    pub postscript: bool,
    /// The dictionary has a `/Ref` key (a reference XObject).
    pub reference: bool,
}

/// One XObject stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XObjectFact {
    pub object: ObjRef,
    pub subtype: NameEntry,
    /// The dictionary has an `/OPI` key.
    pub opi: bool,
    /// The dictionary has an `/Alternates` key.
    pub alternates: bool,
    /// For `/Subtype /Image` (and masks): its entries.
    pub image: Option<ImageEntries>,
    /// For `/Subtype /Form`: its entries.
    pub form: Option<FormEntries>,
}

/// One graphics state parameter dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtGStateFact {
    /// The dictionary object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    /// The dictionary has a `/TR` key.
    pub transfer: bool,
    /// `/TR2`, when the key is present.
    pub transfer2: Option<NameEntry>,
    /// The dictionary has an `/HTP` key.
    pub halftone_phase: bool,
    /// The blend mode: `/BM` as a name, or the first name of a `/BM`
    /// array (as veraPDF reads it for PDF/A-3).
    pub blend_mode: Option<Vec<u8>>,
    /// `/HT` when a name, dictionary or stream, and for a type 5 halftone
    /// each component halftone after it, recursively, as veraPDF reads
    /// them.
    pub halftones: Vec<HalftoneFact>,
}

/// A halftone (§10.6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HalftoneFact {
    /// The key a type 5 halftone gives this component under; `None` for
    /// the `/HT` value itself.
    pub colorant: Option<Vec<u8>>,
    /// `/HalftoneType`, when a number; 1 for the name `/Default`, `None`
    /// for another name.
    pub halftone_type: Option<i64>,
    /// `/HalftoneName` (a string or name), or the name `/HT` gives other
    /// than `/Default`.
    pub name: Option<Vec<u8>>,
    /// The halftone has a non-null `/TransferFunction`.
    pub transfer_function: bool,
}

/// Type 5 halftones nested deeper than this are not followed.
const MAX_HALFTONE_DEPTH: usize = 8;

/// Where a rendering intent name is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IntentSource {
    /// `/RI` of an ExtGState.
    ExtGState,
    /// The operand of `ri`.
    Operator,
    /// `/Intent` of an image XObject.
    Image,
    /// `/Intent` of an inline image.
    InlineImage,
}

/// A rendering intent name (§8.6.5.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderingIntentFact {
    pub intent: Vec<u8>,
    pub source: IntentSource,
}

#[derive(Debug, Default)]
pub(super) struct GraphicsOutput {
    pub xobjects: Vec<Observation<XObjectFact>>,
    pub ext_gstates: Vec<Observation<ExtGStateFact>>,
    pub intents: Vec<Observation<RenderingIntentFact>>,
    pub gap: Option<IncompleteReason>,
}

fn has_key(dictionary: &Dictionary, key: &[u8]) -> bool {
    !matches!(dictionary.get(key), Lookup::Missing)
}

impl GraphicsOutput {
    fn note(&mut self, reason: IncompleteReason) -> Result<(), IncompleteReason> {
        if matches!(reason, IncompleteReason::BudgetExhausted { .. }) {
            return Err(reason);
        }
        self.gap.get_or_insert(reason);
        Ok(())
    }

    /// A key's value through references; `None` absent, null or a gap.
    fn read(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<Option<ValueKind>, IncompleteReason> {
        match document.field(dictionary, key, budget) {
            Field::Present(_, Deref::Value(value)) => Ok(Some(value.value().kind.clone())),
            Field::Absent | Field::Present(_, Deref::Null(_)) => Ok(None),
            Field::Duplicate(..) => {
                self.note(IncompleteReason::Malformed {
                    at,
                    detail: "dictionary key given twice",
                })?;
                Ok(None)
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                self.note(reason)?;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn name(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        key: &[u8],
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<NameEntry, IncompleteReason> {
        Ok(match self.read(document, dictionary, key, at, budget)? {
            None => NameEntry::Absent,
            Some(ValueKind::Name(name)) => NameEntry::Name(name),
            Some(_) => NameEntry::Malformed,
        })
    }

    /// Facts of every found resource, and of the masks of images.
    pub fn collect(
        &mut self,
        document: &Document<'_>,
        found: &[FoundResource],
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let mut seen = HashSet::new();
        for resource in found {
            match resource {
                FoundResource::XObject(object) => {
                    self.xobject(document, object, ImageRole::XObject, &mut seen, budget)?;
                }
                FoundResource::ExtGState {
                    dictionary,
                    object,
                    origin,
                    span,
                } => {
                    let at = match object {
                        Some(_) => origin.provenance(),
                        None => origin.provenance_of(*span),
                    };
                    self.ext_gstate(document, dictionary, *object, at, budget)?;
                }
                FoundResource::Font { .. } => {}
            }
        }
        Ok(())
    }

    fn xobject(
        &mut self,
        document: &Document<'_>,
        object: &Arc<ResolvedObject>,
        role: ImageRole,
        seen: &mut HashSet<(ObjRef, bool)>,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let id = object.origin.id;
        if !seen.insert((id, role == ImageRole::XObject)) {
            return Ok(());
        }
        let Some(dictionary) = object.body.as_dictionary() else {
            return Ok(());
        };
        let at = object.origin.provenance();
        let subtype = self.name(document, dictionary, b"Subtype", at, budget)?;
        let image = subtype.is(b"Image") || role != ImageRole::XObject;
        let mut fact = XObjectFact {
            object: id,
            subtype: subtype.clone(),
            opi: has_key(dictionary, b"OPI"),
            alternates: has_key(dictionary, b"Alternates"),
            image: None,
            form: None,
        };
        if image {
            let interpolate = matches!(
                self.read(document, dictionary, b"Interpolate", at, budget)?,
                Some(ValueKind::Boolean(true))
            );
            let bits_per_component =
                match self.read(document, dictionary, b"BitsPerComponent", at, budget)? {
                    Some(ValueKind::Integer(n)) => n.as_i64(),
                    _ => None,
                };
            let has_colour_space = matches!(
                document.field(dictionary, b"ColorSpace", budget),
                Field::Present(_, Deref::Value(_))
            );
            let jpx = jpx(document, object, budget);
            fact.image = Some(ImageEntries {
                role,
                interpolate,
                bits_per_component,
                has_colour_space,
                jpx,
            });
            if let NameEntry::Name(intent) =
                self.name(document, dictionary, b"Intent", at, budget)?
            {
                self.intents.push(Observation {
                    fact: RenderingIntentFact {
                        intent,
                        source: IntentSource::Image,
                    },
                    provenance: at,
                });
            }
        } else if subtype.is(b"Form") {
            fact.form = Some(FormEntries {
                subtype2: self.name(document, dictionary, b"Subtype2", at, budget)?,
                postscript: has_key(dictionary, b"PS"),
                reference: has_key(dictionary, b"Ref"),
            });
        }
        self.xobjects.push(Observation {
            fact,
            provenance: at,
        });
        if image {
            for (key, role) in [
                (b"Mask".as_slice(), ImageRole::Mask),
                (b"SMask", ImageRole::SoftMask),
            ] {
                match document.field(dictionary, key, budget) {
                    Field::Present(_, Deref::Value(value)) => {
                        if let Some(mask) = value.object().filter(|o| o.stream.is_some()) {
                            let mask = Arc::clone(mask);
                            self.xobject(document, &mask, role, seen, budget)?;
                        }
                    }
                    Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                        self.note(reason)?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn ext_gstate(
        &mut self,
        document: &Document<'_>,
        dictionary: &Dictionary,
        object: Option<ObjRef>,
        at: Provenance,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let transfer2 = if has_key(dictionary, b"TR2") {
            Some(self.name(document, dictionary, b"TR2", at, budget)?)
        } else {
            None
        };
        let blend_mode = match self.read(document, dictionary, b"BM", at, budget)? {
            Some(ValueKind::Name(name)) => Some(name),
            Some(ValueKind::Array(items)) => {
                let mut first = None;
                for item in &items {
                    if let Deref::Value(v) = document.deref(item, budget)
                        && let Some(name) = v.value().as_name()
                    {
                        first = Some(name.to_vec());
                        break;
                    }
                }
                first
            }
            _ => None,
        };
        if let NameEntry::Name(intent) = self.name(document, dictionary, b"RI", at, budget)? {
            self.intents.push(Observation {
                fact: RenderingIntentFact {
                    intent,
                    source: IntentSource::ExtGState,
                },
                provenance: at,
            });
        }
        let mut halftones = Vec::new();
        if let Some(value) = self.read(document, dictionary, b"HT", at, budget)? {
            self.halftone(document, value, None, 0, at, &mut halftones, budget)?;
        }
        self.ext_gstates.push(Observation {
            fact: ExtGStateFact {
                object,
                transfer: has_key(dictionary, b"TR"),
                transfer2,
                halftone_phase: has_key(dictionary, b"HTP"),
                blend_mode,
                halftones,
            },
            provenance: at,
        });
        Ok(())
    }

    /// A halftone, and the components of a type 5 halftone.
    #[allow(clippy::too_many_arguments)]
    fn halftone(
        &mut self,
        document: &Document<'_>,
        value: ValueKind,
        colorant: Option<Vec<u8>>,
        depth: usize,
        at: Provenance,
        out: &mut Vec<HalftoneFact>,
        budget: &mut WorkBudget,
    ) -> Result<(), IncompleteReason> {
        let dictionary = match value {
            ValueKind::Name(name) => {
                let default = name == b"Default";
                out.push(HalftoneFact {
                    colorant,
                    halftone_type: default.then_some(1),
                    name: (!default).then_some(name),
                    transfer_function: false,
                });
                return Ok(());
            }
            ValueKind::Dictionary(dictionary) => dictionary,
            _ => return Ok(()),
        };
        let halftone_type = match self.read(document, &dictionary, b"HalftoneType", at, budget)? {
            Some(ValueKind::Integer(n)) => n.as_i64(),
            #[allow(clippy::cast_possible_truncation)]
            Some(ValueKind::Real(n)) => n.as_f64().map(|r| r as i64),
            _ => None,
        };
        let name = match self.read(document, &dictionary, b"HalftoneName", at, budget)? {
            Some(ValueKind::String(s)) => Some(s.bytes),
            Some(ValueKind::Name(n)) => Some(n),
            _ => None,
        };
        let transfer_function = self
            .read(document, &dictionary, b"TransferFunction", at, budget)?
            .is_some();
        out.push(HalftoneFact {
            colorant,
            halftone_type,
            name,
            transfer_function,
        });
        if halftone_type != Some(5) || depth >= MAX_HALFTONE_DEPTH {
            return Ok(());
        }
        for entry in dictionary.iter() {
            let value = self.read(document, &dictionary, &entry.key, at, budget)?;
            if let Some(value @ ValueKind::Dictionary(_)) = value {
                let colorant = Some(entry.key.clone());
                self.halftone(document, value, colorant, depth + 1, at, out, budget)?;
            }
        }
        Ok(())
    }
}

/// The JPEG 2000 header of an image whose filters include `/JPXDecode`.
/// Only data with `/JPXDecode` as its single filter is read.
pub(super) fn jpx(
    document: &Document<'_>,
    object: &Arc<ResolvedObject>,
    budget: &mut WorkBudget,
) -> Option<JpxData> {
    let access = document.stream(object, budget)?;
    let strictpdf_document::FilterChain::Declared(stages) = &access.filters else {
        return None;
    };
    if !stages.iter().any(|stage| stage.name == b"JPXDecode") {
        return None;
    }
    let external = object.stream.as_ref().is_some_and(|s| s.external.is_some());
    if stages.len() != 1 || document.is_encrypted() || external {
        return Some(JpxData::Unread);
    }
    Some(JpxData::Read(super::jpx::read(document.raw(&access))))
}
