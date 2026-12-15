//! Stream access tests. Behaviours ported from the 0.8 reference's
//! `stream_evidence_tests` (raw and identity access, generic Flate
//! decoding, unsupported and malformed declarations, limits).

use std::io::Write;
use std::sync::Arc;

use strictpdf_core::{BudgetKind, ByteSpan, IncompleteReason, Limits, ObjRef, WorkBudget};
use strictpdf_parser::{Inventory, StructureLimits, build_inventory};
use test_pdf::{E, Pdf, last_xref_offset, zero};

use crate::{
    Decoded, Document, FilterChain, OpenOptions, Resolution, ResolvedObject, RevisionPolicy,
};

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// A file whose object 3 is a stream with dictionary `dict` (without
/// `/Length`) and data `data`, plus `extra` objects from 4 on.
fn with_stream(dict: &str, data: &[u8], extra: &[&str], trailer: &str) -> Pdf {
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    entries.push((1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))));
    entries.push((
        2,
        E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
    ));
    entries.push((3, E::Used(pdf.stream_obj(3, dict, data))));
    for (i, body) in extra.iter().enumerate() {
        let number = 4 + u32::try_from(i).unwrap();
        entries.push((number, E::Used(pdf.obj(number, body))));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R {trailer}"));
    pdf
}

