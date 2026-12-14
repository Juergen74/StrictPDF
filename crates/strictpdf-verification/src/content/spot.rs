//! Spot colour spaces content puts to use (ISO 32000-1 §8.6.6.4 and
//! §8.6.6.5): Separation and DeviceN (including NChannel) arrays, with what
//! ISO 19005-3 §6.2.4.4 compares.
//!
//! The spaces are found where [`super::colour`] follows colour spaces, and
//! in the `/Colorants` dictionaries of DeviceN attributes.

use std::collections::HashSet;

use strictpdf_core::{IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{Decoded, Deref, Document};
use strictpdf_parser::{Dictionary, Value, ValueKind};

use super::ContentContext;

/// A PDF object as ISO 19005-3 §6.2.4.4 compares Separation definitions:
/// references are followed, so direct and indirect objects compare equal;
/// streams compare by decoded data and their dictionaries without
/// `/Length`, `/Filter` and `/DecodeParms`; numbers compare by value;
/// dictionary entries whose value is null are left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ObjectShape {
    Null,
    Boolean(bool),
    /// A number in a normal decimal spelling (`1`, `1.0` and `+1.` are all
    /// `1`).
    Number(String),
    String(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<ObjectShape>),
    /// Entries sorted by key.
    Dictionary(Vec<(Vec<u8>, ObjectShape)>),
    Stream {
        dictionary: Vec<(Vec<u8>, ObjectShape)>,
        data: Vec<u8>,
    },
    /// A reference back to an enclosing object, `n` levels up: a cycle.
    Cycle(usize),
}

/// A spot colour space.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SpotSpace {
    /// `[/Separation name alternateSpace tintTransform]`. A definition is
    /// `None` when it could not be read (an undecodable stream, or one
    /// beyond what StrictPDF follows).
    Separation {
        name: Vec<u8>,
        alternate: Option<ObjectShape>,
        tint_transform: Option<ObjectShape>,
    },
    /// `[/DeviceN names alternateSpace tintTransform attributes]`.
    DeviceN {
        /// The number of entries of the names array.
        components: usize,
        /// The colorant names (entries that are not names are left out).
        colorants: Vec<Vec<u8>>,
        /// The keys of the attributes' `/Colorants` dictionary and the
        /// names of its `/Process` `/Components`.
        described: Vec<Vec<u8>>,
    },
}

/// One spot colour space, reported once per stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotColourFact {
    pub space: SpotSpace,
    pub context: ContentContext,
}

/// Nesting followed when reading a definition.
const SHAPE_DEPTH: usize = 32;
/// Objects read for one definition at most.
const SHAPE_NODES: usize = 100_000;
/// Decoded stream data kept for one definition at most.
const SHAPE_DATA: usize = 4 * 1024 * 1024;

/// Reads a value's shape. `Ok(None)` is a definition that could not be
/// read; errors stop the scan (budget) or are gaps in colour evidence.
pub(super) fn shape(
    document: &Document<'_>,
    value: Option<&Value>,
    budget: &mut WorkBudget,
) -> Result<Option<ObjectShape>, IncompleteReason> {
    let Some(value) = value else {
        return Ok(Some(ObjectShape::Null));
    };
    let mut reader = ShapeReader {
        document,
        path: Vec::new(),
        nodes: 0,
        data: 0,
    };
    match reader.read(value, budget) {
        Ok(shape) => Ok(Some(shape)),
        Err(Stop::Unread) => Ok(None),
        Err(Stop::Incomplete(reason)) => Err(reason),
    }
}

enum Stop {
    /// The definition is not read; other evidence stands.
    Unread,
    Incomplete(IncompleteReason),
}

struct ShapeReader<'d, 'a> {
    document: &'d Document<'a>,
    /// Objects being read, outermost first.
    path: Vec<ObjRef>,
    nodes: usize,
    data: usize,
}

