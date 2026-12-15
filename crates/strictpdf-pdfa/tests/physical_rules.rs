//! Rules over physical facts (§6.1.2 to §6.1.13), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, IncompleteReason, ObjRef, Provenance, RevisionId};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    CryptFilterName, DeclaredFilters, EncryptionFact, Eol, EvidenceSet, ExternalKey, Facts,
    FileEndFact, FilterStage, Gap, HeaderCommentFact, ObjectCountFact, ObjectFramingFact,
    Observation, ParseStopFact, PermanentIdChange, StreamDeclarationFact, StreamFramingFact,
    StructuralDefect, XrefKeywordFact,
};

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn span(start: usize, end: usize) -> ByteSpan {
    ByteSpan { start, end }
}

fn at() -> Provenance {
    Provenance::at(span(0, 1))
}

fn unknown() -> IncompleteReason {
    IncompleteReason::Unsupported { feature: "test" }
}

fn many<T>(facts: Vec<T>) -> Facts<T> {
    Facts::complete(
        facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: at(),
            })
            .collect(),
    )
}

fn indeterminate(outcome: &RuleOutcome) -> bool {
    matches!(outcome, RuleOutcome::Indeterminate(_))
}

#[test]
fn binary_comment_rule() {
    let r = rule("R-6.1.2-2");
    let eval = |fact| {
        let mut set = EvidenceSet::default();
        set.header_comment = Some(Facts::one(fact, at()));
        r.evaluate(&set)
    };
    let comment = |bytes| HeaderCommentFact::Comment { bytes };
    assert_eq!(eval(comment([0x80, 0xff, 0xe2, 0xd3])), RuleOutcome::Passed);
    assert!(eval(comment([0x80, 0x7f, 0xe2, 0xd3])).is_failed());
    assert!(eval(comment(*b"\xe2\xe3\n1")).is_failed());
    assert!(eval(HeaderCommentFact::NoComment).is_failed());
    let mut set = EvidenceSet::default();
    set.header_comment = Some(Facts::unknown(unknown()));
    assert_eq!(r.evaluate(&set), RuleOutcome::Indeterminate(unknown()));
}

#[test]
fn encryption_rule() {
    let r = rule("R-6.1.3-2");
    let eval = |fact| {
        let mut set = EvidenceSet::default();
        set.encryption = Some(Facts::one(fact, at()));
        r.evaluate(&set)
    };
    assert_eq!(eval(EncryptionFact::NotDeclared), RuleOutcome::Passed);
    assert!(
        eval(EncryptionFact::Declared {
            revision: RevisionId(0)
        })
        .is_failed()
    );
}

#[test]
fn file_end_rule() {
    let r = rule("R-6.1.3-3");
    let eval = |tail: usize, leading_eol| {
        let mut set = EvidenceSet::default();
        set.file_end = Some(Facts::one(
            FileEndFact {
                eof: span(100, 105),
                tail: span(105, 105 + tail),
                leading_eol,
            },
            at(),
        ));
        r.evaluate(&set)
    };
    assert_eq!(eval(0, None), RuleOutcome::Passed);
    assert_eq!(eval(1, Some(Eol::Lf)), RuleOutcome::Passed);
    assert_eq!(eval(2, Some(Eol::CrLf)), RuleOutcome::Passed);
    assert!(eval(2, Some(Eol::Lf)).is_failed());
    assert!(eval(1, None).is_failed());
    // An empty complete family is not a pass for a single-fact rule.
    let mut set = EvidenceSet::default();
    set.file_end = Some(Facts::complete(Vec::new()));
    assert!(indeterminate(&r.evaluate(&set)));
}

fn xref(separator: usize, leading_eol: Option<Eol>) -> XrefKeywordFact {
    XrefKeywordFact {
        revision: RevisionId(0),
        keyword: span(10, 14),
        separator: span(14, 14 + separator),
        leading_eol,
    }
}

#[test]
fn xref_keyword_rule() {
    let r = rule("R-6.1.4-2");
    let eval = |facts| {
        let mut set = EvidenceSet::default();
        set.xref_keywords = Some(facts);
        set.parse_stop = Some(many(Vec::new()));
        r.evaluate(&set)
    };
    assert_eq!(
        eval(many(vec![xref(1, Some(Eol::Lf)), xref(2, Some(Eol::CrLf))])),
        RuleOutcome::Passed
    );
    assert!(eval(many(vec![xref(1, Some(Eol::Lf)), xref(2, Some(Eol::Lf))])).is_failed());
    // Stream-only files: nothing to check.
    assert_eq!(eval(many(Vec::new())), RuleOutcome::NotApplicable);
    // A violation found before the evidence ran out is kept.
    let mut partial = many(vec![xref(3, Some(Eol::Cr))]);
    partial.completeness = Completeness::Incomplete(unknown());
    assert!(eval(partial).is_failed());
    let mut partial = many(vec![xref(1, Some(Eol::Cr))]);
    partial.completeness = Completeness::Incomplete(unknown());
    assert!(indeterminate(&eval(partial)));
}

