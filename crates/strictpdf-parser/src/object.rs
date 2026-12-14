//! Parsed PDF values with source spans (ISO 32000-1 §7.3).

use strictpdf_core::{ByteSpan, ObjRef};

use crate::lexer::StringForm;

/// A parsed value and the exact bytes it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Value {
    pub span: ByteSpan,
    pub kind: ValueKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueKind {
    Null,
    Boolean(bool),
    Integer(Number),
    Real(Number),
    /// Decoded name bytes without the leading `/`.
    Name(Vec<u8>),
    String(PdfString),
    Array(Vec<Value>),
    Dictionary(Dictionary),
    Reference(ObjRef),
}

/// A number kept in its exact source spelling, so that precision and
/// implementation-limit checks never depend on a lossy conversion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Number {
    spelling: Vec<u8>,
}

impl Number {
    pub(crate) fn new(spelling: Vec<u8>) -> Self {
        Self { spelling }
    }

    pub fn spelling(&self) -> &[u8] {
        &self.spelling
    }

    /// The value as an `i64`, if it is an integer spelling that fits.
    pub fn as_i64(&self) -> Option<i64> {
        let text = std::str::from_utf8(&self.spelling).ok()?;
        text.parse().ok()
    }

    /// The value as an `f64`. Lossy for long spellings; use for geometry, not
    /// for limit checks.
    pub fn as_f64(&self) -> Option<f64> {
        let text = std::str::from_utf8(&self.spelling).ok()?;
        // Rust accepts "4." and ".5" but not "+.5"; normalise a leading sign.
        let (negative, digits) = match text.as_bytes().first() {
            Some(b'-') => (true, text.get(1..)?),
            Some(b'+') => (false, text.get(1..)?),
            _ => (false, text),
        };
        let value: f64 = digits.parse().ok()?;
        Some(if negative { -value } else { value })
    }
}

/// A string's decoded bytes and how it was written.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PdfString {
    pub bytes: Vec<u8>,
    pub form: StringForm,
}

/// A dictionary in source order. Duplicate keys are kept, because a strict
/// validator must be able to report them; use [`Dictionary::get`] to read a
/// key that must be unique.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dictionary {
    pub entries: Vec<DictionaryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionaryEntry {
    pub key: Vec<u8>,
    /// Span of the `/Key` token.
    pub key_span: ByteSpan,
    pub value: Value,
}

/// Result of looking up a key that must appear at most once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup<'v> {
    Missing,
    Unique(&'v DictionaryEntry),
    /// The key appears more than once; the entries are the first two.
    Duplicate(&'v DictionaryEntry, &'v DictionaryEntry),
}

impl<'v> Lookup<'v> {
    /// The value if the key appears exactly once.
    pub fn unique(self) -> Option<&'v Value> {
        match self {
            Self::Unique(entry) => Some(&entry.value),
            Self::Missing | Self::Duplicate(..) => None,
        }
    }
}

impl Dictionary {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, key: &[u8]) -> Lookup<'_> {
        let mut matches = self.entries.iter().filter(|entry| entry.key == key);
        match (matches.next(), matches.next()) {
            (None, _) => Lookup::Missing,
            (Some(entry), None) => Lookup::Unique(entry),
            (Some(first), Some(second)) => Lookup::Duplicate(first, second),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &DictionaryEntry> {
        self.entries.iter()
    }
}

impl Value {
    pub fn as_name(&self) -> Option<&[u8]> {
        match &self.kind {
            ValueKind::Name(name) => Some(name),
            _ => None,
        }
    }

    pub fn as_integer(&self) -> Option<i64> {
        match &self.kind {
            ValueKind::Integer(number) => number.as_i64(),
            _ => None,
        }
    }

    pub fn as_dictionary(&self) -> Option<&Dictionary> {
        match &self.kind {
            ValueKind::Dictionary(dictionary) => Some(dictionary),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match &self.kind {
            ValueKind::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_reference(&self) -> Option<ObjRef> {
        match &self.kind {
            ValueKind::Reference(reference) => Some(*reference),
            _ => None,
        }
    }

    /// Visits this value and every nested value, depth first, in source order.
    pub fn walk<'v>(&'v self, visit: &mut impl FnMut(&'v Value)) {
        visit(self);
        match &self.kind {
            ValueKind::Array(items) => items.iter().for_each(|item| item.walk(visit)),
            ValueKind::Dictionary(dictionary) => dictionary
                .entries
                .iter()
                .for_each(|entry| entry.value.walk(visit)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_spelling_and_convert_conservatively() {
        let n = |s: &[u8]| Number::new(s.to_vec());
        assert_eq!(n(b"+17").as_i64(), Some(17));
        assert_eq!(n(b"-98").as_i64(), Some(-98));
        assert_eq!(n(b"123456789012345678901234567890").as_i64(), None);
        assert_eq!(n(b"-.002").as_f64(), Some(-0.002));
        assert_eq!(n(b"+.5").as_f64(), Some(0.5));
        assert_eq!(n(b"4.").as_f64(), Some(4.0));
        assert_eq!(n(b"0.10").spelling(), b"0.10");
    }
}
