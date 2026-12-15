//! Object syntax census: every value written in the file's objects and
//! trailers, in every revision, checked against the architectural limits
//! of ISO 32000-1 Annex C and for irregular encodings (odd hexadecimal
//! digit counts, names that are not UTF-8).
//!
//! Only notable occurrences are observations; a complete family with none
//! means every value was seen and none was notable. Operands in content
//! streams are checked while the content is scanned (`content::scan`) and
//! merged in by the evidence engine.

use std::cmp::Ordering;

use strictpdf_core::{
    BudgetKind, ByteSpan, Completeness, IncompleteReason, Provenance, WorkBudget,
};
use strictpdf_document::{Document, Location, Resolution};
use strictpdf_parser::lexer::StringForm;
use strictpdf_parser::{Section, Value, ValueKind};

use crate::physical::RevisionViews;
use crate::{Facts, Observation};

/// A value worth noting. The limits are those of ISO 32000-1 Annex C.1
/// (32-bit integers, single-precision reals, 32 767-byte strings, 127-byte
/// names); lengths are of the decoded bytes (TN0010 A005).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyntaxNote {
    /// An integer outside -2 147 483 648 to 2 147 483 647.
    IntegerBeyond32Bits { spelling: Vec<u8> },
    /// A real whose magnitude exceeds 3.403 × 10^38.
    RealTooLarge { spelling: Vec<u8> },
    /// A non-zero real whose magnitude is below 1.175 × 10^-38.
    RealTooSmall { spelling: Vec<u8> },
    /// A string longer than 32 767 bytes.
    LongString { length: usize },
    /// A name (dictionary keys included) longer than 127 bytes.
    LongName { length: usize },
    /// A hexadecimal string with an odd number of characters other than
    /// whitespace (digits and skipped characters, as veraPDF counts).
    OddHexString,
    /// A hexadecimal string with `count` characters that are neither
    /// digits nor whitespace (skipped when decoding).
    NonHexCharacters { count: usize },
    /// A name whose bytes are not valid UTF-8.
    NameNotUtf8 { name: Vec<u8> },
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<SyntaxNote> {
    let inventory = document.inventory();
    let mut census = Census {
        notes: Vec::new(),
        completeness: Completeness::Complete,
    };
    for revision in &inventory.revisions {
        for section in revision.sections() {
            let Section::Classic(section) = section else {
                continue;
            };
            let id = strictpdf_core::RevisionId(u32::try_from(revision.index).unwrap_or(u32::MAX));
            if census.charge(budget, section.trailer.span.len()).is_err() {
                return census.finish();
            }
            census.value(&section.trailer, &|span| {
                Provenance::at(span).with_revision(id)
            });
        }
    }
    let mut views = RevisionViews::new(document);
    for object in &inventory.objects {
        let Some(view) = views.get(object.revision) else {
            census.unknown(IncompleteReason::Unsupported {
                feature: "revision could not be opened",
            });
            continue;
        };
        match view.read_physical(object, budget) {
            Ok(read) => {
                let origin = read.origin;
                census.value(&read.body, &|span| origin.provenance_of(span));
            }
            Err(reason @ IncompleteReason::BudgetExhausted { .. }) => {
                census.unknown(reason);
                return census.finish();
            }
            Err(reason) => census.unknown(reason),
        }
    }
    for member in &inventory.compressed {
        let Some(view) = views.get(member.revision) else {
            census.unknown(IncompleteReason::Unsupported {
                feature: "revision could not be opened",
            });
            continue;
        };
        match view.resolve(member.id, budget) {
            Resolution::Object(read)
                if matches!(read.origin.location, Location::Compressed { container, index, .. }
                    if container == member.container && index == member.index) =>
            {
                let origin = read.origin;
                census.value(&read.body, &|span| origin.provenance_of(span));
            }
            Resolution::Incomplete(reason @ IncompleteReason::BudgetExhausted { .. }) => {
                census.unknown(reason);
                return census.finish();
            }
            Resolution::Incomplete(reason) => census.unknown(reason),
            _ => census.unknown(IncompleteReason::Unresolvable {
                reference: member.id,
            }),
        }
    }
    census.finish()
}

