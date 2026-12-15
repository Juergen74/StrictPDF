//! Header, indirect-object and stream tests, ported from the 0.8 reference
//! (`src/pdf/syntax/structure_tests.rs`).

use strictpdf_core::{ByteSpan, ObjRef};

use crate::{
    Header, IndirectLength, IndirectObject, ObjectParse, StructureLimits, SyntaxError,
    SyntaxErrorKind as Kind, ValueKind, parse_header, parse_indirect_object,
    parse_indirect_object_with_length,
};

fn object(input: &[u8], offset: usize) -> Result<ObjectParse, SyntaxError> {
    parse_indirect_object(input, offset, StructureLimits::default())
}

fn complete(input: &[u8], offset: usize) -> IndirectObject {
    match object(input, offset).unwrap() {
        ObjectParse::Complete(object) => object,
        other => panic!("incomplete: {other:?}"),
    }
}

fn err(input: &[u8], offset: usize, expected: Kind) {
    let e = object(input, offset).unwrap_err();
    assert_eq!(
        e.kind,
        expected,
        "{:?}: {e:?}",
        String::from_utf8_lossy(input)
    );
}

fn text(input: &[u8], span: ByteSpan) -> &[u8] {
    span.slice(input).unwrap()
}

#[test]
fn headers_and_placement() {
    for minor in 0..=7 {
        let bytes = format!("%PDF-1.{minor}\r\n");
        assert_eq!(
            parse_header(bytes.as_bytes()).unwrap(),
            Header {
                major: 1,
                minor,
                span: ByteSpan { start: 0, end: 8 }
            }
        );
    }
    assert_eq!(parse_header(b"%PDF-2.0\n").unwrap().major, 2);
    for bytes in [
        b"".as_slice(),
        b"%PDF-1.",
        b"%PDF-1.7",
        b" %PDF-1.7\n",
        b"\n%PDF-1.7\n",
        b"abc%PDF-1.7\n",
        b"%PDF-1.x\n",
        b"%PDF-10.0\n",
        b"%PDF-1.7 extra\n",
    ] {
        assert_eq!(
            parse_header(bytes).unwrap_err().kind,
            Kind::InvalidHeader,
            "{bytes:?}"
        );
    }
    for bytes in [b"%PDF-1.8\n".as_slice(), b"%PDF-2.1\n", b"%PDF-9.9\n"] {
        assert_eq!(
            parse_header(bytes).unwrap_err().kind,
            Kind::UnsupportedVersion
        );
    }
}

#[test]
fn object_bodies_and_spans() {
    for body in [
        b"42".as_slice(),
        b"true",
        b"false",
        b"/Name",
        b"(endobj 12 0 obj)",
        b"[1 2]",
        b"<< /Key (Value) >>",
        b"null",
        b"99 3 R",
        b"-.25",
    ] {
        let mut input = b"prefix\n12%comment\r\n3 obj\n".to_vec();
        let body_start = input.len();
        input.extend_from_slice(body);
        input.extend_from_slice(b"\nendobj trailing");
        let v = complete(&input, 7);
        assert_eq!(v.id, ObjRef::new(12, 3));
        assert_eq!(text(&input, v.header), b"12%comment\r\n3 obj");
        assert_eq!(text(&input, v.body.span), body);
        assert_eq!(v.body_span, v.body.span);
        assert_eq!(v.body.span.start, body_start);
        assert_eq!(text(&input, v.ending), b"endobj");
        assert_eq!(v.span.start, 7);
        assert_eq!(v.span.end, v.ending.end);
        assert!(v.stream.is_none());
    }
    let v = complete(b"1 0 obj 99 3 R endobj", 0);
    assert_eq!(v.body.kind, ValueKind::Reference(ObjRef::new(99, 3)));
    assert_eq!(complete(b" 1 0 obj 0 endobj ", 1).id.num, 1);
}

#[test]
fn invalid_envelopes_and_offsets() {
    for (input, expected) in [
        (b"0 0 obj null endobj".as_slice(), Kind::InvalidObjectNumber),
        (b"-1 0 obj null endobj", Kind::InvalidObjectNumber),
        (b"1 -1 obj null endobj", Kind::InvalidGeneration),
        (b"1e5 0 obj null endobj", Kind::InvalidObjectNumber),
        (b"1 0x obj null endobj", Kind::InvalidGeneration),
        (b"1", Kind::InvalidGeneration),
        (b"1 0", Kind::MissingObj),
        (b"1 0 no null endobj", Kind::MissingObj),
        (b"1 0 obj", Kind::MissingBody),
        (b"1 0 obj endobj", Kind::MissingBody),
        (b"1 0 obj 1", Kind::MissingEndobj),
        (b"1 0 obj 1 2 endobj", Kind::TrailingToken),
        (b"1 0 obj [1 endobj", Kind::UnsupportedSyntax),
        (
            b"18446744073709551616 0 obj null endobj",
            Kind::InvalidObjectNumber,
        ),
        (
            b"1 18446744073709551616 obj null endobj",
            Kind::InvalidGeneration,
        ),
        (b"1 65536 obj null endobj", Kind::ResourceLimit),
        (b"4294967296 0 obj null endobj", Kind::ResourceLimit),
    ] {
        err(input, 0, expected);
    }
    err(b" 1 0 obj 0 endobj", 0, Kind::InvalidOffset);
    err(b"12 0 obj 0 endobj", 1, Kind::InvalidOffset);
    err(b"1 0 obj 0 endobj", 20, Kind::InvalidOffset);
    err(b"1 0obj 0 endobj", 0, Kind::InvalidGeneration);
    let input = b"1 0 obj (x) endobj";
    for end in 0..input.len() {
        assert!(object(&input[..end], 0).is_err());
    }
}

