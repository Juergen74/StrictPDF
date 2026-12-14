//! Lexer and object-parser tests, ported from the 0.8 reference
//! (`src/pdf/syntax/tests.rs` and the generated-fragment sweep in
//! `parser_adversarial_tests.rs`).

use strictpdf_core::{ByteSpan, ObjRef};

use crate::lexer::{Lexer, LexerLimits, StringForm, TokenKind};
use crate::{ObjectLimits, SyntaxError, SyntaxErrorKind as Kind, Value, ValueKind, parse_values};

fn parse(input: &[u8]) -> Result<Vec<Value>, SyntaxError> {
    parse_values(input, ObjectLimits::default())
}

fn one(input: &[u8]) -> ValueKind {
    let mut values = parse(input).unwrap();
    assert_eq!(values.len(), 1, "{input:?}");
    values.remove(0).kind
}

fn error(input: &[u8], kind: Kind) {
    let error = parse(input).unwrap_err();
    assert_eq!(error.kind, kind, "{input:?}: {error:?}");
    assert!(error.offset <= input.len());
}

fn integer(spelling: &[u8]) -> ValueKind {
    match one(spelling) {
        kind @ ValueKind::Integer(_) => kind,
        other => panic!("expected integer, got {other:?}"),
    }
}

fn string(input: &[u8]) -> (Vec<u8>, StringForm) {
    match one(input) {
        ValueKind::String(s) => (s.bytes, s.form),
        other => panic!("expected string, got {other:?}"),
    }
}

fn text(input: &[u8], span: ByteSpan) -> &[u8] {
    span.slice(input).unwrap()
}

#[test]
fn whitespace_comments_and_boundaries() {
    let input = b"\0\t\n\x0c\r % hello\r\ntrue% comment\rfalse% eof";
    let values = parse(input).unwrap();
    assert_eq!(values.len(), 2);
    assert_eq!(values[0].kind, ValueKind::Boolean(true));
    assert_eq!(text(input, values[0].span), b"true");
    assert_eq!(values[1].kind, ValueKind::Boolean(false));

    let mut lexer = Lexer::new(
        b"/Name[1]<> <<>>{} %end",
        LexerLimits {
            token_bytes: 100,
            string_bytes: 100,
            string_depth: 10,
        },
    );
    let mut kinds = Vec::new();
    while let Some(token) = lexer.next().unwrap() {
        kinds.push(token.kind);
    }
    assert_eq!(
        kinds,
        vec![
            TokenKind::Name(b"Name".to_vec()),
            TokenKind::ArrayOpen,
            TokenKind::Integer(b"1".to_vec()),
            TokenKind::ArrayClose,
            TokenKind::String {
                bytes: vec![],
                form: StringForm::Hex {
                    odd_digits: false,
                    non_hex: 0
                }
            },
            TokenKind::DictionaryOpen,
            TokenKind::DictionaryClose,
            TokenKind::Delimiter(b'{'),
            TokenKind::Delimiter(b'}'),
        ]
    );
}

#[test]
fn names_are_bytes_and_escape_delimiters() {
    assert_eq!(one(b"/"), ValueKind::Name(vec![]));
    assert_eq!(
        one(b"/a#20#2f#28#23\xff"),
        ValueKind::Name(b"a /(#\xff".to_vec())
    );
    for input in [b"/#".as_slice(), b"/#2", b"/#xy", b"/#0/", b"/#00"] {
        error(input, Kind::InvalidNameEscape);
    }
}

#[test]
fn number_and_keyword_grammar() {
    for input in [
        b"0".as_slice(),
        b"+17",
        b"-98",
        b"123456789012345678901234567890",
    ] {
        let ValueKind::Integer(number) = integer(input) else {
            unreachable!()
        };
        assert_eq!(number.spelling(), input);
    }
    for input in [b".5".as_slice(), b"4.", b"-.002", b"+0.0"] {
        let ValueKind::Real(number) = one(input) else {
            panic!("{input:?} is not real")
        };
        assert_eq!(number.spelling(), input);
    }
    for input in [
        b"+".as_slice(),
        b"-",
        b".",
        b"1e4",
        b"1.2.3",
        b"16#FF",
        b"42abc",
    ] {
        error(input, Kind::InvalidNumber);
    }
    assert_eq!(one(b"true"), ValueKind::Boolean(true));
    assert_eq!(one(b"false"), ValueKind::Boolean(false));
    assert_eq!(one(b"null"), ValueKind::Null);
    for input in [
        b"True".as_slice(),
        b"nan",
        b"Infinity",
        b"unknown",
        b"truefalse",
    ] {
        error(input, Kind::InvalidToken);
    }
    for input in [b"obj".as_slice(), b"stream", b"endobj", b"xref", b"trailer"] {
        error(input, Kind::UnsupportedSyntax);
    }
}