/// Notable values found so far, and whether every value was seen.
#[derive(Debug)]
pub(crate) struct Census {
    pub(crate) notes: Vec<Observation<SyntaxNote>>,
    completeness: Completeness,
}

impl Default for Census {
    fn default() -> Self {
        Self {
            notes: Vec::new(),
            completeness: Completeness::Complete,
        }
    }
}

impl Census {
    fn charge(&mut self, budget: &mut WorkBudget, amount: usize) -> Result<(), ()> {
        budget
            .charge(BudgetKind::Work, u64::try_from(amount).unwrap_or(u64::MAX))
            .map_err(|e| {
                self.unknown(IncompleteReason::BudgetExhausted { resource: e.kind });
            })
    }

    fn unknown(&mut self, reason: IncompleteReason) {
        if self.completeness.is_complete() {
            self.completeness = Completeness::Incomplete(reason);
        }
    }

    pub(crate) fn finish(self) -> Facts<SyntaxNote> {
        Facts {
            observations: self.notes,
            completeness: self.completeness,
        }
    }

    fn note(&mut self, note: SyntaxNote, provenance: Provenance) {
        self.notes.push(Observation {
            fact: note,
            provenance,
        });
    }

    pub(crate) fn name(&mut self, name: &[u8], at: Provenance) {
        if name.len() > 127 {
            self.note(SyntaxNote::LongName { length: name.len() }, at);
        }
        if std::str::from_utf8(name).is_err() {
            self.note(
                SyntaxNote::NameNotUtf8 {
                    name: name.to_vec(),
                },
                at,
            );
        }
    }

    pub(crate) fn value(&mut self, value: &Value, at: &dyn Fn(ByteSpan) -> Provenance) {
        let here = at(value.span);
        match &value.kind {
            ValueKind::Integer(number) if !fits_i32(number.spelling()) => {
                self.note(
                    SyntaxNote::IntegerBeyond32Bits {
                        spelling: number.spelling().to_vec(),
                    },
                    here,
                );
            }
            ValueKind::Real(number) => {
                let spelling = number.spelling();
                if compare_magnitude(spelling, b"3403", 38) == Ordering::Greater {
                    self.note(
                        SyntaxNote::RealTooLarge {
                            spelling: spelling.to_vec(),
                        },
                        here,
                    );
                } else if !is_zero(spelling)
                    && compare_magnitude(spelling, b"1175", -38) == Ordering::Less
                {
                    self.note(
                        SyntaxNote::RealTooSmall {
                            spelling: spelling.to_vec(),
                        },
                        here,
                    );
                }
            }
            ValueKind::String(string) => {
                if string.bytes.len() > 32_767 {
                    self.note(
                        SyntaxNote::LongString {
                            length: string.bytes.len(),
                        },
                        here,
                    );
                }
                if let StringForm::Hex {
                    odd_digits,
                    non_hex,
                } = string.form
                {
                    // veraPDF counts every character that is not
                    // whitespace (hexCount), skipped ones included.
                    if odd_digits != (non_hex % 2 == 1) {
                        self.note(SyntaxNote::OddHexString, here);
                    }
                    if non_hex > 0 {
                        self.note(SyntaxNote::NonHexCharacters { count: non_hex }, here);
                    }
                }
            }
            ValueKind::Name(name) => self.name(name, here),
            ValueKind::Array(items) => items.iter().for_each(|item| self.value(item, at)),
            ValueKind::Dictionary(dictionary) => {
                for entry in &dictionary.entries {
                    self.name(&entry.key, at(entry.key_span));
                    self.value(&entry.value, at);
                }
            }
            _ => {}
        }
    }
}