impl ShapeReader<'_, '_> {
    fn read(&mut self, value: &Value, budget: &mut WorkBudget) -> Result<ObjectShape, Stop> {
        self.nodes += 1;
        if self.nodes > SHAPE_NODES || self.path.len() > SHAPE_DEPTH {
            return Err(Stop::Unread);
        }
        if let ValueKind::Reference(reference) = &value.kind {
            if let Some(at) = self.path.iter().rposition(|r| r == reference) {
                return Ok(ObjectShape::Cycle(self.path.len() - at));
            }
            let resolved = match self.document.deref(value, budget) {
                Deref::Value(v) => v,
                Deref::Incomplete(reason) => return Err(Stop::Incomplete(reason)),
                _ => return Ok(ObjectShape::Null),
            };
            let object = resolved.object().cloned();
            let body = resolved.value().clone();
            self.path.push(*reference);
            let shape = match object.filter(|o| o.stream.is_some()) {
                Some(object) => self.stream(&object, budget),
                None => self.read(&body, budget),
            };
            self.path.pop();
            return shape;
        }
        Ok(match &value.kind {
            ValueKind::Null => ObjectShape::Null,
            ValueKind::Boolean(b) => ObjectShape::Boolean(*b),
            ValueKind::Integer(n) | ValueKind::Real(n) => {
                ObjectShape::Number(normal_number(n.spelling()))
            }
            ValueKind::Name(name) => ObjectShape::Name(name.clone()),
            ValueKind::String(string) => ObjectShape::String(string.bytes.clone()),
            ValueKind::Array(items) => ObjectShape::Array(
                items
                    .iter()
                    .map(|item| self.read(item, budget))
                    .collect::<Result<_, _>>()?,
            ),
            ValueKind::Dictionary(dictionary) => {
                ObjectShape::Dictionary(self.entries(dictionary, &[], budget)?)
            }
            _ => ObjectShape::Null,
        })
    }

    fn entries(
        &mut self,
        dictionary: &Dictionary,
        excluded: &[&[u8]],
        budget: &mut WorkBudget,
    ) -> Result<Vec<(Vec<u8>, ObjectShape)>, Stop> {
        let mut entries = Vec::new();
        for entry in dictionary.iter() {
            if excluded.contains(&entry.key.as_slice()) {
                continue;
            }
            let shape = self.read(&entry.value, budget)?;
            if shape != ObjectShape::Null {
                entries.push((entry.key.clone(), shape));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    fn stream(
        &mut self,
        object: &std::sync::Arc<strictpdf_document::ResolvedObject>,
        budget: &mut WorkBudget,
    ) -> Result<ObjectShape, Stop> {
        let Some(dictionary) = object.body.as_dictionary() else {
            return Ok(ObjectShape::Null);
        };
        let dictionary =
            self.entries(dictionary, &[b"Length", b"Filter", b"DecodeParms"], budget)?;
        let Some(access) = self.document.stream(object, budget) else {
            return Err(Stop::Unread);
        };
        let data = match self.document.decode(&access, budget) {
            Decoded::Data(data) => data.bytes.to_vec(),
            Decoded::Incomplete(reason @ IncompleteReason::BudgetExhausted { .. }) => {
                return Err(Stop::Incomplete(reason));
            }
            _ => return Err(Stop::Unread),
        };
        self.data += data.len();
        if self.data > SHAPE_DATA {
            return Err(Stop::Unread);
        }
        Ok(ObjectShape::Stream { dictionary, data })
    }
}

/// A number's value as a normal decimal spelling: no sign for zero, no
/// leading zeros before the point, no trailing zeros after it.
pub(crate) fn normal_number(spelling: &[u8]) -> String {
    let (negative, digits) = match spelling.split_first() {
        Some((b'-', rest)) => (true, rest),
        Some((b'+', rest)) => (false, rest),
        _ => (false, spelling),
    };
    let (whole, fraction) = match digits.iter().position(|&b| b == b'.') {
        Some(point) => (&digits[..point], &digits[point + 1..]),
        None => (digits, &[][..]),
    };
    let whole = String::from_utf8_lossy(whole);
    let fraction = String::from_utf8_lossy(fraction);
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    if whole.is_empty() && fraction.is_empty() {
        return "0".to_owned();
    }
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(if whole.is_empty() { "0" } else { whole });
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// The spot spaces a tracker found for the current operation, and those
/// already reported for the stream.
#[derive(Debug, Default)]
pub(super) struct Spots {
    pub pending: Vec<SpotSpace>,
    pub seen: HashSet<SpotSpace>,
}

#[cfg(test)]
mod tests {
    use super::normal_number;

    #[test]
    fn numbers_compare_by_value() {
        for (spelling, normal) in [
            ("1", "1"),
            ("1.0", "1"),
            ("+1.", "1"),
            ("-0.0", "0"),
            (".5", "0.5"),
            ("-007.250", "-7.25"),
            ("0", "0"),
        ] {
            assert_eq!(normal_number(spelling.as_bytes()), normal, "{spelling}");
        }
    }
}
