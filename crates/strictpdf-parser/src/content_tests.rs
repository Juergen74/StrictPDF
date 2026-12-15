//! Content tokenizer tests. Cases ported from the 0.8 reference's
//! `content_tests`, plus inline images read past their data.

use strictpdf_core::{BudgetKind, Limits, WorkBudget};

use crate::content::{
    ContentItem, ContentLimits, ContentParser, InlineDataError, InlineImageHeader, Operation,
    inline_data_length,
};
use crate::{SyntaxErrorKind as Kind, ValueKind};

fn items(source: &[u8]) -> Result<Vec<ContentItem>, crate::SyntaxError> {
    let mut parser = ContentParser::new(source, ContentLimits::default())?;
    let mut items = Vec::new();
    while let Some(item) = parser.next_item()? {
        if let ContentItem::InlineImage(header) = &item {
            let data = &source[header.data_start..];
            let length = inline_data_length(
                header,
                data,
                &|_| None,
                1 << 20,
                &mut WorkBudget::unlimited(),
            )
            .map_err(|_| crate::SyntaxError::new(Kind::UnsupportedSyntax, 0, "test"))?;
            parser.end_inline_image(header.data_start + length)?;
        }
        items.push(item);
    }
    Ok(items)
}

fn operations(source: &[u8]) -> Vec<Operation> {
    items(source)
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            ContentItem::Operation(op) => Some(op),
            ContentItem::InlineImage(_) => None,
        })
        .collect()
}

fn operators(source: &[u8]) -> Vec<Vec<u8>> {
    operations(source).into_iter().map(|o| o.operator).collect()
}

#[test]
fn operands_keep_order_and_operators_keep_source_spans() {
    let source = b"q 1 0 0 1 12 13 cm /F1 12 Tf (hello) Tj Q";
    let ops = operations(source);
    assert_eq!(operators(source), [&b"q"[..], b"cm", b"Tf", b"Tj", b"Q"]);
    assert_eq!(ops[1].operands.len(), 6);
    assert!(matches!(&ops[2].operands[0].kind, ValueKind::Name(n) if n == b"F1"));
    assert!(matches!(&ops[3].operands[0].kind, ValueKind::String(s) if s.bytes == b"hello"));
    let cm = &ops[1];
    assert_eq!(&source[cm.span.start..cm.span.end], b"1 0 0 1 12 13 cm");
    assert_eq!(&source[cm.operator_span.start..cm.operator_span.end], b"cm");
}

#[test]
fn compound_operands_and_escaped_names_use_shared_syntax() {
    let ops = operations(b"/A#20B [1 (two) true null] << /K /V >> op");
    assert_eq!(ops[0].operands.len(), 3);
    assert!(matches!(&ops[0].operands[0].kind, ValueKind::Name(n) if n == b"A B"));
    assert!(matches!(&ops[0].operands[2].kind, ValueKind::Dictionary(_)));
}

#[test]
fn unknown_operators_are_kept_and_references_are_not_read() {
    assert_eq!(operators(b"q 1 mystery Q"), [&b"q"[..], b"mystery", b"Q"]);
    // No indirect references in content: `1 0 R` is two numbers and an
    // operator named R.
    let ops = operations(b"1 0 R");
    assert_eq!(ops[0].operator, b"R");
    assert_eq!(ops[0].operands.len(), 2);
}

#[test]
fn malformed_and_trailing_operands_are_errors() {
    for source in [
        &b"(unterminated Tj"[..],
        b"1 2",
        b"[1 2 Tj",
        b"q 1 BI /W 1 ID x EI",
    ] {
        assert!(items(source).is_err(), "{source:?}");
    }
}

#[test]
fn inline_images_stop_the_tokenizer_until_their_end_is_given() {
    let source = b"q BI /W 2 /H 1 /BPC 8 /CS /G ID xy EI Q";
    let mut parser = ContentParser::new(source, ContentLimits::default()).unwrap();
    assert!(matches!(
        parser.next_item(),
        Ok(Some(ContentItem::Operation(_)))
    ));
    let Ok(Some(ContentItem::InlineImage(header))) = parser.next_item() else {
        panic!("inline image expected");
    };
    assert_eq!(
        &source[header.span.start..header.span.end],
        b"BI /W 2 /H 1 /BPC 8 /CS /G ID"
    );
    assert_eq!(header.entries.entries.len(), 4);
    // Asking for more without the data end is refused.
    assert!(parser.next_item().is_err());
    let mut parser = ContentParser::new(source, ContentLimits::default()).unwrap();
    parser.next_item().unwrap();
    parser.next_item().unwrap();
    let ei = parser.end_inline_image(header.data_start + 2).unwrap();
    assert_eq!(&source[ei.start..ei.end], b"EI");
    assert!(
        matches!(parser.next_item(), Ok(Some(ContentItem::Operation(op))) if op.operator == b"Q")
    );
    assert!(matches!(parser.next_item(), Ok(None)));
}

