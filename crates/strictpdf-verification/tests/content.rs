//! Content facts: which streams are found, graphics-state nesting,
//! undefined operators and inline images. Re-expresses the 0.8 cases
//! behind R-6.1.13-8, R-6.2.2-1, R-6.1.10-1 and the inline Interpolate
//! check as facts.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{collect, collect_with};
use strictpdf_core::{IncompleteReason, Limits, WorkBudget};
use strictpdf_verification::{
    ContentContext, ContentStreamFact, EvidenceRequest, FactKind, Facts, InlineFilters, InlineFlag,
    InlineImageFact, MarkProperty, UndefinedOperatorFact,
};
use test_pdf::{E, Pdf, zero};

/// An object of the test file: a dictionary or a stream.
enum O<'a> {
    D(&'a str),
    S(&'a str, &'a [u8]),
}

/// One page (object 3) with `page` added to its dictionary, and `objects`
/// numbered from 4.
fn file(page: &str, objects: &[O<'_>]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    entries.push((1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))));
    entries.push((
        2,
        E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
    ));
    entries.push((
        3,
        E::Used(pdf.obj(
            3,
            &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] {page} >>"),
        )),
    ));
    for (i, object) in objects.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 4;
        let at = match object {
            O::D(body) => pdf.obj(number, body),
            O::S(dict, data) => pdf.stream_obj(number, dict, data),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

/// A page whose only content stream (object 4) is `content`.
fn page(content: &[u8]) -> Vec<u8> {
    file("/Contents 4 0 R", &[O::S("", content)])
}

fn streams(bytes: &[u8]) -> Facts<ContentStreamFact> {
    collect(bytes, FactKind::ContentStreams)
        .content_streams
        .unwrap()
}

fn undefined(bytes: &[u8]) -> Facts<UndefinedOperatorFact> {
    collect(bytes, FactKind::UndefinedOperators)
        .undefined_operators
        .unwrap()
}

fn inline(bytes: &[u8]) -> Facts<InlineImageFact> {
    collect(bytes, FactKind::InlineImages)
        .inline_images
        .unwrap()
}

fn facts<T: Clone>(facts: &Facts<T>) -> Vec<T> {
    facts.observations.iter().map(|o| o.fact.clone()).collect()
}

/// The only stream fact of a complete family.
fn only(bytes: &[u8]) -> ContentStreamFact {
    let found = streams(bytes);
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    let [fact] = facts(&found).try_into().unwrap();
    fact
}

/// zlib data with one stored (uncompressed) deflate block.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let len = u16::try_from(data.len()).unwrap();
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&(!len).to_le_bytes());
    out.extend_from_slice(data);
    let (mut a, mut b) = (1u32, 0u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

#[test]
fn nesting_is_measured_per_stream() {
    let fact = only(&page(b"q q Q q q q Q Q Q Q"));
    assert_eq!(fact.context, ContentContext::Page { index: 0 });
    assert_eq!(fact.operations, 10);
    assert_eq!(fact.max_nesting, 4);
    assert_eq!((fact.open_at_end, fact.unmatched_restores), (0, 0));

    let fact = only(&page(b"Q q q"));
    assert_eq!(fact.max_nesting, 2);
    assert_eq!((fact.open_at_end, fact.unmatched_restores), (2, 1));

    let deep = "q ".repeat(29) + &"Q ".repeat(29);
    assert_eq!(only(&page(deep.as_bytes())).max_nesting, 29);
}

#[test]
fn page_contents_array_is_one_stream() {
    // An operation may continue in the next stream (§7.8.2).
    let bytes = file(
        "/Contents [4 0 R 5 0 R]",
        &[O::S("", b"q 1 0 0"), O::S("", b"1 0 0 cm Q")],
    );
    let fact = only(&bytes);
    assert_eq!(fact.streams.len(), 2);
    assert_eq!(fact.operations, 3);
    assert_eq!((fact.max_nesting, fact.open_at_end), (1, 0));
}

#[test]
fn flate_content_is_decoded() {
    let data = zlib_stored(b"q q Q Q");
    let bytes = file("/Contents 4 0 R", &[O::S("/Filter /FlateDecode", &data)]);
    assert_eq!(only(&bytes).max_nesting, 2);
}

#[test]
fn forms_count_their_own_nesting() {
    // TN0010 A004: a Form XObject starts its own count.
    let bytes = file(
        "/Contents 4 0 R /Resources << /XObject << /F1 5 0 R /F2 5 0 R >> >>",
        &[
            O::S("", b"q /F1 Do Q"),
            O::S("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b"q q Q Q"),
        ],
    );
    let found = streams(&bytes);
    assert!(found.completeness.is_complete());
    let found = facts(&found);
    // The form is listed twice in the resources but scanned once.
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].max_nesting, 1);
    assert_eq!(found[1].context, ContentContext::Form);
    assert_eq!(found[1].max_nesting, 2);
}

#[test]
fn nested_resources_and_appearances_are_reached() {
    let bytes = file(
        "/Contents 4 0 R /Annots [9 0 R] /Resources << \
         /XObject << /Im 5 0 R /Fm 6 0 R >> \
         /Pattern << /P 7 0 R >> \
         /Font << /T3 << /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] \
            /FontMatrix [1 0 0 1 0 0] /Encoding << /Differences [0 /a] >> \
            /FirstChar 0 /LastChar 0 /Widths [1] /CharProcs << /a 8 0 R >> >> >> \
         /ExtGState << /GS << /SMask << /S /Luminosity /G 10 0 R >> >> >> >>",
        &[
            O::S("", b"q Q"),
            O::S(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray",
                b"\x00",
            ),
            O::S(
                "/Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /Inner 11 0 R >> >>",
                b"/Inner Do",
            ),
            O::S(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1 1] /XStep 1 /YStep 1 \
                 /Resources << >>",
                b"0 0 1 1 re f",
            ),
            O::S("", b"1 0 0 0 1 1 d1 0 0 1 1 re f"),
            O::D(
                "<< /Type /Annot /Subtype /Widget /Rect [0 0 1 1] \
                 /AP << /N << /On 12 0 R /Off 12 0 R >> /D 13 0 R >> >>",
            ),
            O::S(
                "/Subtype /Form /BBox [0 0 1 1] /Group << /S /Transparency >>",
                b"0 g",
            ),
            O::S("/Subtype /Form /BBox [0 0 1 1]", b"q Q"),
            O::S("/Subtype /Form /BBox [0 0 1 1]", b"0 g"),
            O::S("/Subtype /Form /BBox [0 0 1 1]", b"1 g"),
        ],
    );
    let found = streams(&bytes);
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    let mut contexts: Vec<(ContentContext, u32)> = facts(&found)
        .into_iter()
        .map(|f| (f.context, f.streams[0].num))
        .collect();
    contexts.sort();
    assert_eq!(
        contexts,
        vec![
            (ContentContext::Page { index: 0 }, 4),
            (ContentContext::Form, 6),
            (ContentContext::Form, 11),
            (ContentContext::TilingPattern, 7),
            (ContentContext::Type3Glyph, 8),
            (ContentContext::Appearance, 12),
            (ContentContext::Appearance, 13),
            (ContentContext::SoftMaskGroup, 10),
        ]
    );
}