#[test]
fn literal_strings_are_decoded_without_losing_source() {
    let input = b"(a(b\\)c)\\\\\\n\\r\\t\\b\\f\\q\\053\\777\\0053\r\nx\ry\nz\\\r\nend\xff)";
    let values = parse(input).unwrap();
    assert_eq!(values[0].span, ByteSpan::new(0, input.len()).unwrap());
    let ValueKind::String(s) = &values[0].kind else {
        panic!("string")
    };
    assert_eq!(
        s.bytes,
        b"a(b)c)\\\n\r\t\x08\x0cq+\xff\x053\nx\ny\nzend\xff".to_vec()
    );
    assert_eq!(s.form, StringForm::Literal);
    assert_eq!(string(b"(a\\\nb\\\rc\\\r\nd)").0, b"abcd");
    error(b"(abc", Kind::UnterminatedString);
    error(b"(abc\\", Kind::UnterminatedString);
    error(b"(a(b)", Kind::UnterminatedString);
}

#[test]
fn hexadecimal_strings_record_padding_and_skipped_characters() {
    assert_eq!(
        string(b"< 00\tA\nF\r1\x0c\0>"),
        (
            vec![0, 0xaf, 0x10],
            StringForm::Hex {
                odd_digits: true,
                non_hex: 0
            }
        )
    );
    assert_eq!(
        string(b"<4142>"),
        (
            b"AB".to_vec(),
            StringForm::Hex {
                odd_digits: false,
                non_hex: 0
            }
        )
    );
    assert_eq!(string(b"<>").0, Vec::<u8>::new());
    error(b"<12", Kind::UnterminatedString);
    // Characters other than digits and whitespace are skipped and counted.
    assert_eq!(
        string(b"<12 3g4z>"),
        (
            vec![0x12, 0x34],
            StringForm::Hex {
                odd_digits: false,
                non_hex: 2
            }
        )
    );
    assert_eq!(
        string(b"<%>"),
        (
            vec![],
            StringForm::Hex {
                odd_digits: false,
                non_hex: 1
            }
        )
    );
}

#[test]
fn composite_objects_and_exact_nested_spans() {
    let input = b" \n<< /A [null << /B (x) >> 12 5 R] /A <abc> >>";
    let values = parse(input).unwrap();
    assert_eq!(values[0].span, ByteSpan::new(2, input.len()).unwrap());
    let dictionary = values[0].as_dictionary().unwrap();
    assert_eq!(dictionary.len(), 2);
    assert_eq!(dictionary.entries[0].key, b"A");
    assert_eq!(dictionary.entries[1].key, b"A");
    assert!(matches!(dictionary.get(b"A"), crate::Lookup::Duplicate(..)));
    assert_eq!(dictionary.get(b"A").unique(), None);
    assert!(matches!(dictionary.get(b"Z"), crate::Lookup::Missing));
    assert_eq!(text(input, dictionary.entries[0].key_span), b"/A");
    let array = &dictionary.entries[0].value;
    assert_eq!(text(input, array.span), b"[null << /B (x) >> 12 5 R]");
    let items = array.as_array().unwrap();
    assert_eq!(text(input, items[0].span), b"null");
    let inner = items[1].as_dictionary().unwrap();
    assert_eq!(text(input, inner.entries[0].key_span), b"/B");
    assert_eq!(text(input, inner.entries[0].value.span), b"(x)");
    assert_eq!(text(input, items[2].span), b"12 5 R");
    assert_eq!(items[2].as_reference(), Some(ObjRef::new(12, 5)));
    let ValueKind::String(hex) = &dictionary.entries[1].value.kind else {
        panic!("string")
    };
    assert_eq!(hex.bytes, vec![0xab, 0xc0]);
    assert_eq!(one(b"[]"), ValueKind::Array(vec![]));
    assert!(matches!(one(b"<<>>"), ValueKind::Dictionary(d) if d.is_empty()));

    let mut visited = 0;
    values[0].walk(&mut |_| visited += 1);
    assert_eq!(visited, 7);
}