#[test]
fn image_data_containing_ei_is_not_mistaken_for_the_end() {
    // Two data bytes that spell "EI": only the computed length decides.
    let source = b"BI /W 2 /H 1 /BPC 8 /CS /G ID EI EI Q";
    assert_eq!(operators(source), [b"Q".to_vec()]);
    // A wrong length that does not land on EI is an error, never a search.
    let mut parser = ContentParser::new(source, ContentLimits::default()).unwrap();
    let Ok(Some(ContentItem::InlineImage(header))) = parser.next_item() else {
        panic!("inline image expected");
    };
    assert!(parser.end_inline_image(header.data_start + 1).is_err());
}

fn header(source: &[u8]) -> InlineImageHeader {
    let mut parser = ContentParser::new(source, ContentLimits::default()).unwrap();
    match parser.next_item() {
        Ok(Some(ContentItem::InlineImage(header))) => header,
        other => panic!("{other:?}"),
    }
}

fn length(source: &[u8], lookup: &dyn Fn(&[u8]) -> Option<u32>) -> Result<usize, InlineDataError> {
    let header = header(source);
    inline_data_length(
        &header,
        &source[header.data_start..],
        lookup,
        1 << 20,
        &mut WorkBudget::unlimited(),
    )
}

#[test]
fn unfiltered_lengths_follow_dimensions_and_colour_components() {
    let none = |_: &[u8]| None;
    assert_eq!(length(b"BI /W 3 /H 2 /BPC 8 /CS /RGB ID ", &none), Ok(18));
    assert_eq!(length(b"BI /W 3 /H 2 /BPC 1 /CS /G ID ", &none), Ok(2));
    assert_eq!(length(b"BI /W 9 /H 2 /IM true ID ", &none), Ok(4));
    assert_eq!(length(b"BI /W 2 /H 2 /BPC 4 /CS /CMYK ID ", &none), Ok(8));
    assert_eq!(
        length(
            b"BI /W 2 /H 1 /BPC 8 /CS [/I /RGB 1 <000000FFFFFF>] ID ",
            &none
        ),
        Ok(2)
    );
    assert_eq!(
        length(b"BI /W 2 /H 1 /BPC 8 /CS /CS0 ID ", &|n| (n == b"CS0")
            .then_some(3)),
        Ok(6)
    );
    assert!(matches!(
        length(b"BI /W 2 /H 1 /BPC 8 /CS /CS0 ID ", &none),
        Err(InlineDataError::Unsupported(_))
    ));
    assert!(matches!(
        length(b"BI /H 1 /BPC 8 /CS /G ID ", &none),
        Err(InlineDataError::Invalid(_))
    ));
    assert!(matches!(
        length(b"BI /W 1 /Width 1 /H 1 /BPC 8 /CS /G ID ", &none),
        Err(InlineDataError::Invalid(_))
    ));
    assert!(matches!(
        length(b"BI /W 1 /H 1 /BPC 3 /CS /G ID ", &none),
        Err(InlineDataError::Invalid(_))
    ));
}

#[test]
fn filtered_lengths_end_at_the_filter_end() {
    let none = |_: &[u8]| None;
    assert_eq!(length(b"BI /W 9 /H 9 /F /AHx ID 0aFF> EI", &none), Ok(5));
    assert_eq!(
        length(b"BI /W 9 /H 9 /F [/A85 /Fl] ID 9jqo~> EI", &none),
        Ok(6)
    );
    let mut source = b"BI /W 1 /H 1 /F /Fl ID ".to_vec();
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut encoder, b"EI EI EI").unwrap();
    let zipped = encoder.finish().unwrap();
    source.extend_from_slice(&zipped);
    source.extend_from_slice(b"\nEI");
    assert_eq!(length(&source, &none), Ok(zipped.len()));
    assert!(matches!(
        length(b"BI /W 1 /H 1 /F /DCT ID x EI", &none),
        Err(InlineDataError::Invalid(_))
    ));
    assert!(matches!(
        length(b"BI /W 1 /H 1 /F /CCF ID x EI", &none),
        Err(InlineDataError::Unsupported(_))
    ));
    assert!(matches!(
        length(b"BI /W 1 /H 1 /F /AHx ID 0a EI", &none),
        Err(InlineDataError::Invalid(_))
    ));
}