/// True when an integer spelling (optional sign, digits) is within the
/// signed 32-bit range. Exact for any length.
pub(crate) fn fits_i32(spelling: &[u8]) -> bool {
    let (negative, digits) = match spelling.first() {
        Some(b'-') => (true, &spelling[1..]),
        Some(b'+') => (false, &spelling[1..]),
        _ => (false, spelling),
    };
    let start = digits
        .iter()
        .position(|d| *d != b'0')
        .unwrap_or(digits.len());
    let digits = &digits[start..];
    let limit: &[u8] = if negative {
        b"2147483648"
    } else {
        b"2147483647"
    };
    digits.len() < limit.len() || (digits.len() == limit.len() && digits <= limit)
}

/// True when a real spelling is zero.
pub(crate) fn is_zero(spelling: &[u8]) -> bool {
    spelling
        .iter()
        .all(|b| matches!(b, b'0' | b'.' | b'+' | b'-'))
}

/// Compares the magnitude of a real spelling (`[+-]digits[.digits]`; PDF
/// has no exponent form) with the number whose significant digits are
/// `mantissa`, the first standing for 10^`exponent`: `(b"3403", 38)` is
/// 3.403 × 10^38. Exact, without floating point.
pub(crate) fn compare_magnitude(spelling: &[u8], mantissa: &[u8], exponent: i64) -> Ordering {
    let body = match spelling.first() {
        Some(b'-' | b'+') => &spelling[1..],
        _ => spelling,
    };
    let point = body.iter().position(|b| *b == b'.').unwrap_or(body.len());
    let digits: Vec<u8> = body.iter().copied().filter(u8::is_ascii_digit).collect();
    let Some(first) = digits.iter().position(|d| *d != b'0') else {
        return Ordering::Less; // zero
    };
    // The first significant digit stands for 10^e.
    let e = i64::try_from(point).unwrap_or(i64::MAX) - i64::try_from(first).unwrap_or(0) - 1;
    match e.cmp(&exponent) {
        Ordering::Equal => {}
        other => return other,
    }
    let significant = &digits[first..];
    let significant = &significant[..significant
        .iter()
        .rposition(|d| *d != b'0')
        .map_or(0, |i| i + 1)];
    let mantissa = &mantissa[..mantissa
        .iter()
        .rposition(|d| *d != b'0')
        .map_or(0, |i| i + 1)];
    significant.cmp(mantissa)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_range_is_exact() {
        assert!(fits_i32(b"2147483647"));
        assert!(!fits_i32(b"2147483648"));
        assert!(fits_i32(b"-2147483648"));
        assert!(!fits_i32(b"-2147483649"));
        assert!(fits_i32(b"+0002147483647"));
        assert!(!fits_i32(b"99999999999999999999999"));
        assert!(fits_i32(b"0"));
    }

    #[test]
    fn real_magnitudes_are_exact() {
        let big = |s: &[u8]| compare_magnitude(s, b"3403", 38);
        let small = |s: &[u8]| compare_magnitude(s, b"1175", -38);
        let max = format!("3403{}", "0".repeat(35));
        assert_eq!(big(max.as_bytes()), Ordering::Equal);
        assert_eq!(big(format!("{max}.0001").as_bytes()), Ordering::Greater);
        assert_eq!(big(format!("-{max}1").as_bytes()), Ordering::Greater);
        assert_eq!(big(b"3.5"), Ordering::Less);
        assert_eq!(big(b"0.0"), Ordering::Less);
        let min = format!("0.{}1175", "0".repeat(37));
        assert_eq!(small(min.as_bytes()), Ordering::Equal);
        assert_eq!(
            small(format!("0.{}1174", "0".repeat(37)).as_bytes()),
            Ordering::Less
        );
        assert_eq!(
            small(format!("-.{}2", "0".repeat(37)).as_bytes()),
            Ordering::Greater
        );
        assert_eq!(small(b"1."), Ordering::Greater);
        assert!(is_zero(b"-0.000"));
        assert!(!is_zero(b"0.001"));
    }
}
