//! The contents of embedded files (ISO 32000-1 §7.11.4, ISO 19005-3 §6.8).
//!
//! Not evidence for any rule: this hands the embedded files themselves to
//! the caller, for example the XML of a Factur-X or ZUGFeRD invoice. The
//! file specifications are found exactly as for the rules (see
//! [`crate::files`]); each embedded file stream is then decoded within the
//! run's budget, and its bytes are returned while the total stays within
//! the caller's cap.

use std::borrow::Cow;

use strictpdf_core::{Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{Decoded, Document, FilterChain, Resolution};

use crate::files::{self, ParamsDetail};
use crate::{Facts, NameEntry, Observation};

/// One embedded file of one file specification, with its contents.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EmbeddedFileContent {
    /// The file specification object; `None` for a direct dictionary.
    pub file_spec: Option<ObjRef>,
    /// The embedded file stream.
    pub stream: ObjRef,
    /// The specification's `/F` string, as stored.
    pub file_name: Option<Vec<u8>>,
    /// The specification's `/UF` string, as stored.
    pub unicode_file_name: Option<Vec<u8>>,
    /// The specification's `/Desc` string, as stored.
    pub description: Option<Vec<u8>>,
    /// The specification's `/AFRelationship`.
    pub relationship: NameEntry,
    /// Some `/AF` array refers to the file specification, or the Catalog's
    /// holds it directly (non-conforming with `/EF`, handled best-effort).
    /// Direct specifications in other `/AF` arrays are not tracked.
    pub associated: bool,
    /// The Catalog's own `/AF` array refers to the file specification.
    pub associated_with_document: bool,
    /// A value of the Catalog's `/EmbeddedFiles` name tree.
    pub in_embedded_files: bool,
    /// The stream's `/Subtype` (a MIME type).
    pub subtype: NameEntry,
    /// The stream's `/Params` entries.
    pub params: ParamsDetail,
    pub data: ContentData,
}

/// The decoded data of an embedded file stream, or why it is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContentData {
    Bytes(Vec<u8>),
    /// Decoding would exceed the cap on returned bytes. `size` is the
    /// decoded size when known, else the encoded size.
    TooLarge {
        size: u64,
    },
    /// The data could not be decoded, or the budget ran out first.
    Unavailable(IncompleteReason),
}

/// The embedded files of `document`, returning at most `max_bytes` of
/// file contents in total.
pub(crate) fn collect(
    document: &Document<'_>,
    max_bytes: usize,
    budget: &mut WorkBudget,
) -> Facts<EmbeddedFileContent> {
    let facts = files::collect_detailed(document, budget);
    let mut remaining = max_bytes;
    let mut observations = Vec::new();
    for (spec, detail) in facts.specs.observations.iter().zip(&facts.spec_details) {
        for stream in &detail.streams {
            let Some(embedded) = facts
                .embedded
                .observations
                .iter()
                .find(|o| o.fact.stream == *stream)
            else {
                continue;
            };
            let data = contents(document, *stream, &mut remaining, budget);
            observations.push(Observation {
                fact: EmbeddedFileContent {
                    file_spec: spec.fact.object,
                    stream: *stream,
                    file_name: detail.file_name.clone(),
                    unicode_file_name: detail.unicode_file_name.clone(),
                    description: detail.description.clone(),
                    relationship: spec.fact.relationship.clone(),
                    // The rules' fact counts only indirect specifications
                    // (the veraPDF model). A direct one with /EF in the
                    // Catalog's /AF does not conform, but its file is
                    // returned as associated, best-effort.
                    associated: spec.fact.associated || detail.associated_with_document,
                    associated_with_document: detail.associated_with_document,
                    in_embedded_files: spec.fact.in_embedded_files,
                    subtype: embedded.fact.subtype.clone(),
                    params: facts
                        .params_details
                        .get(stream)
                        .cloned()
                        .unwrap_or_default(),
                    data,
                },
                provenance: embedded.provenance,
            });
        }
    }
    let completeness = match (&facts.specs.completeness, &facts.embedded.completeness) {
        (Completeness::Incomplete(reason), _) | (_, Completeness::Incomplete(reason)) => {
            Completeness::Incomplete(reason.clone())
        }
        _ => Completeness::Complete,
    };
    Facts {
        observations,
        completeness,
    }
}

fn len_u64(len: usize) -> u64 {
    u64::try_from(len).unwrap_or(u64::MAX)
}