#[test]
fn references_and_adjacent_values() {
    assert_eq!(
        one(b"+12% comment\n+42 R"),
        ValueKind::Reference(ObjRef::new(12, 42))
    );
    assert_eq!(one(b"12 -0 R"), ValueKind::Reference(ObjRef::new(12, 0)));
    let values = parse(b"[1 2 3 4 0 R 5]").unwrap();
    let items = values[0].as_array().unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(items[2].as_integer(), Some(3));
    assert_eq!(items[3].as_reference(), Some(ObjRef::new(4, 0)));
    assert_eq!(parse(b"12 0").unwrap().len(), 2);
    for input in [
        b"0 0 R".as_slice(),
        b"-1 0 R",
        b"1 -1 R",
        b"1.0 0 R",
        b"1 0.0 R",
        b"12 R",
        b"R",
    ] {
        error(input, Kind::InvalidReference);
    }
    error(b"18446744073709551616 0 R", Kind::UnsupportedSyntax);
}

#[test]
fn reference_numbers_must_fit_the_core_types() {
    assert_eq!(
        one(b"4294967295 65535 R"),
        ValueKind::Reference(ObjRef::new(u32::MAX, u16::MAX))
    );
    error(b"4294967296 0 R", Kind::UnsupportedSyntax);
    error(b"1 65536 R", Kind::UnsupportedSyntax);
}

#[test]
fn malformed_composites_are_not_recovered() {
    error(b"[1", Kind::UnterminatedArray);
    error(b"<< /A 1", Kind::UnterminatedDictionary);
    error(b"<< /A", Kind::MissingDictionaryValue);
    error(b"<< /A >>", Kind::MissingDictionaryValue);
    error(b"<< 1 2 >>", Kind::InvalidDictionaryKey);
    for input in [b"]".as_slice(), b">>", b")", b">", b"{", b"}", b"[1 >>]"] {
        error(input, Kind::InvalidToken);
    }
    let err = parse(b"[<< /A (oops").unwrap_err();
    assert_eq!(err.kind, Kind::UnterminatedString);
    assert_eq!(err.enclosing, ByteSpan::new(1, 12));
}