#[test]
fn undefined_operators_are_reported_with_their_section() {
    let found = undefined(&page(b"q foo Q BX 1 bar BX baz EX qux EX zap Do"));
    assert!(found.completeness.is_complete());
    let found: Vec<(Vec<u8>, bool)> = facts(&found)
        .into_iter()
        .map(|f| (f.operator, f.in_compatibility_section))
        .collect();
    assert_eq!(
        found,
        vec![
            (b"foo".to_vec(), false),
            (b"bar".to_vec(), true),
            (b"baz".to_vec(), true),
            (b"qux".to_vec(), true),
            (b"zap".to_vec(), false),
        ]
    );
    let none = undefined(&page(b"q 1 0 0 1 0 0 cm /F 12 Tf (a) ' 1 2 (b) \" Q"));
    assert!(none.completeness.is_complete());
    assert!(none.observations.is_empty());
}

#[test]
fn undefined_operators_count_only_in_content_that_is_run() {
    // Form 5 is painted; form 6 is in the page's resources but nothing
    // paints it (TN0010 A010), and form 7 is only in form 6's resources.
    let bytes = file(
        "/Contents 4 0 R /Resources << /XObject << /X0 5 0 R /X1 6 0 R >> >>",
        &[
            O::S("", b"q /X0 Do Q"),
            O::S("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b"used"),
            O::S(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources << /XObject << /X 7 0 R >> >>",
                b"unused /X Do",
            ),
            O::S("/Type /XObject /Subtype /Form /BBox [0 0 1 1]", b"nested"),
        ],
    );
    let found = undefined(&bytes);
    assert!(found.completeness.is_complete());
    let operators: Vec<Vec<u8>> = facts(&found).into_iter().map(|f| f.operator).collect();
    assert_eq!(operators, vec![b"used".to_vec()]);
}

#[test]
fn inline_images_are_read_and_skipped_by_length() {
    // The data contains "EI" and "Q": it is skipped by its computed
    // length, never searched.
    let bytes = page(b"q BI /W 2 /H 1 /BPC 8 /CS /G /I true ID EI EI Q");
    let found = inline(&bytes);
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    assert_eq!(
        facts(&found),
        vec![InlineImageFact {
            filters: InlineFilters::Names(Vec::new()),
            interpolate: InlineFlag::Value(true),
        }]
    );
    let fact = only(&bytes);
    assert_eq!((fact.operations, fact.open_at_end), (3, 0));

    let found = inline(&page(
        b"BI /W 2 /H 1 /BPC 8 /CS /RGB /F [/AHx] ID 00ff00ff0000> EI",
    ));
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    assert_eq!(
        facts(&found)[0],
        InlineImageFact {
            filters: InlineFilters::Names(vec![b"AHx".to_vec()]),
            interpolate: InlineFlag::Absent,
        }
    );

    let found = inline(&page(
        b"BI /W 1 /H 1 /BPC 8 /CS /G /I 1 /F /A85 /Filter /AHx ID z~> EI",
    ));
    assert_eq!(
        facts(&found)[0],
        InlineImageFact {
            filters: InlineFilters::Malformed,
            interpolate: InlineFlag::Malformed,
        }
    );
}

#[test]
fn inline_colour_space_is_looked_up_in_the_resources() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << /CS0 [/ICCBased 5 0 R] >> >>",
        &[
            O::S("", b"BI /W 2 /H 1 /BPC 8 /CS /CS0 ID abcdef EI q Q"),
            O::S("/N 3", b"profile"),
        ],
    );
    let fact = only(&bytes);
    assert_eq!(fact.max_nesting, 1);

    // Without the resource the data end is unknown.
    let found = streams(&page(b"BI /W 2 /H 1 /BPC 8 /CS /CS0 ID abcdef EI q Q"));
    assert!(!found.completeness.is_complete());
}

