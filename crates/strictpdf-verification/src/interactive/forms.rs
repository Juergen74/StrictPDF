//! The interactive form (ISO 32000-1 §12.7): the Catalog's `/AcroForm`
//! and the fields of its tree.

use strictpdf_core::{ObjRef, WorkBudget};
use strictpdf_document::{Deref, ObjectOrigin};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use super::actions::FIELD_EVENTS;
use super::{
    ActionSource, Collector, Family, Read, Stop, dictionary_of, has_key, origin_of, provenance,
};
use crate::Observation;

/// Deepest field nesting followed.
const FIELD_DEPTH: usize = 64;

/// Entries of the `/AcroForm` dictionary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcroFormEntries {
    /// `/NeedAppearances` is the boolean `true`.
    pub need_appearances: bool,
    /// The dictionary has an `/XFA` key.
    pub xfa: bool,
}

/// The document's interactive form, from the Catalog. Always one
/// observation when the Catalog can be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractiveFormFact {
    /// `None` when the Catalog has no `/AcroForm` dictionary.
    pub acro_form: Option<AcroFormEntries>,
    /// The Catalog has a `/NeedsRendering` entry (any value but `null`;
    /// ISO 19005-3 §6.4.2 forbids the key, not only the value `true`).
    pub needs_rendering: bool,
}

/// One field of the form's field tree: an entry of `/Fields`, or a
/// `/Kids` entry with a `/T` (a kid without one is a widget annotation
/// only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormFieldFact {
    /// The field object; `None` for a direct dictionary.
    pub object: Option<ObjRef>,
    /// The dictionary has an `/A` key.
    pub has_action: bool,
    /// The dictionary has an `/AA` key.
    pub has_additional_actions: bool,
}

impl Collector<'_, '_> {
    /// `key` holds the boolean `true` (read through references). Any
    /// other value, or none, is `false`; an unreadable one is a gap.
    fn is_true(
        &mut self,
        dictionary: &Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<bool, Stop> {
        Ok(
            match self.read(Family::Form, dictionary, key, origin, budget)? {
                Read::Value(value) => matches!(value.value().kind, ValueKind::Boolean(true)),
                Read::None | Read::Unknown => false,
            },
        )
    }

    /// `key` is present with a value other than `null` (ISO 32000-1
    /// §7.3.9: a `null` entry is the same as an absent one). An
    /// unreadable value is a gap, recorded by `read`.
    fn is_present(
        &mut self,
        dictionary: &Dictionary,
        key: &[u8],
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<bool, Stop> {
        Ok(
            match self.read(Family::Form, dictionary, key, origin, budget)? {
                Read::Value(value) => !matches!(value.value().kind, ValueKind::Null),
                Read::None | Read::Unknown => false,
            },
        )
    }

    pub(super) fn form(
        &mut self,
        catalog: &Dictionary,
        origin: ObjectOrigin,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        let needs_rendering = self.is_present(catalog, b"NeedsRendering", origin, budget)?;
        let form = match self.read(Family::Form, catalog, b"AcroForm", origin, budget)? {
            Read::Value(value) => value,
            Read::None => {
                self.form.push(Observation {
                    fact: InteractiveFormFact {
                        acro_form: None,
                        needs_rendering,
                    },
                    provenance: origin.provenance(),
                });
                return Ok(());
            }
            Read::Unknown => {
                return self.malformed(
                    &[Family::FormFields, Family::Actions],
                    origin.provenance(),
                    "Catalog AcroForm could not be read",
                );
            }
        };
        let Some(dictionary) = dictionary_of(&form) else {
            self.form.push(Observation {
                fact: InteractiveFormFact {
                    acro_form: None,
                    needs_rendering,
                },
                provenance: origin.provenance(),
            });
            return Ok(());
        };
        let form_origin = origin_of(&form, origin);
        let need_appearances = self.is_true(dictionary, b"NeedAppearances", form_origin, budget)?;
        self.form.push(Observation {
            fact: InteractiveFormFact {
                acro_form: Some(AcroFormEntries {
                    need_appearances,
                    xfa: has_key(dictionary, b"XFA"),
                }),
                needs_rendering,
            },
            provenance: provenance(&form, origin),
        });
        let fields = match self.read(
            Family::FormFields,
            dictionary,
            b"Fields",
            form_origin,
            budget,
        )? {
            Read::Value(value) => value,
            Read::None => return Ok(()),
            Read::Unknown => {
                return self.malformed(
                    &[Family::Actions],
                    form_origin.provenance(),
                    "AcroForm Fields could not be read",
                );
            }
        };
        let Some(items) = fields.value().as_array() else {
            return Ok(());
        };
        let fields_origin = origin_of(&fields, form_origin);
        for item in items {
            self.field(item, fields_origin, 0, true, budget)?;
        }
        Ok(())
    }

    /// Records the field `value` and its descendant fields. `top` fields
    /// need no `/T`.
    fn field(
        &mut self,
        value: &Value,
        container: ObjectOrigin,
        depth: usize,
        top: bool,
        budget: &mut WorkBudget,
    ) -> Result<(), Stop> {
        const FAMILIES: [Family; 2] = [Family::FormFields, Family::Actions];
        self.charge(1, budget)?;
        let field = match self.document.deref(value, budget) {
            Deref::Value(field) => field,
            Deref::Incomplete(reason) => return self.gap(&FAMILIES, reason),
            _ => return Ok(()),
        };
        let Some(dictionary) = dictionary_of(&field) else {
            return Ok(());
        };
        if !top && !has_key(dictionary, b"T") {
            return Ok(());
        }
        if let Some(object) = field.object()
            && !self.seen_fields.insert(object.origin.id)
        {
            return Ok(());
        }
        let origin = origin_of(&field, container);
        if depth >= FIELD_DEPTH {
            return self.malformed(&FAMILIES, origin.provenance(), "field tree too deep");
        }
        self.fields.push(Observation {
            fact: FormFieldFact {
                object: field.object().map(|o| o.origin.id),
                has_action: has_key(dictionary, b"A"),
                has_additional_actions: has_key(dictionary, b"AA"),
            },
            provenance: provenance(&field, container),
        });
        self.events(
            dictionary,
            origin,
            FIELD_EVENTS,
            ActionSource::FieldEvent,
            budget,
        )?;
        let kids = match self.read(Family::FormFields, dictionary, b"Kids", origin, budget)? {
            Read::Value(kids) => kids,
            Read::None => return Ok(()),
            Read::Unknown => {
                return self.malformed(
                    &[Family::Actions],
                    origin.provenance(),
                    "field Kids could not be read",
                );
            }
        };
        let Some(items) = kids.value().as_array() else {
            return Ok(());
        };
        let kids_origin = origin_of(&kids, origin);
        for item in items {
            self.field(item, kids_origin, depth + 1, false, budget)?;
        }
        Ok(())
    }
}