#[test]
fn oversized_body_does_not_mask_later_object_parse_errors() {
    let payload = "x".repeat(4096);
    let trailing = format!("1 0 obj << /Payload ({payload}) >> stray endobj");
    err(trailing.as_bytes(), 0, Kind::TrailingToken);
    let malformed = format!("1 0 obj << /Payload ({payload}) /Missing >> endobj");
    err(malformed.as_bytes(), 0, Kind::MissingDictionaryValue);
}

fn stream(data: &[u8], eol: &[u8], suffix: &[u8]) -> Vec<u8> {
    let mut input = format!("8 7 obj << /Length {} >> stream", data.len()).into_bytes();
    input.extend_from_slice(eol);
    input.extend_from_slice(data);
    input.extend_from_slice(suffix);
    input
}

#[test]
fn exact_stream_boundaries_and_spans() {
    for data in [
        b"".as_slice(),
        b"abcde",
        b"\0\xff\r\n",
        b"123 0 obj\nendobj\nendstream\nX",
    ] {
        for eol in [b"\n".as_slice(), b"\r\n"] {
            let input = stream(data, eol, b"\r\nendstream\nendobj");
            let v = complete(&input, 0);
            assert_eq!(v.body_span.start, v.body.span.start);
            let s = v.stream.unwrap();
            assert_eq!(v.body_span.end, s.endstream.end);
            assert_eq!(s.length as usize, data.len());
            assert_eq!(text(&input, s.data), data);
            assert_eq!(
                text(&input, s.dictionary),
                format!("<< /Length {} >>", data.len()).as_bytes()
            );
            assert_eq!(text(&input, s.keyword), b"stream");
            assert_eq!(
                text(&input, s.length_span),
                data.len().to_string().as_bytes()
            );
            assert_eq!(text(&input, s.endstream), b"endstream");
            assert_eq!(text(&input, v.ending), b"endobj");
            assert_eq!(v.span.end, input.len());
        }
    }
    assert!(matches!(
        object(&stream(b"abc", b"\n", b"endstream endobj"), 0).unwrap(),
        ObjectParse::Complete(_)
    ));
}

#[test]
fn indirect_length_is_explicitly_incomplete() {
    let input = b"12 0 obj << /Length 44 2 R >> stream\nfake endstream endobj";
    let ObjectParse::NeedsLength {
        id,
        header,
        body,
        keyword,
        data_start,
        length_span,
        length_target,
    } = object(input, 0).unwrap()
    else {
        panic!("must be incomplete")
    };
    assert_eq!(
        (id, length_target),
        (ObjRef::new(12, 0), ObjRef::new(44, 2))
    );
    assert_eq!(text(input, header), b"12 0 obj");
    assert_eq!(text(input, body.span), b"<< /Length 44 2 R >>");
    assert_eq!(text(input, keyword), b"stream");
    assert_eq!(text(input, length_span), b"44 2 R");
    assert_eq!(&input[data_start..], b"fake endstream endobj");
}

#[test]
fn supplied_indirect_length_retains_target_and_value_span() {
    let input =
        b"44 2 obj\n3\nendobj\n12 0 obj << /Length 44 2 R >> stream\nabc\nendstream\nendobj";
    let offset = input.windows(8).position(|w| w == b"12 0 obj").unwrap();
    let value_start = input.iter().position(|b| *b == b'3').unwrap();
    let value_span = ByteSpan::new(value_start, value_start + 1).unwrap();
    let result =
        parse_indirect_object_with_length(input, offset, StructureLimits::default(), |target| {
            assert_eq!(target, ObjRef::new(44, 2));
            Some((3, value_span))
        })
        .unwrap();
    let ObjectParse::Complete(object) = result else {
        panic!("resolved indirect length should establish a complete object")
    };
    let stream = object.stream.unwrap();
    assert_eq!(stream.length, 3);
    assert_eq!(text(input, stream.data), b"abc");
    assert_eq!(
        stream.indirect_length,
        Some(IndirectLength {
            target: ObjRef::new(44, 2),
            value_span,
        })
    );
}