#[test]
fn lzw_inline_data_ends_at_its_end_of_data_code() {
    let bytes =
        page(b"BI /W 2 /H 1 /BPC 8 /CS /G /F /LZW ID \x80\x0b\x60\x50\x22\x0c\x0c\x85\x01 EI");
    let found = inline(&bytes);
    assert!(found.completeness.is_complete());
    assert_eq!(
        facts(&found)[0].filters,
        InlineFilters::Names(vec![b"LZW".to_vec()])
    );
}

#[test]
fn unsupported_inline_filters_still_give_the_header() {
    let bytes = page(b"BI /W 2 /H 1 /BPC 1 /IM true /F /CCF ID \x00\x10 EI");
    let found = inline(&bytes);
    assert_eq!(
        found.completeness,
        strictpdf_core::Completeness::Incomplete(IncompleteReason::Unsupported {
            feature: "inline image filter whose data end cannot be established"
        })
    );
    assert_eq!(
        facts(&found)[0].filters,
        InlineFilters::Names(vec![b"CCF".to_vec()])
    );
}

#[test]
fn malformed_content_is_incomplete() {
    let found = streams(&page(b"q [1 2"));
    assert!(found.observations.is_empty());
    assert!(matches!(
        found.completeness,
        strictpdf_core::Completeness::Incomplete(IncompleteReason::Malformed { .. })
    ));
}

#[test]
fn no_pages_means_no_content() {
    let bytes = test_pdf::simple("", &[], "").bytes;
    let found = streams(&bytes);
    assert!(found.completeness.is_complete());
    assert!(found.observations.is_empty());
}

#[test]
fn budget_exhaustion_is_incomplete() {
    let content = "q Q ".repeat(1000);
    let bytes = page(content.as_bytes());
    let mut budget = WorkBudget::new(Limits::default().with_work(200));
    let set = collect_with(
        &bytes,
        EvidenceRequest::of(FactKind::ContentStreams),
        &mut budget,
    );
    let found = set.content_streams.unwrap();
    assert!(matches!(
        found.completeness,
        strictpdf_core::Completeness::Incomplete(IncompleteReason::BudgetExhausted { .. })
    ));
}

#[test]
fn af_marked_content_points_are_reported() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /Properties << /Files [5 0 R] /Other << >> >> >>",
        &[
            O::S(
                "",
                b"/AF /Files DP /AF /Other DP /AF /Missing DP /AF <<>> DP /AF MP /X /Files DP \
                  /AF /Files BDC EMC",
            ),
            O::D("<< /Type /Filespec /F (a) /UF (a) /AFRelationship /Data >>"),
        ],
    );
    let marks = facts(
        &collect(&bytes, FactKind::AssociatedFileMarks)
            .associated_file_marks
            .unwrap(),
    );
    let summary: Vec<_> = marks
        .iter()
        .map(|m| {
            (
                String::from_utf8_lossy(&m.operator).into_owned(),
                m.property.clone(),
            )
        })
        .collect();
    let named = |name: &str, array| MarkProperty::Named {
        name: name.as_bytes().to_vec(),
        array,
    };
    // Only DP and MP with the AF tag; BDC is the permitted form.
    assert_eq!(
        summary,
        vec![
            ("DP".to_owned(), named("Files", Some(true))),
            ("DP".to_owned(), named("Other", Some(false))),
            ("DP".to_owned(), named("Missing", None)),
            ("DP".to_owned(), MarkProperty::Inline),
            ("MP".to_owned(), MarkProperty::None),
        ]
    );
}