fn framed() -> ObjectFramingFact {
    let gap = |start| Gap {
        span: span(start, start + 1),
        single_whitespace: true,
    };
    ObjectFramingFact {
        object: ObjRef::new(3, 0),
        revision: RevisionId(0),
        span: span(20, 50),
        eol_before: true,
        number_gap: gap(21),
        generation_gap: gap(23),
        eol_after_obj: true,
        eol_before_endobj: true,
        eol_after_endobj: true,
    }
}

#[test]
fn object_spacing_rule() {
    let r = rule("R-6.1.9-1");
    let eval = |fact| {
        let mut set = EvidenceSet::default();
        set.object_framing = Some(many(vec![framed(), fact]));
        r.evaluate(&set)
    };
    assert_eq!(eval(framed()), RuleOutcome::Passed);
    let variants: [fn(&mut ObjectFramingFact); 6] = [
        |f| f.eol_before = false,
        |f| f.number_gap.single_whitespace = false,
        |f| f.generation_gap.single_whitespace = false,
        |f| f.eol_after_obj = false,
        |f| f.eol_before_endobj = false,
        |f| f.eol_after_endobj = false,
    ];
    for change in variants {
        let mut fact = framed();
        change(&mut fact);
        let RuleOutcome::Failed(violations) = eval(fact) else {
            panic!("{fact:?} did not fail");
        };
        assert_eq!(violations.len(), 1);
        assert!(violations[0].message.starts_with("object 3 0: "));
    }
}

#[test]
fn object_count_rule() {
    let r = rule("R-6.1.13-7");
    let eval = |in_use, compressed| {
        let mut set = EvidenceSet::default();
        set.object_count = Some(Facts::one(
            ObjectCountFact {
                revision: RevisionId(0),
                in_use,
                compressed,
                free: 1,
                highest: 9_000_000,
            },
            at(),
        ));
        r.evaluate(&set)
    };
    assert_eq!(eval(8_388_000, 607), RuleOutcome::Passed);
    assert!(eval(8_388_000, 608).is_failed());
}

#[test]
fn permanent_identifier_check_is_supplementary() {
    let r = rule("ISO-32000-1:2008/14.4/permanent-file-identifier");
    assert!(r.supplementary());
    let eval = |facts| {
        let mut set = EvidenceSet::default();
        set.file_id_history = Some(facts);
        r.evaluate(&set)
    };
    assert_eq!(eval(many(Vec::new())), RuleOutcome::Passed);
    assert!(
        eval(many(vec![PermanentIdChange {
            earlier: RevisionId(0),
            later: RevisionId(2),
            earlier_id: vec![1],
            later_id: vec![2],
        }]))
        .is_failed()
    );
    assert!(indeterminate(&eval(Facts::unknown(unknown()))));
}

fn stream_frame(eol_after_data: Option<Eol>) -> StreamFramingFact {
    StreamFramingFact {
        object: ObjRef::new(5, 0),
        revision: RevisionId(0),
        keyword_eol: Eol::Lf,
        declared_length: 3,
        data: span(100, 103),
        endstream: span(103 + eol_after_data.map_or(0, Eol::len), 112),
        eol_after_data,
        eol_before_endstream: eol_after_data,
    }
}

#[test]
fn stream_delimiter_rules() {
    let eval = |id, fact| {
        let mut set = EvidenceSet::default();
        set.stream_framing = Some(many(vec![fact]));
        set.parse_stop = Some(many(Vec::new()));
        rule(id).evaluate(&set)
    };
    for id in ["R-6.1.7.1-1", "R-6.1.7.1-2"] {
        assert_eq!(eval(id, stream_frame(Some(Eol::Lf))), RuleOutcome::Passed);
        assert_eq!(eval(id, stream_frame(Some(Eol::CrLf))), RuleOutcome::Passed);
    }
    // The data's own final LF is not the EOL before endstream.
    let mut counted = stream_frame(None);
    counted.eol_before_endstream = Some(Eol::Lf);
    assert!(eval("R-6.1.7.1-2", counted).is_failed());
    assert_eq!(eval("R-6.1.7.1-1", counted), RuleOutcome::Passed);
    let mut cr = stream_frame(Some(Eol::Lf));
    cr.keyword_eol = Eol::Cr;
    assert!(eval("R-6.1.7.1-2", cr).is_failed());
    let mut short = stream_frame(Some(Eol::Lf));
    short.declared_length = 2;
    assert!(eval("R-6.1.7.1-1", short).is_failed());
    // No streams at all.
    let mut set = EvidenceSet::default();
    set.stream_framing = Some(many(Vec::new()));
    set.parse_stop = Some(many(Vec::new()));
    assert_eq!(
        rule("R-6.1.7.1-1").evaluate(&set),
        RuleOutcome::NotApplicable
    );
}

