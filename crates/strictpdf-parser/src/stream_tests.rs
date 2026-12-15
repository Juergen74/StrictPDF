//! Cross-reference stream and object stream tests, ported from the 0.8
//! reference (`xref_stream_tests.rs`, `object_stream_tests.rs`). The
//! reference asserted most cases through its whole-file inspector; here they
//! call the parsers directly.

use std::io::Write;

use strictpdf_core::{ObjRef, WorkBudget};

use crate::{
    EntryKind, ObjectParse, ObjectStream, StructureLimits, SyntaxError, SyntaxErrorKind as Kind,
    ValueKind, XrefStream, parse_companion_xref_stream, parse_indirect_object, parse_object_stream,
    parse_xref_stream,
};

// ---------------------------------------------------------------------------
// Cross-reference streams

/// Marks a row field that should hold the xref stream's own offset.
const SELF: u64 = u64::MAX;

fn rows_bytes(w: [usize; 3], rows: &[(u64, u64, u64)], offset: usize) -> Vec<u8> {
    let mut data = Vec::new();
    for row in rows {
        for (width, field) in w.into_iter().zip([row.0, row.1, row.2]) {
            let value = if field == SELF { offset as u64 } else { field };
            data.extend_from_slice(&value.to_be_bytes()[8 - width..]);
        }
    }
    data
}

fn xref_file(extra: &str, data: &[u8], offset_holder: usize) -> Vec<u8> {
    let _ = offset_holder;
    let mut pdf = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
    let offset = pdf.len();
    pdf.extend(
        format!(
            "2 0 obj\n<< /Type /XRef /Size 3 /Root 1 0 R {extra} /Length {} >>\nstream\n",
            data.len()
        )
        .as_bytes(),
    );
    pdf.extend(data);
    pdf.extend(format!("\nendstream\nendobj\nstartxref\n{offset}\n%%EOF\n").as_bytes());
    pdf
}

/// The xref stream object always starts at this offset in the fixtures.
const XREF_OFFSET: usize = 45;

fn fixture(w: [usize; 3], index: &str, extra: &str, rows: &[(u64, u64, u64)]) -> Vec<u8> {
    let data = rows_bytes(w, rows, XREF_OFFSET);
    let pdf = xref_file(
        &format!("/W [{} {} {}] {index} {extra}", w[0], w[1], w[2]),
        &data,
        XREF_OFFSET,
    );
    assert_eq!(&pdf[XREF_OFFSET..XREF_OFFSET + 7], b"2 0 obj");
    pdf
}

fn standard(extra: &str) -> Vec<u8> {
    fixture(
        [1, 4, 2],
        "",
        extra,
        &[(0, 0, 65535), (1, 9, 0), (1, SELF, 0)],
    )
}

fn replace(pdf: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let start = pdf.windows(from.len()).position(|v| v == from).unwrap();
    let mut result = pdf.to_vec();
    result.splice(start..start + from.len(), to.iter().copied());
    result
}

