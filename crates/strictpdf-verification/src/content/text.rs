//! Text showing (ISO 32000-1 §9.4.3): which font each text-showing
//! operator (`Tj`, `TJ`, `'`, `"`) uses, and with which rendering mode
//! (§9.3.6).
//!
//! The text state follows `Tf`, `Tr`, a `gs` whose ExtGState sets `/Font`,
//! and `q`/`Q`. Each content stream starts from the initial state (no
//! font, mode 0): a form XObject, appearance stream or Type 3 glyph does
//! not inherit the state of the content that paints it, as it would when
//! rendered.

use std::collections::{BTreeSet, HashMap};

use strictpdf_core::{IncompleteReason, Provenance, WorkBudget};
use strictpdf_document::{CategoryLookup, Deref, Document, Field, ResourceCategory};
use strictpdf_parser::{Value, ValueKind};

use super::ContentContext;
use super::discovery::Scope;
use super::fonts::FontKey;
use crate::Observation;

/// A font that text-showing operators of one content stream use with one
/// rendering mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextShowFact {
    pub context: ContentContext,
    /// The font dictionary, as [`crate::FontFact::key`] names it.
    pub font: FontKey,
    /// The text rendering mode (`Tr`), 0 unless set.
    pub rendering_mode: i64,
    /// The distinct strings shown, as bytes (the font's encoding splits
    /// them into character codes).
    pub strings: BTreeSet<Vec<u8>>,
}

#[derive(Debug, Clone, Default)]
struct State {
    font: Option<FontKey>,
    mode: i64,
}

type Result_<T> = Result<T, IncompleteReason>;

pub(super) struct TextTracker<'u, 'd, 'a> {
    document: &'d Document<'a>,
    scope: Option<&'u Scope>,
    context: ContentContext,
    state: State,
    saved: Vec<State>,
    /// Fonts by resource name, as read.
    fonts: HashMap<Vec<u8>, Option<FontKey>>,
    /// The index in the output of each (font, mode) fact.
    seen: HashMap<(FontKey, i64), usize>,
}

impl<'u, 'd, 'a> TextTracker<'u, 'd, 'a> {
    pub fn new(
        document: &'d Document<'a>,
        scope: Option<&'u Scope>,
        context: ContentContext,
    ) -> Self {
        Self {
            document,
            scope,
            context,
            state: State::default(),
            saved: Vec::new(),
            fonts: HashMap::new(),
            seen: HashMap::new(),
        }
    }

    /// Follows the text state through one operation. Errors are gaps in
    /// text evidence only.
    pub fn operation(
        &mut self,
        operator: &[u8],
        operands: &[Value],
        at: Provenance,
        out: &mut Vec<Observation<TextShowFact>>,
        budget: &mut WorkBudget,
    ) -> Result_<()> {
        match operator {
            b"q" => self.saved.push(self.state.clone()),
            b"Q" => {
                if let Some(state) = self.saved.pop() {
                    self.state = state;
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
            b"gs" => {
                if let [name] = operands
                    && let Some(name) = name.as_name()
                    && let Some(font) = self.ext_gstate_font(name, budget)?
                {
                    self.state.font = Some(font);
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if let Some(font) = &self.state.font {
                    let index = *self
                        .seen
                        .entry((font.clone(), self.state.mode))
                        .or_insert_with(|| {
                            out.push(Observation {
                                fact: TextShowFact {
                                    context: self.context.clone(),
                                    font: font.clone(),
                                    rendering_mode: self.state.mode,
                                    strings: BTreeSet::new(),
                                },
                                provenance: at,
                            });
                            out.len() - 1
                        });
                    let strings = &mut out[index].fact.strings;
                    match operands.last().map(|v| &v.kind) {
                        Some(ValueKind::String(s)) => {
                            strings.insert(s.bytes.clone());
                        }
                        Some(ValueKind::Array(items)) if operator == b"TJ" => {
                            for item in items {
                                if let ValueKind::String(s) = &item.kind {
                                    strings.insert(s.bytes.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The font a `/Font` resource name selects.
    fn font(&mut self, name: &[u8], budget: &mut WorkBudget) -> Result_<Option<FontKey>> {
        if let Some(known) = self.fonts.get(name) {
            return Ok(known.clone());
        }
        let found = self.read_font(name, budget)?;
        self.fonts.insert(name.to_vec(), found.clone());
        Ok(found)
    }

    fn read_font(&self, name: &[u8], budget: &mut WorkBudget) -> Result_<Option<FontKey>> {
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
        let Some(dictionary) = category.value.value().as_dictionary() else {
            return Ok(None);
        };
        match self.document.field(dictionary, name, budget) {
            Field::Present(_, Deref::Value(v)) => {
                if v.value().as_dictionary().is_none()
                    || v.object().is_some_and(|o| o.stream.is_some())
                {
                    return Ok(None);
                }
                Ok(Some(match v.object() {
                    Some(object) => FontKey::Object(object.origin.id),
                    None => FontKey::Direct {
                        container: category.origin.id,
                        span: v.value().span,
                    },
                }))
            }
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => Err(reason),
            _ => Ok(None),
        }
    }

    /// The font an ExtGState's `/Font` entry sets (an indirect font
    /// dictionary and a size).
    fn ext_gstate_font(&self, name: &[u8], budget: &mut WorkBudget) -> Result_<Option<FontKey>> {
        let Some(scope) = self.scope else {
            return Ok(None);
        };
        let resources = scope.resources();
        let category =
            match self
                .document
                .resource_category(&resources, ResourceCategory::ExtGState, budget)
            {
                CategoryLookup::Present(value) => value,
                CategoryLookup::Incomplete(reason) => return Err(reason),
                _ => return Ok(None),
            };
        let Some(states) = category.value.value().as_dictionary() else {
            return Ok(None);
        };
        let state = match self.document.field(states, name, budget) {
            Field::Present(_, Deref::Value(v)) => v.value().clone(),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return Err(reason);
            }
            _ => return Ok(None),
        };
        let Some(state) = state.as_dictionary() else {
            return Ok(None);
        };
        let font = match self.document.field(state, b"Font", budget) {
            Field::Present(_, Deref::Value(v)) => v.value().clone(),
            Field::Incomplete(reason) | Field::Present(_, Deref::Incomplete(reason)) => {
                return Err(reason);
            }
            _ => return Ok(None),
        };
        Ok(font
            .as_array()
            .and_then(|items| items.first())
            .and_then(Value::as_reference)
            .map(FontKey::Object))
    }
}