fn inventory(pdf: &Pdf) -> Inventory {
    build_inventory(
        &pdf.bytes,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap()
}

fn open<'a>(pdf: &'a Pdf, inventory: &'a Inventory) -> Document<'a> {
    Document::open(
        &pdf.bytes,
        inventory,
        RevisionPolicy::Latest,
        OpenOptions::default(),
    )
    .unwrap()
}

fn object(doc: &Document<'_>, num: u32) -> Arc<ResolvedObject> {
    match doc.resolve(ObjRef::new(num, 0), &mut WorkBudget::unlimited()) {
        Resolution::Object(object) => object,
        other => panic!("{other:?}"),
    }
}

/// Decodes object 3 of `pdf` with `budget`.
fn decode_with(pdf: &Pdf, budget: &mut WorkBudget) -> Result<Vec<u8>, String> {
    let inv = inventory(pdf);
    let doc = open(pdf, &inv);
    let access = doc.stream(&object(&doc, 3), budget).unwrap();
    match doc.decode(&access, budget) {
        Decoded::Data(data) => Ok(data.bytes.into_owned()),
        other => Err(format!("{other:?}")),
    }
}

fn decode(pdf: &Pdf) -> Result<Vec<u8>, String> {
    decode_with(pdf, &mut WorkBudget::unlimited())
}

#[test]
fn unfiltered_streams_are_borrowed_with_exact_spans() {
    let pdf = with_stream("", b"BT ET", &[], "");
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let access = doc.stream(&object(&doc, 3), &mut budget).unwrap();
    assert_eq!(access.filters, FilterChain::Declared(Vec::new()));
    assert_eq!(doc.raw(&access), b"BT ET");
    let Decoded::Data(data) = doc.decode(&access, &mut budget) else {
        panic!("unfiltered data did not decode");
    };
    assert!(!data.is_filtered());
    assert_eq!(&*data.bytes, b"BT ET");
    assert_eq!(budget.retained().used(), 0);
    let at = data.provenance_of(ByteSpan { start: 3, end: 5 });
    assert_eq!(at.span, Some(access.data));
    assert_eq!(at.decoded.unwrap().span, ByteSpan { start: 3, end: 5 });
    assert_eq!(at.decoded.unwrap().stream, ObjRef::new(3, 0));
    // Not a stream: no stream access.
    assert!(doc.stream(&object(&doc, 1), &mut budget).is_none());
}

#[test]
fn flate_streams_decode_and_are_charged() {
    let pdf = with_stream("/Filter /FlateDecode", &zlib(b"hello world"), &[], "");
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let access = doc.stream(&object(&doc, 3), &mut budget).unwrap();
    let before = budget.remaining(BudgetKind::Work);
    let Decoded::Data(data) = doc.decode(&access, &mut budget) else {
        panic!("flate did not decode");
    };
    assert!(data.is_filtered());
    assert_eq!(&*data.bytes, b"hello world");
    // The work done, not a reservation for the 16 MiB stream limit: the
    // encoded bytes and 11 inflated bytes (no predictor: they are the output).
    let encoded = len_of(&zlib(b"hello world"));
    assert_eq!(before - budget.remaining(BudgetKind::Work), encoded + 11);
    assert_eq!(budget.retained().used(), 11);
    assert_eq!(budget.remaining(BudgetKind::DecodedBytes), u64::MAX - 11);
    drop(data);
    assert_eq!(budget.retained().used(), 0);

    // Single-element arrays, and a PNG Up predictor.
    let rows = [2u8, 1, 2, 3, 2, 1, 1, 1];
    let pdf = with_stream(
        "/Filter [/FlateDecode] /DecodeParms [<< /Predictor 12 /Columns 3 >>]",
        &zlib(&rows),
        &[],
        "",
    );
    assert_eq!(decode(&pdf).unwrap(), [1, 2, 3, 2, 3, 4]);
}

#[test]
fn indirect_filter_names_and_parameters_are_read_through() {
    let pdf = with_stream(
        "/Filter 4 0 R /DecodeParms 5 0 R",
        &zlib(&[0, 7]),
        &["/FlateDecode", "<< /Predictor 10 /Columns 1 >>"],
        "",
    );
    assert_eq!(decode(&pdf).unwrap(), [7]);
    // Values inside the parameters must be direct.
    let pdf = with_stream(
        "/Filter /FlateDecode /DecodeParms << /Predictor 4 0 R >>",
        &zlib(b"x"),
        &["12"],
        "",
    );
    assert!(
        decode(&pdf)
            .unwrap_err()
            .contains("indirect decode parameter")
    );
}

#[test]
fn decodes_chains_of_the_general_filters() {
    let hex = |data: &[u8]| {
        let mut out: Vec<u8> = data
            .iter()
            .flat_map(|b| format!("{b:02X}").into_bytes())
            .collect();
        out.push(b'>');
        out
    };
    assert_eq!(
        decode(&with_stream(
            "/Filter /ASCIIHexDecode",
            b"48 69>\n",
            &[],
            ""
        ))
        .unwrap(),
        b"Hi"
    );
    assert_eq!(
        decode(&with_stream("/Filter /ASCII85Decode", b"9jqo^~>", &[], "")).unwrap(),
        b"Man "
    );
    assert_eq!(
        decode(&with_stream(
            "/Filter /RunLengthDecode",
            &[1, b'o', b'k', 253, b'!', 128],
            &[],
            ""
        ))
        .unwrap(),
        b"ok!!!!"
    );
    // ISO 32000-1 §7.4.4.2 example, EarlyChange 1 by default.
    let lzw = [0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01];
    assert_eq!(
        decode(&with_stream("/Filter /LZWDecode", &lzw, &[], "")).unwrap(),
        [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]
    );
    assert_eq!(
        decode(&with_stream(
            "/Filter /LZWDecode /DecodeParms << /EarlyChange 1 >>",
            &lzw,
            &[],
            ""
        ))
        .unwrap()
        .len(),
        10
    );
    // A chain: ASCIIHex over Flate with a PNG predictor.
    let rows = zlib(&[2, 1, 2, 3, 2, 0, 0, 0]);
    let pdf = with_stream("/Filter [/AHx /Fl]", &hex(&rows), &[], "");
    assert!(decode(&pdf).unwrap_err().contains("AHx filter"));
    let pdf = with_stream(
        "/Filter [/ASCIIHexDecode /FlateDecode] /DecodeParms [null << /Predictor 12 /Columns 3 >>]",
        &hex(&rows),
        &[],
        "",
    );
    assert_eq!(decode(&pdf).unwrap(), [1, 2, 3, 1, 2, 3]);
    // Invalid data in any stage is invalid, not unsupported.
    for (dict, data) in [
        ("/Filter /ASCIIHexDecode", &b"4G>"[..]),
        ("/Filter [/ASCII85Decode /FlateDecode]", b"9jqo^~>"),
        ("/Filter /RunLengthDecode", &[5, b'a']),
        ("/Filter /LZWDecode /DecodeParms << /EarlyChange 2 >>", &lzw),
    ] {
        let error = decode(&with_stream(dict, data, &[], "")).unwrap_err();
        assert!(error.starts_with("Invalid"), "{dict}: {error}");
    }
}

#[test]
fn chains_charge_the_work_of_every_stage() {
    let data = vec![b'z'; 4000];
    let hex: Vec<u8> = zlib(&data)
        .iter()
        .flat_map(|b| format!("{b:02x}").into_bytes())
        .chain(*b">")
        .collect();
    let pdf = with_stream("/Filter [/ASCIIHexDecode /FlateDecode]", &hex, &[], "");
    let mut budget = WorkBudget::unlimited();
    let before = budget.remaining(BudgetKind::Work);
    assert_eq!(decode_with(&pdf, &mut budget).unwrap(), data);
    let spent = before - budget.remaining(BudgetKind::Work);
    let zipped = u64::try_from(zlib(&data).len()).unwrap();
    let hex_len = u64::try_from(hex.len()).unwrap();
    // Reading the dictionary costs a little; the stages cost hex in plus
    // the zlib bytes out, then the zlib bytes in plus 4000 out.
    let stages = hex_len + zipped + zipped + 4000;
    assert!(
        spent >= stages && spent < stages + 1000,
        "{spent} vs {stages}"
    );
}

#[test]
fn unsupported_filters_keep_raw_bytes_available() {
    for dict in [
        "/Filter /DCTDecode",
        "/Filter [/ASCII85Decode /DCTDecode]",
        "/Filter /AHx",
        "/Filter /FlateDecode /DecodeParms << /EarlyChange 1 >>",
        "/Filter /LZWDecode /DecodeParms << /Foo 1 >>",
    ] {
        let pdf = with_stream(dict, b"raw", &[], "");
        let inv = inventory(&pdf);
        let doc = open(&pdf, &inv);
        let mut budget = WorkBudget::unlimited();
        let access = doc.stream(&object(&doc, 3), &mut budget).unwrap();
        assert!(
            matches!(
                doc.decode(&access, &mut budget),
                Decoded::Unsupported { .. }
            ),
            "{dict}"
        );
        assert_eq!(doc.raw(&access), b"raw");
    }
    // Dimensions without a predictor cannot change the data: decoded, and
    // the declaration stays visible.
    let pdf = with_stream(
        "/Filter /FlateDecode /DecodeParms << /Columns 5 >>",
        &zlib(b"abc"),
        &[],
        "",
    );
    assert_eq!(decode(&pdf).unwrap(), b"abc");
    // A null filter is no filter.
    assert_eq!(
        decode(&with_stream("/Filter null", b"raw", &[], "")).unwrap(),
        b"raw"
    );
}

#[test]
fn malformed_declarations_are_invalid_and_never_decoded() {
    for (dict, detail) in [
        ("/Filter 5", "name or an array"),
        ("/Filter [5]", "must be a name"),
        ("/DecodeParms << >>", "without a filter"),
        (
            "/Filter [/FlateDecode] /DecodeParms [null null]",
            "differ in length",
        ),
        (
            "/Filter /FlateDecode /DecodeParms [<< >>]",
            "parameter dictionary",
        ),
        (
            "/Filter [/FlateDecode] /DecodeParms << >>",
            "parameter array",
        ),
        (
            "/Filter /FlateDecode /DecodeParms 5",
            "must be a dictionary",
        ),
        ("/Filter /FlateDecode /Filter /FlateDecode", "duplicate"),
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 3 >>",
            "predictor",
        ),
    ] {
        let pdf = with_stream(dict, &zlib(b"x"), &[], "");
        let error = decode(&pdf).unwrap_err();
        assert!(error.starts_with("Invalid"), "{dict}: {error}");
        assert!(error.contains(detail), "{dict}: {error}");
    }
}