fn declared(external: Vec<(&[u8], bool)>, filters: DeclaredFilters) -> StreamDeclarationFact {
    StreamDeclarationFact {
        object: ObjRef::new(5, 0),
        revision: RevisionId(0),
        external: external
            .into_iter()
            .map(|(key, null)| ExternalKey {
                key: key.to_vec(),
                span: span(0, 2),
                null,
            })
            .collect(),
        filters,
    }
}

fn stages(list: &[(&[u8], Option<CryptFilterName>)]) -> DeclaredFilters {
    DeclaredFilters::Stages(
        list.iter()
            .enumerate()
            .map(|(index, (name, crypt))| FilterStage {
                name: name.to_vec(),
                span: span(0, 1),
                index,
                crypt: crypt.clone(),
            })
            .collect(),
    )
}

#[test]
fn external_stream_rule() {
    let r = rule("R-6.1.7.1-3");
    let eval = |fact| {
        let mut set = EvidenceSet::default();
        set.stream_declarations = Some(many(vec![fact]));
        r.evaluate(&set)
    };
    assert_eq!(eval(declared(vec![], stages(&[]))), RuleOutcome::Passed);
    // null and dangling values count as absent.
    assert_eq!(
        eval(declared(vec![(b"FFilter", true)], stages(&[]))),
        RuleOutcome::Passed
    );
    for key in [&b"F"[..], b"FFilter", b"FDecodeParms", b"FDecodeParams"] {
        assert!(eval(declared(vec![(key, false)], stages(&[]))).is_failed());
    }
}

#[test]
fn stream_filter_rule() {
    let r = rule("R-6.1.7.2-1");
    let eval = |filters| {
        let mut set = EvidenceSet::default();
        set.stream_declarations = Some(many(vec![declared(vec![], filters)]));
        r.evaluate(&set)
    };
    let identity = Some(CryptFilterName::Named(b"Identity".to_vec()));
    for good in [
        stages(&[]),
        stages(&[(b"FlateDecode", None), (b"DCTDecode", None)]),
        stages(&[(b"Crypt", Some(CryptFilterName::Default))]),
        stages(&[(b"Crypt", identity.clone()), (b"FlateDecode", None)]),
    ] {
        assert_eq!(eval(good.clone()), RuleOutcome::Passed, "{good:?}");
    }
    for bad in [
        stages(&[(b"LZWDecode", None)]),
        stages(&[(b"FlateDecode", None), (b"MyDecode", None)]),
        stages(&[(b"Crypt", Some(CryptFilterName::Named(b"StdCF".to_vec())))]),
        stages(&[(b"Crypt", Some(CryptFilterName::NotAName))]),
        stages(&[(b"FlateDecode", None), (b"Crypt", identity.clone())]),
        DeclaredFilters::Malformed { detail: "test" },
    ] {
        assert!(eval(bad.clone()).is_failed(), "{bad:?}");
    }
}

#[test]
fn a_parse_stop_fails_only_the_rule_that_names_its_defect() {
    let stopped = |defect| {
        let mut set = EvidenceSet::default();
        set.xref_keywords = Some(Facts::unknown(unknown()));
        set.stream_framing = Some(Facts::unknown(unknown()));
        set.parse_stop = Some(many(vec![ParseStopFact {
            defect,
            detail: "test",
        }]));
        set
    };
    let cases = [
        (StructuralDefect::XrefKeywordEol, "R-6.1.4-2"),
        (StructuralDefect::StreamKeywordEol, "R-6.1.7.1-2"),
        (StructuralDefect::EndstreamEol, "R-6.1.7.1-2"),
        (StructuralDefect::StreamLength, "R-6.1.7.1-1"),
    ];
    for (defect, failing) in cases {
        let set = stopped(defect);
        for id in ["R-6.1.4-2", "R-6.1.7.1-1", "R-6.1.7.1-2"] {
            let outcome = rule(id).evaluate(&set);
            if id == failing {
                assert!(outcome.is_failed(), "{defect:?} {id}");
            } else {
                assert!(indeterminate(&outcome), "{defect:?} {id}: {outcome:?}");
            }
        }
    }
    // A stop at a problem ISO 19005 does not name leaves the rules open.
    let mut set = stopped(StructuralDefect::XrefKeywordEol);
    set.parse_stop = Some(many(Vec::new()));
    assert!(indeterminate(&rule("R-6.1.4-2").evaluate(&set)));
}