/// Decodes one embedded file stream, charging `remaining`.
fn contents(
    document: &Document<'_>,
    stream: ObjRef,
    remaining: &mut usize,
    budget: &mut WorkBudget,
) -> ContentData {
    let object = match document.resolve(stream, budget) {
        Resolution::Object(object) => object,
        Resolution::Incomplete(reason) => return ContentData::Unavailable(reason),
        _ => return ContentData::Unavailable(IncompleteReason::Unresolvable { reference: stream }),
    };
    let Some(access) = document.stream(&object, budget) else {
        return ContentData::Unavailable(IncompleteReason::Unresolvable { reference: stream });
    };
    // Unfiltered data is as large as it is encoded: no need to decode it
    // to know that it does not fit.
    let unfiltered = matches!(&access.filters, FilterChain::Declared(stages) if stages.is_empty());
    if unfiltered && access.data.len() > *remaining {
        return ContentData::TooLarge {
            size: len_u64(access.data.len()),
        };
    }
    match document.decode(&access, budget) {
        Decoded::Data(data) => {
            let len = data.bytes.len();
            if len > *remaining {
                return ContentData::TooLarge { size: len_u64(len) };
            }
            *remaining -= len;
            ContentData::Bytes(data.bytes.into_owned())
        }
        Decoded::Unsupported { feature } => {
            ContentData::Unavailable(IncompleteReason::Unsupported {
                feature: match feature {
                    Cow::Borrowed(feature) => feature,
                    Cow::Owned(_) => "a filter of an embedded file stream",
                },
            })
        }
        Decoded::Invalid { detail, at } => {
            ContentData::Unavailable(IncompleteReason::Malformed { at, detail })
        }
        Decoded::Incomplete(reason) => ContentData::Unavailable(reason),
        _ => ContentData::Unavailable(IncompleteReason::Unsupported {
            feature: "unknown decoding outcome",
        }),
    }
}

/// Decodes a PDF text string (ISO 32000-1 §7.9.2.2): UTF-16BE with a byte
/// order mark, UTF-8 with one (ISO 32000-2), otherwise PDFDocEncoding.
/// Bytes that do not decode become U+FFFD; language escapes are dropped.
pub fn text_string(bytes: &[u8]) -> String {
    let text = match bytes {
        [0xFE, 0xFF, rest @ ..] => {
            let units: Vec<u16> = rest
                .chunks(2)
                .map(|pair| match pair {
                    [high, low] => u16::from_be_bytes([*high, *low]),
                    _ => 0xFFFD,
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|b| pdf_doc_char(*b)).collect(),
    };
    without_language_escapes(text)
}

/// Drops `ESC ... ESC` language and country codes of Unicode text strings.
fn without_language_escapes(text: String) -> String {
    if !text.contains('\u{1B}') {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut in_escape = false;
    for c in text.chars() {
        if c == '\u{1B}' {
            in_escape = !in_escape;
        } else if !in_escape {
            out.push(c);
        }
    }
    out
}

/// One byte of PDFDocEncoding (ISO 32000-1 Annex D.2).
fn pdf_doc_char(byte: u8) -> char {
    const HIGH: [char; 33] = [
        '\u{2022}', '\u{2020}', '\u{2021}', '\u{2026}', '\u{2014}', '\u{2013}', '\u{0192}',
        '\u{2044}', '\u{2039}', '\u{203A}', '\u{2212}', '\u{2030}', '\u{201E}', '\u{201C}',
        '\u{201D}', '\u{2018}', '\u{2019}', '\u{201A}', '\u{2122}', '\u{FB01}', '\u{FB02}',
        '\u{0141}', '\u{0152}', '\u{0160}', '\u{0178}', '\u{017D}', '\u{0131}', '\u{0142}',
        '\u{0153}', '\u{0161}', '\u{017E}', '\u{FFFD}', '\u{20AC}',
    ];
    const LOW: [char; 8] = [
        '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}',
        '\u{02DC}',
    ];
    match byte {
        0x18..=0x1F => LOW
            .get(usize::from(byte - 0x18))
            .copied()
            .unwrap_or('\u{FFFD}'),
        0x7F | 0xAD => '\u{FFFD}',
        0x80..=0xA0 => HIGH
            .get(usize::from(byte - 0x80))
            .copied()
            .unwrap_or('\u{FFFD}'),
        _ => char::from(byte),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_strings_decode_in_all_three_encodings() {
        assert_eq!(text_string(b"factur-x.xml"), "factur-x.xml");
        assert_eq!(
            text_string(b"\xFE\xFF\x00f\x00\xFC\x00r"),
            "f\u{FC}r",
            "UTF-16BE"
        );
        assert_eq!(text_string(b"\xEF\xBB\xBFf\xC3\xBCr"), "f\u{FC}r", "UTF-8");
        assert_eq!(text_string(b"\xA0 5\x84"), "\u{20AC} 5\u{2014}");
        assert_eq!(text_string(b"\x18\x9F"), "\u{02D8}\u{FFFD}");
        assert_eq!(
            text_string(b"\xFE\xFF\x00\x1B\x00d\x00e\x00\x1B\x00a"),
            "a",
            "language escape dropped"
        );
        assert_eq!(text_string(b"\xFE\xFF\x00a\x00"), "a\u{FFFD}");
    }
}