fn xref(pdf: &[u8]) -> Result<XrefStream, SyntaxError> {
    parse_xref_stream(
        pdf,
        XREF_OFFSET,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
}

fn xref_error(pdf: &[u8], kind: Kind, detail: &str) {
    let error = xref(pdf).unwrap_err();
    assert_eq!(error.kind, kind, "{error}");
    assert!(error.detail.contains(detail), "{error}");
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn unfiltered_stream_is_decoded_with_exact_row_spans() {
    let pdf = standard("");
    let parsed = xref(&pdf).unwrap();
    assert_eq!(parsed.size, 3);
    assert_eq!(parsed.widths, [1, 4, 2]);
    assert_eq!(parsed.index, vec![(0, 3)]);
    assert_eq!(parsed.root, Some(ObjRef::new(1, 0)));
    assert!(!parsed.filtered && !parsed.is_update());
    assert_eq!(parsed.object.id, ObjRef::new(2, 0));
    assert_eq!(parsed.entries.len(), 3);
    assert_eq!(parsed.entries[0].kind, EntryKind::Free { next: 0 });
    assert_eq!(parsed.entries[0].generation, 65535);
    assert_eq!(parsed.entries[1].kind, EntryKind::InUse { offset: 9 });
    assert_eq!(
        parsed.entries[2].kind,
        EntryKind::InUse {
            offset: XREF_OFFSET
        }
    );
    let data = parsed.object.stream.as_ref().unwrap().data;
    assert_eq!(data.len(), 21);
    for (i, entry) in parsed.entries.iter().enumerate() {
        assert_eq!(entry.span.start, data.start + i * 7);
        assert_eq!(entry.span.len(), 7);
    }
    assert!(parsed.dictionary().get(b"Root").unique().is_some());
}

#[test]
fn index_ranges_and_zero_width_defaults() {
    let pdf = fixture(
        [0, 4, 0],
        "/Index [1 1 2 1]",
        "",
        &[(1, 9, 0), (1, SELF, 0)],
    );
    let parsed = xref(&pdf).unwrap();
    assert_eq!(parsed.index, vec![(1, 1), (2, 1)]);
    assert_eq!(parsed.entries.len(), 2);
    assert!(
        parsed
            .entries
            .iter()
            .all(|e| e.generation == 0 && matches!(e.kind, EntryKind::InUse { .. }))
    );
    let pdf = replace(&standard(""), b"/W [1 4 2]", b"/W [1 4 +2] /Index [-0 3]");
    assert_eq!(xref(&pdf).unwrap().entries.len(), 3);
    // Ranges in file order, not sorted.
    let pdf = fixture(
        [1, 4, 2],
        "/Index [2 1 0 2]",
        "",
        &[(1, SELF, 0), (0, 0, 65535), (1, 9, 0)],
    );
    let parsed = xref(&pdf).unwrap();
    let numbers: Vec<u32> = parsed.entries.iter().map(|e| e.object).collect();
    assert_eq!(numbers, [2, 0, 1]);
    // A zero-width offset field makes every in-use entry point at 0.
    let pdf = fixture(
        [1, 0, 2],
        "/Index [0 1 2 1]",
        "",
        &[(0, 0, 65535), (1, 0, 0)],
    );
    xref_error(&pdf, Kind::InvalidXrefStreamIdentity, "self");
}

#[test]
fn dictionary_errors_are_explicit() {
    let pdf = standard("");
    for (from, to, kind, detail) in [
        (
            b"/Type /XRef".as_slice(),
            b"/Other /XRef".as_slice(),
            Kind::InvalidXrefStream,
            "missing",
        ),
        (
            b"/Type /XRef",
            b"/Type /Other",
            Kind::InvalidXrefStream,
            "must be",
        ),
        (b"/Size 3", b"/Other 3", Kind::InvalidSize, "missing"),
        (b"/Size 3", b"/Size -1", Kind::InvalidSize, "non-negative"),
        (b"/Size 3", b"/Size 0", Kind::InvalidSize, "positive"),
        (
            b"/Root 1 0 R",
            b"/Other 1 0 R",
            Kind::InvalidRoot,
            "missing",
        ),
        (
            b"/Root 1 0 R",
            b"/Root << >> ",
            Kind::InvalidRoot,
            "indirect",
        ),
        (
            b"/W [1 4 2]",
            b"/Other [1 4 2]",
            Kind::InvalidWidths,
            "missing",
        ),
        (b"/W [1 4 2]", b"/W 7", Kind::InvalidWidths, "array"),
        (b"/W [1 4 2]", b"/W [1 4]", Kind::InvalidWidths, "three"),
        (
            b"/W [1 4 2]",
            b"/W [-1 4 2]",
            Kind::InvalidWidths,
            "non-negative",
        ),
        (
            b"/W [1 4 2]",
            b"/W [9 4 2]",
            Kind::UnsupportedSyntax,
            "width",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /W [1 4 2]",
            Kind::DuplicateTrailerKey,
            "duplicate",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index [0]",
            Kind::InvalidIndex,
            "pairs",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index []",
            Kind::InvalidIndex,
            "pairs",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index 3",
            Kind::InvalidIndex,
            "array",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index [0 -1]",
            Kind::InvalidIndex,
            "non-negative",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index [0 2 1 2]",
            Kind::InvalidIndex,
            "overlapping",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index [0 4]",
            Kind::InvalidIndex,
            "out-of-range",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Index [18446744073709551615 2]",
            Kind::InvalidIndex,
            "out-of-range",
        ),
        (
            b"/W [1 4 2]",
            b"/W [1 4 2] /Prev -5",
            Kind::InvalidTrailer,
            "non-negative",
        ),
    ] {
        let changed = replace(&pdf, from, to);
        let error = xref(&changed).unwrap_err();
        assert_eq!(
            error.kind,
            kind,
            "{} -> {error}",
            String::from_utf8_lossy(to)
        );
        assert!(error.detail.contains(detail), "{error}");
    }
}

#[test]
fn empty_index_range_is_unsupported() {
    let pdf = fixture(
        [1, 4, 2],
        "/Index [0 3 1 0]",
        "",
        &[(0, 0, 65535), (1, 9, 0), (1, SELF, 0)],
    );
    // [1 0] overlaps nothing but is empty.
    let error = xref(&pdf).unwrap_err();
    assert!(
        matches!(error.kind, Kind::UnsupportedSyntax | Kind::InvalidIndex),
        "{error}"
    );
    let pdf = replace(&standard(""), b"/W [1 4 2]", b"/W [1 4 2] /Index [0 3 3 0]");
    let pdf = replace(&pdf, b"/Size 3", b"/Size 4");
    xref_error(&pdf, Kind::UnsupportedSyntax, "empty");
}

#[test]
fn unsupported_features_never_parse() {
    for (extra, detail) in [
        ("/Filter /LZWDecode", "filter"),
        ("/Filter /Fl", "filter"),
        ("/Filter [/FlateDecode /FlateDecode]", "pipelines"),
        (
            "/DecodeParms << /Predictor 12 >>",
            "parameters without a filter",
        ),
        ("/XRefStm 1", "hybrid"),
    ] {
        xref_error(&standard(extra), Kind::UnsupportedSyntax, detail);
    }
    let pdf = replace(&standard(""), b"/Length 21", b"/Length 1 0 R");
    xref_error(&pdf, Kind::UnsupportedSyntax, "indirect");
    // Encryption does not apply to xref streams; parsing is unaffected.
    assert_eq!(xref(&standard("/Encrypt 1 0 R")).unwrap().entries.len(), 3);
}

#[test]
fn companion_streams_may_omit_root() {
    let pdf = replace(&standard(""), b"/Root 1 0 R", b"           ");
    xref_error(&pdf, Kind::InvalidRoot, "missing");
    let parsed = parse_companion_xref_stream(
        &pdf,
        XREF_OFFSET,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap();
    assert_eq!(parsed.root, None);
    assert_eq!(parsed.entries.len(), 3);
    let pdf = replace(&standard(""), b"/Root 1 0 R", b"/Root 1    ");
    let error = parse_companion_xref_stream(
        &pdf,
        XREF_OFFSET,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap_err();
    assert_eq!(error.kind, Kind::InvalidRoot);
}

#[test]
fn prev_is_recorded() {
    let parsed = xref(&standard("/Prev 9")).unwrap();
    assert_eq!(parsed.prev, Some(9));
    assert!(parsed.is_update());
}

#[test]
fn absent_generation_field_gives_object_zero_its_65535() {
    // `/W [1 4 0]`: no generation field; object 0 is still the free-list
    // head with generation 65535, in-use entries get generation 0.
    let pdf = fixture([1, 4, 0], "", "", &[(0, 0, 0), (1, 9, 0), (1, SELF, 0)]);
    let parsed = xref(&pdf).unwrap();
    let generations: Vec<u16> = parsed.entries.iter().map(|e| e.generation).collect();
    assert_eq!(generations, [65535, 0, 0]);
}

#[test]
fn one_byte_generation_field_gives_object_zero_its_65535() {
    // `/W [1 4 1]` cannot hold 65535; object 0 written with 0 is the
    // free-list head with generation 65535. A two-byte field must say it.
    let pdf = fixture([1, 4, 1], "", "", &[(0, 0, 0), (1, 9, 0), (1, SELF, 0)]);
    let parsed = xref(&pdf).unwrap();
    let generations: Vec<u16> = parsed.entries.iter().map(|e| e.generation).collect();
    assert_eq!(generations, [65535, 0, 0]);
    let pdf = fixture([1, 4, 2], "", "", &[(0, 0, 0), (1, 9, 0), (1, SELF, 0)]);
    xref_error(&pdf, Kind::InvalidFreeEntry, "free entry");
}

#[test]
fn entry_lengths_types_and_self_identity() {
    let pdf = standard("");
    for (replacement, detail) in [
        (b"/W [1 4 3]".as_slice(), "truncated"),
        (b"/W [1 4 1]", "excess"),
    ] {
        xref_error(
            &replace(&pdf, b"/W [1 4 2]", replacement),
            Kind::InvalidXrefStreamLength,
            detail,
        );
    }
    let pdf = fixture([1, 4, 2], "", "", &[(0, 0, 65535), (3, 9, 0), (1, SELF, 0)]);
    xref_error(&pdf, Kind::UnsupportedSyntax, "type");
    let pdf = fixture([1, 4, 2], "", "", &[(0, 0, 65535), (1, 9, 0), (1, 9, 0)]);
    xref_error(&pdf, Kind::InvalidXrefStreamIdentity, "self");
    // No self entry at all is allowed (§7.5.8 does not ask for one); a
    // present one must be right.
    let pdf = fixture([1, 4, 2], "/Index [0 2]", "", &[(0, 0, 65535), (1, 9, 0)]);
    assert_eq!(xref(&pdf).unwrap().entries.len(), 2);
    let pdf = fixture([1, 4, 2], "", "", &[(0, 0, 65535), (1, 9, 0), (1, SELF, 1)]);
    xref_error(&pdf, Kind::InvalidXrefStreamIdentity, "self");
}

#[test]
fn malformed_entries_are_rejected() {
    for (rows, kind) in [
        (
            [(0, 3, 65535), (1, 9, 0), (1, SELF, 0)],
            Kind::InvalidFreeEntry,
        ),
        ([(0, 0, 0), (1, 9, 0), (1, SELF, 0)], Kind::InvalidFreeEntry),
        (
            [(1, 9, 0), (1, 9, 0), (1, SELF, 0)],
            Kind::InvalidInUseEntry,
        ),
        (
            [(0, 0, 65535), (1, 9, 65535), (1, SELF, 0)],
            Kind::InvalidInUseEntry,
        ),
        (
            [(0, 0, 65535), (1, 99999, 0), (1, SELF, 0)],
            Kind::InvalidObjectOffset,
        ),
        (
            [(0, 0, 65535), (2, 0, 0), (1, SELF, 0)],
            Kind::InvalidXrefEntry,
        ),
        (
            [(0, 0, 65535), (2, 3, 0), (1, SELF, 0)],
            Kind::InvalidXrefEntry,
        ),
        ([(2, 1, 0), (1, 9, 0), (1, SELF, 0)], Kind::InvalidXrefEntry),
    ] {
        let pdf = fixture([1, 4, 2], "", "", &rows);
        let error = xref(&pdf).unwrap_err();
        assert_eq!(error.kind, kind, "{rows:?}: {error}");
        let data_start = XREF_OFFSET
            + pdf[XREF_OFFSET..]
                .windows(7)
                .position(|w| w == b"stream\n")
                .unwrap()
            + 7;
        assert!(error.offset >= data_start, "{error}");
    }
}

#[test]
fn compressed_entries_are_preserved() {
    let pdf = fixture([1, 4, 2], "/Index [1 2]", "", &[(2, 1, 7), (1, SELF, 0)]);
    let parsed = xref(&pdf).unwrap();
    assert_eq!(
        parsed.entries[0].kind,
        EntryKind::Compressed {
            stream: 1,
            index: 7
        }
    );
    assert_eq!(parsed.entries[0].generation, 0);
}

#[test]
fn flate_with_png_predictor_decodes() {
    let rows = rows_bytes(
        [1, 4, 2],
        &[(0, 0, 65535), (1, 9, 0), (1, SELF, 0)],
        XREF_OFFSET,
    );
    // PNG Up predictor (tag 2) over 7-byte rows.
    let mut predicted = Vec::new();
    let mut previous = [0u8; 7];
    for row in rows.as_chunks::<7>().0 {
        predicted.push(2);
        for (i, byte) in row.iter().enumerate() {
            predicted.push(byte.wrapping_sub(previous[i]));
            previous[i] = *byte;
        }
    }
    let encoded = zlib(&predicted);
    for params in [
        "/DecodeParms << /Predictor 12 /Columns 7 >>",
        "/DecodeParms [<< /Predictor 12 /Columns 7 >>]",
    ] {
        let filter = if params.contains('[') {
            "/Filter [/FlateDecode]"
        } else {
            "/Filter /FlateDecode"
        };
        let pdf = xref_file(&format!("/W [1 4 2] {filter} {params}"), &encoded, 0);
        let parsed = xref(&pdf).unwrap();
        assert!(parsed.filtered);
        assert_eq!(parsed.entries[1].kind, EntryKind::InUse { offset: 9 });
        let data = parsed.object.stream.as_ref().unwrap().data;
        assert!(parsed.entries.iter().all(|e| e.span == data));
    }
    let plain = xref_file("/W [1 4 2] /Filter /FlateDecode", &zlib(&rows), 0);
    assert_eq!(xref(&plain).unwrap().entries.len(), 3);
}

#[test]
fn bad_filters_and_parameters_are_explicit() {
    let rows = rows_bytes(
        [1, 4, 2],
        &[(0, 0, 65535), (1, 9, 0), (1, SELF, 0)],
        XREF_OFFSET,
    );
    let encoded = zlib(&rows);
    for (extra, kind) in [
        ("/Filter 7", Kind::InvalidFilter),
        ("/Filter [7]", Kind::InvalidFilter),
        (
            "/Filter /FlateDecode /DecodeParms 7",
            Kind::InvalidDecodeParms,
        ),
        (
            "/Filter [/FlateDecode] /DecodeParms [<<>> <<>>]",
            Kind::InvalidDecodeParms,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 3 >>",
            Kind::InvalidDecodeParms,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Columns 7 >>",
            Kind::InvalidDecodeParms,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 0 >>",
            Kind::InvalidDecodeParms,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 2 /BitsPerComponent 4 >>",
            Kind::UnsupportedSyntax,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Early 1 >>",
            Kind::UnsupportedSyntax,
        ),
        (
            "/Filter /FlateDecode /DecodeParms << /Columns 7 /Columns 7 >>",
            Kind::DuplicateTrailerKey,
        ),
        // Rows are 7 bytes; a PNG predictor over 5 columns misaligns them.
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 5 >>",
            Kind::InvalidPredictor,
        ),
    ] {
        let pdf = xref_file(&format!("/W [1 4 2] {extra}"), &encoded, 0);
        let error = xref(&pdf).unwrap_err();
        assert_eq!(error.kind, kind, "{extra}: {error}");
    }
    let mut corrupt = encoded.clone();
    corrupt[0] = 0xff;
    let pdf = xref_file("/W [1 4 2] /Filter /FlateDecode", &corrupt, 0);
    assert_eq!(xref(&pdf).unwrap_err().kind, Kind::InvalidFlate);
}

#[test]
fn limits_are_resource_limits() {
    let pdf = standard("");
    let limits = StructureLimits {
        xref_entries: 2,
        ..StructureLimits::default()
    };
    let error =
        parse_xref_stream(&pdf, XREF_OFFSET, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    let limits = StructureLimits {
        xref_section_bytes: 20,
        ..StructureLimits::default()
    };
    let error =
        parse_xref_stream(&pdf, XREF_OFFSET, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    let limits = StructureLimits {
        object_number: 1,
        ..StructureLimits::default()
    };
    let error =
        parse_xref_stream(&pdf, XREF_OFFSET, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    let limits = StructureLimits {
        xref_subsections: 1,
        ..StructureLimits::default()
    };
    let changed = replace(&pdf, b"/W [1 4 2]", b"/W [1 4 2] /Index [0 1 1 2]");
    let error =
        parse_xref_stream(&changed, XREF_OFFSET, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    assert!(
        parse_xref_stream(
            &changed,
            XREF_OFFSET,
            StructureLimits::default(),
            &mut WorkBudget::unlimited()
        )
        .is_ok()
    );
}

#[test]
fn stream_boundaries_never_fall_back() {
    let pdf = standard("");
    for (to, kind) in [
        (b"/Length 20".as_slice(), Kind::StreamLength),
        (b"/Length 999999", Kind::StreamBoundary),
    ] {
        let error = xref(&replace(&pdf, b"/Length 21", to)).unwrap_err();
        assert_eq!(error.kind, kind, "{error}");
    }
    xref_error(
        &replace(&pdf, b"/Length 21", b"/Length 22"),
        Kind::InvalidXrefStreamLength,
        "excess",
    );
    let not_stream = b"%PDF-1.7\n1 0 obj\n<< /Type /XRef >>\nendobj\n";
    let error = parse_xref_stream(
        not_stream,
        9,
        StructureLimits::default(),
        &mut WorkBudget::unlimited(),
    )
    .unwrap_err();
    assert_eq!(error.kind, Kind::InvalidXrefStream);
}

#[test]
fn byte_mutations_never_panic() {
    let pdf = standard("");
    let compressed = xref_file(
        "/W [1 4 2] /Filter /FlateDecode",
        &zlib(&rows_bytes(
            [1, 4, 2],
            &[(0, 0, 65535), (1, 9, 0), (1, SELF, 0)],
            XREF_OFFSET,
        )),
        0,
    );
    for base in [pdf, compressed] {
        for i in XREF_OFFSET..base.len() {
            for byte in [0u8, b' ', b'/', b'0', b'9', 0xff] {
                let mut changed = base.clone();
                changed[i] = byte;
                let _ = xref(&changed);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Object streams

const OBJSTM_OFFSET: usize = 9;

fn objstm(
    header: &str,
    body: &[u8],
    extra: &str,
    n: &str,
    first: usize,
    compressed: bool,
) -> Vec<u8> {
    let mut data = header.as_bytes().to_vec();
    data.extend_from_slice(body);
    if compressed {
        data = zlib(&data);
    }
    let filter = if compressed {
        "/Filter /FlateDecode"
    } else {
        ""
    };
    let mut pdf = b"%PDF-1.7\n".to_vec();
    pdf.extend(
        format!(
            "2 0 obj\n<< /Type /ObjStm {n} /First {first} {extra} {filter} /Length {:>5} >>\nstream\n",
            data.len()
        )
        .as_bytes(),
    );
    pdf.extend(&data);
    pdf.extend(b"\nendstream\nendobj\n");
    pdf
}

fn read_objstm(pdf: &[u8]) -> Result<ObjectStream, SyntaxError> {
    let limits = StructureLimits::default();
    let ObjectParse::Complete(object) = parse_indirect_object(pdf, OBJSTM_OFFSET, limits)? else {
        panic!("fixture has a direct length");
    };
    parse_object_stream(pdf, &object, limits, &mut WorkBudget::unlimited())
}

fn objstm_error(pdf: &[u8], kind: Kind, detail: &str) -> SyntaxError {
    let error = read_objstm(pdf).unwrap_err();
    assert_eq!(error.kind, kind, "{error}");
    assert!(error.detail.contains(detail), "{error}");
    error
}

#[test]
fn valid_compressed_and_uncompressed_members() {
    let header = "4 0 5 8 6 16 ";
    let bodies = b"[1 /A]  (hello) << /K [2 true] >>";
    for compressed in [false, true] {
        let pdf = objstm(header, bodies, "", "/N 3", header.len(), compressed);
        let stream = read_objstm(&pdf).unwrap();
        assert_eq!(stream.container, ObjRef::new(2, 0));
        assert_eq!(stream.filtered, compressed);
        assert_eq!(stream.first, header.len());
        let numbers: Vec<u32> = stream.members.iter().map(|m| m.number).collect();
        assert_eq!(numbers, [4, 5, 6]);
        assert_eq!(stream.members[1].id(), ObjRef::new(5, 0));
        let first = &stream.members[0];
        assert_eq!(first.span.start, header.len());
        assert_eq!(first.span.end, header.len() + 8);
        assert_eq!(first.value_span.len(), 6);
        assert_eq!(stream.member(2).unwrap().number, 6);
        assert!(stream.member(3).is_none());
        let limits = StructureLimits::default().object;
        let value = stream.value(1, limits).unwrap();
        assert!(matches!(value.kind, ValueKind::String(ref s) if s.bytes == b"hello"));
        assert_eq!(value.span, stream.members[1].value_span);
        let value = stream.value(2, limits).unwrap();
        assert!(value.as_dictionary().is_some());
        assert!(stream.value(3, limits).is_err());
    }
}

#[test]
fn header_and_dictionary_failures() {
    for (header, body, extra, n, first, kind, detail) in [
        (
            "4 0 ",
            b"null".as_slice(),
            "",
            "",
            4,
            Kind::InvalidObjectStream,
            "missing",
        ),
        (
            "4 0 ",
            b"null",
            "",
            "/N -1",
            4,
            Kind::InvalidObjectStream,
            "non-negative",
        ),
        (
            "4 0 ",
            b"null",
            "",
            "/N /A",
            4,
            Kind::InvalidObjectStream,
            "integer",
        ),
        (
            "4 0 5 99 ",
            b"null true",
            "",
            "/N 2",
            9,
            Kind::InvalidObjectStream,
            "outside",
        ),
        (
            "4 ",
            b"null",
            "",
            "/N 1",
            2,
            Kind::InvalidObjectStream,
            "too few",
        ),
        (
            "4 0 4 2 ",
            b"1 2",
            "",
            "/N 2",
            8,
            Kind::InvalidObjectStream,
            "duplicate",
        ),
        (
            "0 0 ",
            b"1",
            "",
            "/N 1",
            4,
            Kind::InvalidObjectStream,
            "invalid or duplicate",
        ),
        (
            "4 0 5 0 ",
            b"12",
            "",
            "/N 2",
            8,
            Kind::InvalidObjectStream,
            "increase",
        ),
        (
            "4 1 ",
            b"null",
            "",
            "/N 1",
            4,
            Kind::InvalidObjectStream,
            "zero",
        ),
        (
            "4 0 ",
            b"null",
            "",
            "/N 1",
            99,
            Kind::InvalidObjectStream,
            "First",
        ),
        (
            "4 0 99 ",
            b"null",
            "",
            "/N 1",
            7,
            Kind::InvalidObjectStream,
            "extra",
        ),
        (
            "4 /A ",
            b"null",
            "",
            "/N 1",
            5,
            Kind::InvalidObjectStream,
            "integer pairs",
        ),
        (
            "4 -1 ",
            b"null",
            "",
            "/N 1",
            5,
            Kind::InvalidObjectStream,
            "non-negative",
        ),
        (
            "4 0 ",
            b"null",
            "/N 1",
            "/N 1",
            4,
            Kind::DuplicateTrailerKey,
            "duplicate",
        ),
    ] {
        let pdf = objstm(header, body, extra, n, first, false);
        let error = read_objstm(&pdf).unwrap_err();
        assert_eq!(error.kind, kind, "{header:?} {n}: {error}");
        assert!(error.detail.contains(detail), "{header:?}: {error}");
    }
}

#[test]
fn errors_in_decoded_data_carry_decoded_coordinates() {
    let pdf = objstm("4 0 99 ", b"null", "", "/N 1", 7, false);
    let error = objstm_error(&pdf, Kind::InvalidObjectStream, "extra");
    assert_eq!(error.offset, OBJSTM_OFFSET);
    let decoded = error.decoded.unwrap();
    assert_eq!(decoded.stream, ObjRef::new(2, 0));
    assert_eq!(decoded.span.start, 4);
    assert!(error.to_string().contains("decoded byte 4 of stream 2 0 R"));
}

#[test]
fn member_boundaries_and_contents() {
    for (header, body, kind, detail) in [
        ("4 0 ", b"".as_slice(), Kind::InvalidObjectStream, "outside"),
        ("4 0 ", b"[1", Kind::UnterminatedArray, ""),
        (
            "4 0 ",
            b"null true",
            Kind::InvalidCompressedObject,
            "exactly one",
        ),
        (
            "4 0 ",
            b"1 0 R",
            Kind::InvalidCompressedObject,
            "non-reference",
        ),
        (
            "4 0 ",
            b"<<>> stream",
            Kind::InvalidCompressedObject,
            "structural keyword",
        ),
        (
            "4 0 ",
            b"endobj",
            Kind::InvalidCompressedObject,
            "structural keyword",
        ),
        (
            "4 0 ",
            b" null",
            Kind::InvalidCompressedObject,
            "identify its value",
        ),
    ] {
        let pdf = objstm(header, body, "", "/N 1", header.len(), false);
        let error = read_objstm(&pdf).unwrap_err();
        assert_eq!(error.kind, kind, "{body:?}: {error}");
        assert!(error.detail.contains(detail), "{error}");
        assert!(error.decoded.is_some());
    }
}

#[test]
fn unsupported_features_and_limits() {
    let pdf = objstm("4 0 ", b"null", "/Extends 7 0 R", "/N 1", 4, false);
    assert_eq!(read_objstm(&pdf).unwrap().extends, Some(ObjRef::new(7, 0)));
    let pdf = objstm("4 0 ", b"null", "/Extends 7", "/N 1", 4, false);
    objstm_error(&pdf, Kind::InvalidObjectStream, "Extends");
    for (extra, detail) in [
        ("/Filter /LZWDecode", "filter"),
        ("/DecodeParms <<>>", "parameters"),
    ] {
        let pdf = objstm("4 0 ", b"null", extra, "/N 1", 4, false);
        objstm_error(&pdf, Kind::UnsupportedSyntax, detail);
    }
    let pdf = objstm("4 0 ", b"null", "", "/N 100001", 4, false);
    objstm_error(&pdf, Kind::ResourceLimit, "limit");
    let pdf = objstm("", b"null", "", "/N 0", 0, false);
    objstm_error(&pdf, Kind::UnsupportedSyntax, "empty");
    let pdf = objstm("", b"", "", "/N 0", 0, false);
    assert!(read_objstm(&pdf).unwrap().members.is_empty());
    let pdf = objstm("4294967296 0 ", b"null", "", "/N 1", 13, false);
    objstm_error(&pdf, Kind::ResourceLimit, "exceeds limit");
    let pdf = objstm("4 0 ", b"null", "", "/N 1", 4, false);
    let mut limits = StructureLimits {
        object_number: 3,
        ..StructureLimits::default()
    };
    let ObjectParse::Complete(object) = parse_indirect_object(&pdf, OBJSTM_OFFSET, limits).unwrap()
    else {
        panic!("direct length");
    };
    let error =
        parse_object_stream(&pdf, &object, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
    limits.object_number = 4;
    limits.stream_bytes = 7;
    let error =
        parse_object_stream(&pdf, &object, limits, &mut WorkBudget::unlimited()).unwrap_err();
    assert_eq!(error.kind, Kind::ResourceLimit);
}

#[test]
fn wrong_container_and_missing_first() {
    let pdf = objstm("4 0 ", b"null", "", "/N 1", 4, false);
    for (from, to, detail) in [
        (
            b"/First 4".as_slice(),
            b"/Other 4".as_slice(),
            "missing object stream First",
        ),
        (b"/First 4", b"/First/A", "integer"),
        (b"/Type /ObjStm", b"/Type /Other ", "/ObjStm"),
    ] {
        objstm_error(&replace(&pdf, from, to), Kind::InvalidObjectStream, detail);
    }
    let plain = b"%PDF-1.7\n2 0 obj\n<< /Type /ObjStm /N 0 /First 0 >>\nendobj\n";
    objstm_error(plain, Kind::InvalidObjectStream, "must be a stream");
}

#[test]
fn header_boundaries_and_comments_are_checked() {
    for (header, body, n, detail) in [
        ("4 0", b"null".as_slice(), "/N 1", "inside a token"),
        ("4 0 %comment", b"null", "/N 1", "comment crosses"),
        ("4 0 5 5 ", b"null%comment true", "/N 2", "comment crosses"),
    ] {
        let pdf = objstm(header, body, "", n, header.len(), false);
        let error = read_objstm(&pdf).unwrap_err();
        assert!(error.detail.contains(detail), "{header:?}: {error}");
    }
    let header = "4 0 % header\n";
    let pdf = objstm(
        header,
        b"null % final comment",
        "",
        "/N 1",
        header.len(),
        false,
    );
    assert_eq!(read_objstm(&pdf).unwrap().members.len(), 1);
    // A member offset that splits a token.
    let pdf = objstm("4 0 5 3 ", b"truefalse", "", "/N 2", 8, false);
    objstm_error(&pdf, Kind::InvalidCompressedObject, "inside a token");
}

#[test]
fn corrupt_deflate_is_reported() {
    let mut pdf = objstm("4 0 ", b"null", "", "/N 1", 4, true);
    let pos = pdf.windows(7).position(|w| w == b"stream\n").unwrap() + 7;
    pdf[pos] = 0xff;
    let error = read_objstm(&pdf).unwrap_err();
    assert_eq!(error.kind, Kind::InvalidFlate);
}

#[test]
fn sliced_members_cannot_consume_the_next_object() {
    for (first, kind) in [
        ("[1 ", Kind::UnterminatedArray),
        ("<< /Key ", Kind::MissingDictionaryValue),
        ("(nested (x) ", Kind::UnterminatedString),
        ("<12 3 ", Kind::UnterminatedString),
    ] {
        let header = format!("4 0 5 {} ", first.len());
        let body = format!("{first}null");
        let pdf = objstm(&header, body.as_bytes(), "", "/N 2", header.len(), false);
        let error = read_objstm(&pdf).unwrap_err();
        assert_eq!(error.kind, kind, "{first:?}: {error}");
    }
}

#[test]
fn whitespace_and_adjacent_members() {
    let header = "4\t0\x0c5\r6\n";
    let pdf = objstm(header, b"/Name [1] ", "", "/N 2", header.len(), false);
    let stream = read_objstm(&pdf).unwrap();
    let (a, b) = (&stream.members[0], &stream.members[1]);
    assert_eq!(a.span.end, b.span.start);
    assert_eq!(a.span.start, header.len());
    assert_eq!(b.span.end, header.len() + b"/Name [1] ".len());
    assert_eq!(b.value_span.len(), 3);
}

#[test]
fn object_stream_mutations_never_panic() {
    let header = "4 0 5 8 6 16 ";
    let bodies = b"[1 /A]  (hello) << /K [2 true] >>";
    for compressed in [false, true] {
        let base = objstm(header, bodies, "", "/N 3", header.len(), compressed);
        for i in OBJSTM_OFFSET..base.len() {
            for byte in [0u8, b' ', b'%', b'(', b'<', b'9', 0xff] {
                let mut changed = base.clone();
                changed[i] = byte;
                let _ = read_objstm(&changed);
            }
        }
    }
}