#[test]
fn corrupt_or_trailing_flate_data_is_invalid() {
    let mut data = zlib(b"hello");
    let last = data.len() - 1;
    data[last] ^= 0xff;
    assert!(
        decode(&with_stream("/Filter /FlateDecode", &data, &[], ""))
            .unwrap_err()
            .starts_with("Invalid")
    );
    let mut data = zlib(b"hello");
    data.extend_from_slice(b"junk");
    assert!(
        decode(&with_stream("/Filter /FlateDecode", &data, &[], ""))
            .unwrap_err()
            .starts_with("Invalid")
    );
}

#[test]
fn decoding_limits_are_incomplete_not_invalid() {
    let pdf = with_stream("/Filter /FlateDecode", &zlib(&[b'a'; 1000]), &[], "");
    let mut small = WorkBudget::new(Limits::unlimited().with_decoded_bytes(999));
    assert_eq!(
        decode_with(&pdf, &mut small).unwrap_err(),
        format!(
            "{:?}",
            Decoded::Incomplete(IncompleteReason::BudgetExhausted {
                resource: BudgetKind::DecodedBytes
            })
        )
    );
    let mut exact = WorkBudget::new(Limits::unlimited().with_decoded_bytes(1000));
    assert_eq!(decode_with(&pdf, &mut exact).unwrap().len(), 1000);
    let mut no_retain = WorkBudget::new(Limits::unlimited().with_retained_bytes(10));
    assert!(
        decode_with(&pdf, &mut no_retain)
            .unwrap_err()
            .contains("RetainedBytes")
    );
}

fn len_of(data: &[u8]) -> u64 {
    u64::try_from(data.len()).unwrap()
}

