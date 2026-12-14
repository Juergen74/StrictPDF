//! The syntax census: Annex C limits and irregular encodings in objects,
//! trailers and content-stream operands (0.8 cases behind R-6.1.6-1 and
//! R-6.1.13-1 to -5).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_verification::{FactKind, Facts, SyntaxNote};
use test_pdf::{E, Pdf, simple, zero};

fn notes(bytes: &[u8]) -> Facts<SyntaxNote> {
    collect(bytes, FactKind::ObjectSyntax)
        .object_syntax
        .unwrap()
}

fn only(bytes: &[u8]) -> Vec<SyntaxNote> {
    let found = notes(bytes);
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn object(body: &str) -> Vec<SyntaxNote> {
    only(&simple("", &[body], "").bytes)
}

#[test]
fn ordinary_values_are_not_noted() {
    assert!(object("<< /A 2147483647 /B -2147483648 /C 3.5 /D 0.0 /E (x) /F <0a1B> >>").is_empty());
}

#[test]
fn integers_beyond_32_bits() {
    assert_eq!(
        object("[2147483648 -2147483649 2147483647]"),
        vec![
            SyntaxNote::IntegerBeyond32Bits {
                spelling: b"2147483648".to_vec()
            },
            SyntaxNote::IntegerBeyond32Bits {
                spelling: b"-2147483649".to_vec()
            },
        ]
    );
}

#[test]
fn reals_beyond_single_precision() {
    let big = format!("3404{}.0", "0".repeat(35));
    let small = format!("-0.{}1", "0".repeat(38));
    let found = object(&format!("[{big} {small} 0.000]"));
    assert_eq!(
        found,
        vec![
            SyntaxNote::RealTooLarge {
                spelling: big.into_bytes()
            },
            SyntaxNote::RealTooSmall {
                spelling: small.into_bytes()
            },
        ]
    );
}

#[test]
fn long_strings_and_names_count_decoded_bytes() {
    // 32767 bytes is allowed, written as hex it takes twice the digits.
    let ok = "41".repeat(32_767);
    assert!(object(&format!("<{ok}>")).is_empty());
    let long = "a".repeat(32_768);
    assert_eq!(
        object(&format!("({long})")),
        vec![SyntaxNote::LongString { length: 32_768 }]
    );
    // #41 is one byte: 127 bytes decoded.
    let name = format!("/{}#41", "a".repeat(126));
    assert!(object(&format!("<< {name} 1 >>")).is_empty());
    let name = format!("/{}", "a".repeat(128));
    assert_eq!(
        object(&format!("<< /K {name} >>")),
        vec![SyntaxNote::LongName { length: 128 }]
    );
}

#[test]
fn odd_hex_strings_and_non_utf8_names() {
    assert_eq!(
        object("[<abc> /a#ff]"),
        vec![
            SyntaxNote::OddHexString,
            SyntaxNote::NameNotUtf8 {
                name: b"a\xff".to_vec()
            },
        ]
    );
}

#[test]
fn hex_strings_with_other_characters_are_noted_and_counted_as_verapdf_does() {
    // "g" is skipped and counted: three characters, so also odd.
    assert_eq!(
        object("<a g b>"),
        vec![
            SyntaxNote::OddHexString,
            SyntaxNote::NonHexCharacters { count: 1 },
        ]
    );
    // Three digits and one skipped character: four, even.
    assert_eq!(
        object("<abc?>"),
        vec![SyntaxNote::NonHexCharacters { count: 1 }]
    );
}

#[test]
fn trailers_are_included() {
    let pdf = simple("", &[], "/Extra 99999999999");
    assert_eq!(
        only(&pdf.bytes),
        vec![SyntaxNote::IntegerBeyond32Bits {
            spelling: b"99999999999".to_vec()
        }]
    );
}

#[test]
fn content_operands_are_included() {
    let mut pdf = Pdf::new();
    let content = b"q 99999999999 0 0 1 0 0 cm <abc> Tj BI /W 1 /H 1 /BPC 8 /CS /G /D [0 4294967296] ID x EI Q";
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Contents 4 0 R >>",
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "", content))),
    ];
    pdf.classic(&entries, "/Size 5 /Root 1 0 R");
    let found = notes(&pdf.bytes);
    assert!(found.completeness.is_complete());
    let found: Vec<_> = found.observations.into_iter().collect();
    assert_eq!(
        found.iter().map(|o| o.fact.clone()).collect::<Vec<_>>(),
        vec![
            SyntaxNote::IntegerBeyond32Bits {
                spelling: b"99999999999".to_vec()
            },
            SyntaxNote::OddHexString,
            SyntaxNote::IntegerBeyond32Bits {
                spelling: b"4294967296".to_vec()
            },
        ]
    );
    // Notes from content point into the decoded content of stream 4.
    let decoded = found[0].provenance.decoded.unwrap();
    assert_eq!(decoded.stream.num, 4);
    assert_eq!(
        &content[decoded.span.start..decoded.span.end],
        b"99999999999"
    );
}

#[test]
fn unreadable_content_leaves_the_census_incomplete() {
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Contents 4 0 R >>",
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "/Filter /LZWDecode", b"\x80"))),
    ];
    pdf.classic(&entries, "/Size 5 /Root 1 0 R");
    assert!(!notes(&pdf.bytes).completeness.is_complete());
}
