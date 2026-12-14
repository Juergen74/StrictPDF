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
}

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
            fact.image = Some(ImageEntries {
                role,
                interpolate,
                bits_per_component,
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
        self.ext_gstates.push(Observation {
            fact: ExtGStateFact {
                object,
                transfer: has_key(dictionary, b"TR"),
                transfer2,
                halftone_phase: has_key(dictionary, b"HTP"),
                blend_mode,
            },
            provenance: at,
        });
        Ok(())
    }
}