#[test]
fn the_work_budget_caps_decoding_exactly() {
    let encoded = zlib(&[b'a'; 1000]);
    let pdf = with_stream("/Filter /FlateDecode", &encoded, &[], "");
    let needed = len_of(&encoded) + 1000;
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let access = doc
        .stream(&object(&doc, 3), &mut WorkBudget::unlimited())
        .unwrap();
    let mut short = WorkBudget::new(Limits::unlimited().with_work(needed - 1));
    assert!(matches!(
        doc.decode(&access, &mut short),
        Decoded::Incomplete(IncompleteReason::BudgetExhausted {
            resource: BudgetKind::Work
        })
    ));
    let mut exact = WorkBudget::new(Limits::unlimited().with_work(needed));
    assert!(matches!(doc.decode(&access, &mut exact), Decoded::Data(_)));
    assert_eq!(exact.remaining(BudgetKind::Work), 0);
}

/// Each decode used to reserve its worst case (input plus twice the 16 MiB
/// stream limit) from the default 256 Mi work budget, so a file stopped
/// decoding at its eighth Flate stream (the 40k-object Isartor file
/// `isartor-6-1-12-t01-fail-a.pdf`). DESIGN_RATIONALE §2.3.
#[test]
fn many_flate_streams_fit_the_default_budget() {
    let encoded = zlib(&[b'a'; 1000]);
    let pdf = with_stream("/Filter /FlateDecode", &encoded, &[], "");
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::new(Limits::default());
    let access = doc.stream(&object(&doc, 3), &mut budget).unwrap();
    let before = budget.remaining(BudgetKind::Work);
    for _ in 0..1000 {
        assert!(matches!(doc.decode(&access, &mut budget), Decoded::Data(_)));
    }
    let used = before - budget.remaining(BudgetKind::Work);
    assert_eq!(used, 1000 * (len_of(&encoded) + 1000));
}

#[test]
fn encrypted_documents_do_not_expose_decoded_data() {
    let pdf = with_stream(
        "/Filter /FlateDecode",
        &zlib(b"x"),
        &["<< >>"],
        "/Encrypt 4 0 R",
    );
    assert!(decode(&pdf).unwrap_err().contains("encrypted"));
}

#[test]
fn stream_objects_follow_the_selected_revision() {
    let mut pdf = with_stream("", b"data", &[], "");
    let prev = last_xref_offset(&pdf);
    let at = pdf.stream_obj(4, "", b"new");
    pdf.classic(
        &[(3, E::Free(0, 1)), (4, E::Used(at))],
        &format!("/Size 5 /Root 1 0 R /Prev {prev}"),
    );
    let inv = inventory(&pdf);
    let latest = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    assert_eq!(
        latest.stream_objects(&mut budget).unwrap(),
        [ObjRef::new(4, 0)]
    );
    let first = Document::open(
        &pdf.bytes,
        &inv,
        RevisionPolicy::Exact(strictpdf_core::RevisionId(0)),
        OpenOptions::default(),
    )
    .unwrap();
    assert_eq!(
        first.stream_objects(&mut budget).unwrap(),
        [ObjRef::new(3, 0)]
    );
}

#[test]
fn external_stream_data_is_not_decoded() {
    let pdf = with_stream("/F (data.txt)", b"", &[], "");
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let mut budget = WorkBudget::unlimited();
    let access = doc.stream(&object(&doc, 3), &mut budget).unwrap();
    assert!(matches!(
        doc.decode(&access, &mut budget),
        Decoded::Unsupported { feature } if feature.contains("external")
    ));
}

#[test]
fn physical_objects_are_read_without_the_xref() {
    // Object 3 is replaced by the update; the original is still readable.
    let mut pdf = with_stream("", b"old", &[], "");
    let prev = last_xref_offset(&pdf);
    let at = pdf.stream_obj(3, "", b"new");
    pdf.classic(
        &[(3, E::Used(at))],
        &format!("/Size 4 /Root 1 0 R /Prev {prev}"),
    );
    let inv = inventory(&pdf);
    let doc = open(&pdf, &inv);
    let original = inv
        .objects
        .iter()
        .find(|o| o.id.num == 3 && o.revision == 0)
        .unwrap();
    let read = doc
        .read_physical(original, &mut WorkBudget::unlimited())
        .unwrap();
    assert_eq!(
        read.stream.as_ref().unwrap().data.slice(&pdf.bytes),
        Some(&b"old"[..])
    );
    assert_eq!(read.origin.entry_revision, strictpdf_core::RevisionId(0));
    assert_eq!(read.origin.selected, strictpdf_core::RevisionId(1));
}