#[test]
fn lzw_run_length_and_dct_lengths_end_at_their_end_markers() {
    let none = |_: &[u8]| None;
    // ISO 32000-1 §7.4.4.2 example; the end-of-data code is in the last byte.
    let lzw = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
    for header in [
        &b"BI /W 10 /H 1 /CS /G /BPC 8 /F /LZW ID "[..],
        b"BI /W 10 /H 1 /CS /G /BPC 8 /F [/LZW] /DP [<< /EarlyChange 1 >>] ID ",
        b"BI /W 10 /H 1 /CS /G /BPC 8 /F /LZWDecode /DecodeParms null ID ",
    ] {
        let mut source = header.to_vec();
        source.extend_from_slice(&lzw);
        source.extend_from_slice(b"\nEI");
        assert_eq!(length(&source, &none), Ok(lzw.len()), "{header:?}");
    }
    let mut source = b"BI /W 1 /H 1 /F /LZW /DP << /EarlyChange 3 >> ID ".to_vec();
    source.extend_from_slice(&lzw);
    assert!(matches!(
        length(&source, &none),
        Err(InlineDataError::Invalid(_))
    ));
    assert_eq!(
        length(b"BI /W 9 /H 1 /F /RL ID \x02EI \xFAx\x80 EI", &none),
        Ok(7)
    );
    assert!(matches!(
        length(b"BI /W 9 /H 1 /F /RL ID \x05EI", &none),
        Err(InlineDataError::Invalid(_))
    ));
    // JPEG: SOI, a segment holding "EI", SOS, entropy-coded data, EOI.
    let jpeg = b"\xFF\xD8\xFF\xE0\x00\x04EI\xFF\xDA\x00\x02 EI \xFF\x00\xFF\xD9";
    let mut source = b"BI /W 1 /H 1 /CS /G /BPC 8 /F /DCT ID ".to_vec();
    source.extend_from_slice(jpeg);
    source.extend_from_slice(b"\nEI");
    assert_eq!(length(&source, &none), Ok(jpeg.len()));
    // `ID` ended by CR LF: the LF before SOI belongs to the data.
    let mut source = b"BI /W 1 /H 1 /CS /G /BPC 8 /F /DCT ID\r\n".to_vec();
    source.extend_from_slice(jpeg);
    source.extend_from_slice(b"\r\nEI");
    assert_eq!(length(&source, &none), Ok(jpeg.len() + 1));
}

/// A highly compressible inline image: 4 MiB of zeros in a few KiB. Finding
/// its end inflates all of it, so that work is charged to the budget and
/// capped by it, not `length / 64` after the fact.
#[test]
fn inline_flate_is_charged_and_capped_by_the_work_budget() {
    let mut source = b"BI /W 2048 /H 2048 /CS /G /BPC 8 /F /Fl ID ".to_vec();
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::Write::write_all(&mut encoder, &vec![0u8; 4 << 20]).unwrap();
    let zipped = encoder.finish().unwrap();
    source.extend_from_slice(&zipped);
    source.extend_from_slice(b"\nEI");
    let header = header(&source);
    let data = &source[header.data_start..];
    let none = |_: &[u8]| None;
    let needed = u64::try_from(zipped.len() + (4 << 20)).unwrap();

    let mut exact = WorkBudget::new(Limits::unlimited().with_work(needed));
    assert_eq!(
        inline_data_length(&header, data, &none, 8 << 20, &mut exact),
        Ok(zipped.len())
    );
    assert_eq!(exact.remaining(BudgetKind::Work), 0);

    let mut short = WorkBudget::new(Limits::unlimited().with_work(needed - 1));
    assert_eq!(
        inline_data_length(&header, data, &none, 8 << 20, &mut short),
        Err(InlineDataError::BudgetExhausted)
    );
    // It stops at the budget instead of inflating the rest, and the work it
    // did spends what was left.
    let mut small = WorkBudget::new(Limits::unlimited().with_work(100_000));
    assert_eq!(
        inline_data_length(&header, data, &none, 8 << 20, &mut small),
        Err(InlineDataError::BudgetExhausted)
    );
    assert_eq!(small.remaining(BudgetKind::Work), 0);
}

#[test]
fn malformed_inline_headers_are_errors() {
    for source in [
        &b"BI /F /LZW"[..],
        b"BI 12 /LZW ID data",
        b"BI /F ID data",
        b"BI /W 1 IDdata",
    ] {
        assert!(items(source).is_err(), "{source:?}");
    }
}

#[test]
fn operand_limit_is_enforced() {
    let limits = ContentLimits {
        operands: 2,
        ..ContentLimits::default()
    };
    let mut parser = ContentParser::new(b"1 2 3 cm", limits).unwrap();
    let error = parser.next_item().unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
}