#[test]
fn invalid_streams_never_guess() {
    for (input, kind) in [
        (
            b"1 0 obj 5 stream\nabc endstream endobj".as_slice(),
            Kind::InvalidStream,
        ),
        (
            b"1 0 obj << /Length 0 >> stream\rendstream endobj",
            Kind::InvalidStreamEol,
        ),
        (
            b"1 0 obj << /Length 0 >> stream \nendstream endobj",
            Kind::InvalidStreamEol,
        ),
        (
            b"1 0 obj << >> stream\nendstream endobj",
            Kind::StreamBoundary,
        ),
        (
            b"1 0 obj << /Length 1 /Length 1 >> stream\nx\nendstream endobj",
            Kind::StreamBoundary,
        ),
        (
            b"1 0 obj << /Length -1 >> stream\nendstream endobj",
            Kind::InvalidStream,
        ),
        (
            b"1 0 obj << /Length /A >> stream\nendstream endobj",
            Kind::InvalidStream,
        ),
        (b"1 0 obj << /Length 999 >> stream\nx", Kind::StreamBoundary),
        (
            b"1 0 obj << /Length 18446744073709551616 >> stream\nx",
            Kind::ResourceLimit,
        ),
        // `endstream` exists, but not where the declared data ends: the
        // problem names the defect ISO 19005 §6.1.7.1 checks.
        (
            b"1 0 obj << /Length 2 >> stream\nabc\nendstream endobj",
            Kind::StreamLength,
        ),
        (
            b"1 0 obj << /Length 5 >> stream\nabc\nendstream endobj",
            Kind::StreamLength,
        ),
        (
            b"1 0 obj << /Length 3 >> stream\nabc\n\nendstream endobj",
            Kind::StreamLength,
        ),
        (
            b"1 0 obj << /Length 3 >> stream\nabc\r\n endstream endobj",
            Kind::EndstreamEol,
        ),
        (
            b"1 0 obj << /Length 3 >> stream\nabc endstream endobj",
            Kind::EndstreamEol,
        ),
        // A misspelt keyword is not a length problem; neither is an
        // `endstream` in a later object.
        (
            b"1 0 obj << /Length 1 >> stream\na\nendstrem\nendobj 2 0 obj << /Length 1 >> stream\nb\nendstream\nendobj",
            Kind::MissingEndstream,
        ),
        (
            b"1 0 obj << /Length 1 >> stream\na\nendobj",
            Kind::MissingEndstream,
        ),
        (
            b"1 0 obj << /Length 1 >> stream\na\nendstream%comment\nendobj",
            Kind::MissingEndstream,
        ),
    ] {
        err(input, 0, kind);
    }
    let input = stream(b"123 0 obj\nendobj\nendstream\nX", b"\n", b"\nendobj");
    err(&input, 0, Kind::MissingEndstream);
}

#[test]
fn external_streams_are_delimited_by_length_and_marked() {
    let input = b"7 2 obj\n<< /Length 1 /F 90 0 R >>\nstream\n \nendstream\nendobj";
    let parsed = complete(input, 0);
    let stream = parsed.stream.unwrap();
    assert_eq!(stream.data.len(), 1);
    let key = stream.external.unwrap();
    assert_eq!(&input[key.start..key.end], b"/F");
    // `/#46` is the name F too.
    let input = b"1 0 obj << /Length 0 /#46 null >> stream\nendstream endobj";
    assert!(complete(input, 0).stream.unwrap().external.is_some());
    let input = b"1 0 obj << /Length 0 >> stream\nendstream endobj";
    assert!(complete(input, 0).stream.unwrap().external.is_none());
}

#[test]
fn structural_limits_and_unmodified_input() {
    let input = stream(b"ab", b"\n", b"\nendstream\nendobj");
    let saved = input.clone();
    let mut limits = StructureLimits {
        stream_bytes: 1,
        ..StructureLimits::default()
    };
    let run = |limits| parse_indirect_object(&input, 0, limits);
    assert_eq!(run(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.stream_bytes = 2;
    limits.object_bytes = input.len() - 1;
    assert_eq!(run(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.object_bytes = input.len();
    assert!(matches!(run(limits).unwrap(), ObjectParse::Complete(_)));
    limits.object_number = 7;
    assert_eq!(run(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.object_number = 8;
    limits.generation = 6;
    assert_eq!(run(limits).unwrap_err().kind, Kind::ResourceLimit);
    limits.generation = 7;
    // The fragment limit is not a file-size limit: reading one object out
    // of a longer input is bounded by `object_bytes` alone.
    limits.object.input_bytes = 1;
    assert!(matches!(run(limits).unwrap(), ObjectParse::Complete(_)));
    assert_eq!(input, saved);
}