#[test]
fn resource_limits_are_enforced_at_boundaries() {
    let mut limits = ObjectLimits {
        input_bytes: 1_000,
        depth: 2,
        values: 5,
        dictionary_entries: 1,
        array_entries: 2,
        string_bytes: 2,
        token_bytes: 16,
    };
    let with = |bytes: &[u8], limits| parse_values(bytes, limits);
    let mut small_input = limits;
    small_input.input_bytes = 2;
    assert!(with(b"[]", small_input).is_ok());
    assert_eq!(
        with(b"[0]", small_input).unwrap_err().kind,
        Kind::ResourceLimit
    );
    assert!(with(b"[[0]]", limits).is_ok());
    assert_eq!(
        with(b"[[[0]]]", limits).unwrap_err().kind,
        Kind::NestingLimit
    );
    assert!(with(b"(())", limits).is_ok());
    assert_eq!(
        with(b"((()))", limits).unwrap_err().kind,
        Kind::NestingLimit
    );
    assert!(with(b"[0 1]", limits).is_ok());
    assert_eq!(
        with(b"[0 1 2]", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    assert!(with(b"<</A 1>>", limits).is_ok());
    assert_eq!(
        with(b"<</A 1/B 2>>", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    assert!(with(b"(ab)", limits).is_ok());
    assert_eq!(
        with(b"(abc)", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    assert_eq!(
        with(b"<aabbcc>", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    assert!(with(b"/123456789012345", limits).is_ok());
    assert_eq!(
        with(b"/1234567890123456", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    limits.values = 2;
    assert!(with(b"[0]", limits).is_ok());
    assert_eq!(
        with(b"[0 1]", limits).unwrap_err().kind,
        Kind::ResourceLimit
    );
    limits.depth = usize::MAX;
    limits.values = 1_000;
    let nested = format!("{}0{}", "[".repeat(129), "]".repeat(129));
    assert_eq!(
        with(nested.as_bytes(), limits).unwrap_err().kind,
        Kind::NestingLimit
    );
}

#[test]
fn truncated_boundaries_and_original_fixture_fragments() {
    for (input, kind) in [
        (b"[".as_slice(), Kind::UnterminatedArray),
        (b"<<", Kind::UnterminatedDictionary),
        (b"<", Kind::UnterminatedString),
        (b"(", Kind::UnterminatedString),
        (b"[/A", Kind::UnterminatedArray),
        (b"<< /K [", Kind::UnterminatedArray),
    ] {
        error(input, kind);
    }
    let complete = b"<< /A [1 0 R (xy)] >>";
    for end in 1..complete.len() {
        assert!(
            parse(&complete[..end]).is_err(),
            "accepted prefix {:?}",
            &complete[..end]
        );
    }
    for fragment in [
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 4 0 R >>".as_slice(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>",
        b"<< /Type /Metadata /Subtype /XML /Filter /FlateDecode /Length 123 >>",
    ] {
        let values = parse(fragment).unwrap();
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].span, ByteSpan::new(0, fragment.len()).unwrap());
    }
}

#[test]
fn parser_resumes_after_seek_and_reads_structure_tokens() {
    let input = b"1 0 obj << /A 2 0 R >> endobj";
    let mut parser = crate::Parser::new(input, ObjectLimits::default()).unwrap();
    let mut tokens = Vec::new();
    for _ in 0..3 {
        tokens.push(parser.next_token().unwrap().unwrap().kind);
    }
    assert_eq!(tokens[2], TokenKind::Keyword(b"obj".to_vec()));
    let body = parser.next_value().unwrap().unwrap();
    assert_eq!(text(input, body.span), b"<< /A 2 0 R >>");
    assert_eq!(
        parser.next_token().unwrap().unwrap().kind,
        TokenKind::Keyword(b"endobj".to_vec())
    );
    parser.seek(8).unwrap();
    assert_eq!(parser.next_value().unwrap().unwrap(), body);
    assert_eq!(
        parser.seek(input.len() + 1).unwrap_err().kind,
        Kind::InvalidOffset
    );
}

/// Deterministic xorshift generator, as in the reference sweep.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, upper: usize) -> usize {
        (self.next() % upper as u64) as usize
    }
}

fn assert_bounds(value: &Value, len: usize) {
    value.walk(&mut |v| {
        assert!(v.span.start <= v.span.end && v.span.end <= len, "{v:?}");
        if let ValueKind::Dictionary(d) = &v.kind {
            for entry in &d.entries {
                assert!(entry.key_span.end <= len);
                assert!(entry.key_span.end <= entry.value.span.start);
            }
        }
    });
}

#[test]
fn generated_fragments_never_panic_and_stay_in_bounds() {
    const PIECES: &[&[u8]] = &[
        b"<<",
        b">>",
        b"[",
        b"]",
        b"(",
        b")",
        b"<",
        b">",
        b"/",
        b"/Name",
        b"#",
        b"#4",
        b"#41",
        b"0",
        b"1",
        b"-",
        b"+",
        b".",
        b"12",
        b"0 R",
        b" R",
        b"R",
        b"true",
        b"null",
        b"obj",
        b"\\",
        b"\\(",
        b"\\0",
        b"%",
        b"\r",
        b"\n",
        b" ",
        b"\0",
        b"\xff",
        b"{",
        b"}",
        b"ab",
        b"<4",
        b"1 0 R",
        b"99999999999 0 R",
    ];
    let mut random = Generator(0x5eed_1234_abcd_ef01);
    let limits = ObjectLimits {
        depth: 8,
        values: 64,
        string_bytes: 32,
        token_bytes: 32,
        ..ObjectLimits::default()
    };
    for _ in 0..4096 {
        let mut input = Vec::new();
        for _ in 0..random.below(24) {
            input.extend_from_slice(PIECES[random.below(PIECES.len())]);
            if random.below(3) == 0 {
                input.push(b' ');
            }
        }
        match parse_values(&input, limits) {
            Ok(values) => {
                let mut previous_end = 0;
                for value in &values {
                    assert!(value.span.start >= previous_end);
                    previous_end = value.span.end;
                    assert_bounds(value, input.len());
                }
            }
            Err(error) => {
                assert!(error.offset <= input.len(), "{input:?}: {error:?}");
                if let Some(span) = error.enclosing {
                    assert!(span.end <= input.len(), "{input:?}: {error:?}");
                }
            }
        }
    }
}

#[test]
fn every_byte_mutation_of_a_fixture_is_handled() {
    let fixture = b"<< /Type /Page /Parent 2 0 R /Contents [4 0 R (a\\)b) <0aF>] /Rotate -90 >>";
    for position in 0..fixture.len() {
        for replacement in [
            0u8, b'(', b')', b'<', b'>', b'[', b']', b'/', b'%', b'#', 0xff,
        ] {
            let mut input = fixture.to_vec();
            input[position] = replacement;
            match parse(&input) {
                Ok(values) => values.iter().for_each(|v| assert_bounds(v, input.len())),
                Err(error) => assert!(error.offset <= input.len()),
            }
        }
    }
}
