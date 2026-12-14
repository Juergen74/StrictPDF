//! ISO 19005-3 §6.1.6 (string objects), §6.1.8 (name objects) and
//! §6.1.13 (implementation limits) rules over the syntax census of objects, trailers and
//! content-stream operands.

use strictpdf_verification::{
    EvidenceRequest, EvidenceSet, FactKind, NameEntry, SpotSpace, StructureNameRole, SyntaxNote,
};

use super::{all_of, each};
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// Fails on every note `select` describes. The census sees every value,
/// so a complete census without such a note is a pass.
fn census(evidence: &EvidenceSet, select: impl Fn(&SyntaxNote) -> Option<String>) -> RuleOutcome {
    match each(evidence.object_syntax.as_ref(), select) {
        RuleOutcome::NotApplicable => RuleOutcome::Passed,
        outcome => outcome,
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

macro_rules! census_rule {
    ($name:ident, $id:literal, $clause:literal, $description:literal, $select:expr) => {
        #[derive(Debug)]
        pub(crate) struct $name;

        impl Rule for $name {
            fn id(&self) -> RuleId {
                RuleId($id)
            }

            fn clause(&self) -> Clause {
                Clause($clause)
            }

            fn description(&self) -> &'static str {
                $description
            }

            fn requires(&self) -> EvidenceRequest {
                EvidenceRequest::of(FactKind::ObjectSyntax)
            }

            fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
                census(evidence, $select)
            }
        }
    };
}

census_rule!(
    EvenHexStrings,
    "R-6.1.6-1",
    "6.1.6",
    "Hexadecimal strings contain an even number of hexadecimal digits.",
    |note| matches!(note, SyntaxNote::OddHexString)
        .then(|| "hexadecimal string with an odd number of characters".to_owned())
);

census_rule!(
    HexDigitsOnly,
    "R-6.1.6-2",
    "6.1.6",
    "Hexadecimal strings contain only hexadecimal digits and white-space.",
    |note| match note {
        SyntaxNote::NonHexCharacters { count } => Some(format!(
            "hexadecimal string with {count} characters that are not hexadecimal digits"
        )),
        _ => None,
    }
);

census_rule!(
    IntegerLimit,
    "R-6.1.13-1",
    "6.1.13",
    "Integers are within the signed 32-bit range.",
    |note| match note {
        SyntaxNote::IntegerBeyond32Bits { spelling } => {
            Some(format!(
                "integer {} is outside the 32-bit range",
                text(spelling)
            ))
        }
        _ => None,
    }
);

census_rule!(
    RealMaximum,
    "R-6.1.13-2",
    "6.1.13",
    "Real numbers do not exceed 3.403 × 10^38 in magnitude.",
    |note| match note {
        SyntaxNote::RealTooLarge { spelling } => {
            Some(format!(
                "real {} exceeds 3.403e38 in magnitude",
                text(spelling)
            ))
        }
        _ => None,
    }
);

census_rule!(
    StringLength,
    "R-6.1.13-3",
    "6.1.13",
    "Strings are at most 32767 bytes long.",
    |note| match note {
        SyntaxNote::LongString { length } => {
            Some(format!("string of {length} bytes (at most 32767 allowed)"))
        }
        _ => None,
    }
);

census_rule!(
    NameLength,
    "R-6.1.13-4",
    "6.1.13",
    "Names are at most 127 bytes long.",
    |note| match note {
        SyntaxNote::LongName { length } => {
            Some(format!("name of {length} bytes (at most 127 allowed)"))
        }
        _ => None,
    }
);

census_rule!(
    RealMinimum,
    "R-6.1.13-5",
    "6.1.13",
    "Non-zero real numbers are at least 1.175 × 10^-38 in magnitude.",
    |note| match note {
        SyntaxNote::RealTooSmall { spelling } => {
            Some(format!(
                "non-zero real {} is below 1.175e-38 in magnitude",
                text(spelling)
            ))
        }
        _ => None,
    }
);

rule!(
    /// R-6.1.13-11: page boundaries are 3 to 14 400 units in each
    /// direction.
    PageBoundarySize,
    "R-6.1.13-11",
    "6.1.13",
    "Every page boundary is at least 3 and at most 14 400 units wide and high.",
    EvidenceRequest::of(FactKind::PageBoxes),
    |evidence| super::each(evidence.page_boxes.as_ref(), |b| {
        let name = text(b.kind.key());
        let Some(corners) = &b.corners else {
            return Some(format!("page {} {name} is not four numbers", b.page + 1));
        };
        let n: Vec<f64> = corners
            .iter()
            .map(|c| c.parse().unwrap_or(f64::NAN))
            .collect();
        let (width, height) = ((n[2] - n[0]).abs(), (n[3] - n[1]).abs());
        let fits = |d: f64| (3.0..=14_400.0).contains(&d);
        (!(fits(width) && fits(height)))
            .then(|| format!("page {} {name} is {width} by {height} units", b.page + 1))
    })
);

/// The decoded bytes of `name` when they are not UTF-8.
fn not_utf8(name: &[u8], what: &str) -> Option<String> {
    std::str::from_utf8(name)
        .is_err()
        .then(|| format!("{what} /{} is not UTF-8", text(name)))
}

rule!(
    /// R-6.1.8-1: the names veraPDF reads as text (`CosUnicodeName`) are
    /// UTF-8: font `/BaseFont`, Separation and DeviceN colorant names, and
    /// structure types (element `/S`, `/RoleMap` keys and values).
    ///
    /// veraPDF checks `/BaseFont` after a UTF-8 decode and a Latin-1
    /// re-encode, which passes broken bytes and fails accented letters;
    /// this rule checks the bytes as written, as ISO 32000-1 §7.3.5 asks.
    UnicodeNames,
    "R-6.1.8-1",
    "6.1.8",
    "Font names, colorant names and structure types are valid UTF-8 once decoded.",
    EvidenceRequest::of(FactKind::Fonts)
        .with(FactKind::SpotColours)
        .with(FactKind::StructureNames),
    |evidence| all_of([
        each(evidence.fonts.as_ref(), |font| match &font.base_font {
            NameEntry::Name(name) => not_utf8(name, "font name"),
            _ => None,
        }),
        each(evidence.spot_colours.as_ref(), |spot| match &spot.space {
            SpotSpace::Separation { name, .. } => not_utf8(name, "Separation colorant"),
            SpotSpace::DeviceN { colorants, .. } => colorants
                .iter()
                .find_map(|c| not_utf8(c, "DeviceN colorant")),
            _ => None,
        }),
        each(evidence.structure_names.as_ref(), |entry| {
            let what = match entry.role {
                StructureNameRole::ElementType => "structure type",
                StructureNameRole::RoleMapKey => "role map key",
                _ => "role map value",
            };
            not_utf8(&entry.name, what)
        }),
    ])
);
