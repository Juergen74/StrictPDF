//! Supplementary checks of ISO 19005-3 requirements the veraPDF profile
//! does not test (PDFA_RULE_NOTES §7.3), on hand-made evidence. The JPEG
//! 2000 ICC check is tested with the other JPEG 2000 rules.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    AssociatedFileMarkFact, CidSet, CidToGidMap, EmbeddedFileFact, EmbeddedFileParams, EvidenceSet,
    ExpectedByteRange, Facts, FontDescriptorFact, FontEncoding, FontFact, FontKey, FontProgram,
    FontRole, GlyphFact, MarkProperty, NameEntry, Observation, PkcsData, SignatureFact,
};

fn rule(id: &str) -> &'static dyn Rule {
    let r = *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap();
    assert!(r.supplementary(), "{id}");
    r
}

fn many<T>(facts: Vec<T>) -> Facts<T> {
    Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness: Completeness::Complete,
    }
}

fn r(num: u32) -> ObjRef {
    ObjRef { num, generation: 0 }
}

const MOD_DATE: &str = "ISO-19005-3:2012/E.1/embedded-file-params-moddate";
const AF_POINT: &str = "ISO-19005-3:2012/E.5/af-marked-content-point";
const REVOCATION: &str = "ISO-19005-3:2012/B.1/revocation-signed-attribute";
const EMBEDDING: &str = "ISO-19005-3:2012/6.2.11.4.1/font-embedding-permitted";
const MAPPING: &str = "ISO-19005-3:2012/6.2.11.6/truetype-standard-mapping";

#[test]
fn embedded_file_params_need_a_mod_date() {
    let eval = |params: &[EmbeddedFileParams]| {
        let mut set = EvidenceSet::default();
        set.embedded_files = Some(many(
            params
                .iter()
                .map(|&params| EmbeddedFileFact {
                    stream: r(7),
                    subtype: NameEntry::Absent,
                    params,
                })
                .collect(),
        ));
        rule(MOD_DATE).evaluate(&set)
    };
    assert_eq!(eval(&[]), RuleOutcome::NotApplicable);
    assert_eq!(
        eval(&[EmbeddedFileParams::Absent]),
        RuleOutcome::NotApplicable
    );
    assert_eq!(eval(&[EmbeddedFileParams::ModDate]), RuleOutcome::Passed);
    for bad in [
        EmbeddedFileParams::NotADictionary,
        EmbeddedFileParams::NoModDate,
        EmbeddedFileParams::ModDateNotAString,
    ] {
        assert!(
            eval(&[EmbeddedFileParams::ModDate, bad]).is_failed(),
            "{bad:?}"
        );
    }
}

#[test]
fn af_points_must_not_refer_to_file_specifications() {
    let mark = |operator: &str, property| AssociatedFileMarkFact {
        operator: operator.as_bytes().to_vec(),
        property,
    };
    let named = |array| MarkProperty::Named {
        name: b"P0".to_vec(),
        array,
    };
    let eval = |marks: Vec<AssociatedFileMarkFact>| {
        let mut set = EvidenceSet::default();
        set.associated_file_marks = Some(many(marks));
        rule(AF_POINT).evaluate(&set)
    };
    // Other uses of the AF tag stay allowed.
    for other in [
        mark("MP", MarkProperty::None),
        mark("DP", MarkProperty::Inline),
        mark("DP", named(Some(false))),
        mark("DP", named(None)),
    ] {
        assert_eq!(eval(vec![other]), RuleOutcome::NotApplicable);
    }
    assert!(eval(vec![mark("DP", named(Some(true)))]).is_failed());
}

fn signature(contents: Option<PkcsData>) -> SignatureFact {
    SignatureFact {
        object: Some(r(6)),
        byte_range: Some([0, 100, 200, 50]),
        expected: ExpectedByteRange::Located {
            range: [0, 100, 200, 50],
            end_of_line: 1,
            at_file_end: true,
        },
        contents,
        references: vec![],
    }
}

#[test]
fn revocation_information_is_a_signed_attribute() {
    let eval = |contents| {
        let mut set = EvidenceSet::default();
        set.signatures = Some(many(vec![signature(contents)]));
        rule(REVOCATION).evaluate(&set)
    };
    let parsed = |unsigned_revocation| {
        Some(PkcsData::Parsed {
            signer_infos: 1,
            certificates: 1,
            unsigned_revocation,
        })
    };
    assert_eq!(eval(parsed(false)), RuleOutcome::Passed);
    assert!(eval(parsed(true)).is_failed());
    // Unreadable data is R-6.4.3-2's finding.
    assert_eq!(eval(Some(PkcsData::Unreadable)), RuleOutcome::NotApplicable);
    assert_eq!(eval(None), RuleOutcome::NotApplicable);
}

fn font(fs_type: Option<u16>) -> FontFact {
    FontFact {
        object: Some(r(5)),
        key: FontKey::Object(r(5)),
        descendant: None,
        role: FontRole::Resource,
        type_entry: NameEntry::Name(b"Font".to_vec()),
        subtype: NameEntry::Name(b"TrueType".to_vec()),
        base_font: NameEntry::Name(b"Arial".to_vec()),
        first_char: None,
        last_char: None,
        widths: None,
        encoding: FontEncoding::Absent,
        descriptor: Some(FontDescriptorFact {
            flags: Some(32),
            font_file: None,
            program: FontProgram::None,
            char_set: None,
            cid_set: CidSet::Absent,
            missing_width: None,
            fs_type,
        }),
        cid_system_info: None,
        cid_to_gid_map: CidToGidMap::Absent,
        char_procs: None,
        cid_widths: None,
        default_cid_width: None,
    }
}

#[test]
fn font_programs_must_permit_embedding() {
    let eval = |fs_type| {
        let mut set = EvidenceSet::default();
        set.fonts = Some(many(vec![font(fs_type)]));
        rule(EMBEDDING).evaluate(&set)
    };
    assert_eq!(eval(None), RuleOutcome::NotApplicable);
    // Installable, preview & print, editable, and restricted with a less
    // restrictive bit beside it.
    for fine in [0x0000, 0x0004, 0x0008, 0x0006, 0x0100] {
        assert_eq!(eval(Some(fine)), RuleOutcome::Passed, "{fine:#06x}");
    }
    for bad in [0x0002, 0x0302, 0x0200, 0x0208] {
        assert!(eval(Some(bad)).is_failed(), "{bad:#06x}");
    }
}

#[test]
fn truetype_codes_map_without_a_reader_choice() {
    let glyph = |mode, standard_mapping| GlyphFact {
        font: FontKey::Object(r(5)),
        code: 65,
        rendering_mode: mode,
        present: Some(true),
        width_dictionary: None,
        width_program: None,
        name: None,
        standard_mapping,
    };
    let eval = |glyphs| {
        let mut set = EvidenceSet::default();
        set.glyphs = Some(many(glyphs));
        rule(MAPPING).evaluate(&set)
    };
    assert_eq!(eval(vec![glyph(0, None)]), RuleOutcome::NotApplicable);
    assert_eq!(
        eval(vec![glyph(3, Some(false))]),
        RuleOutcome::NotApplicable
    );
    assert_eq!(eval(vec![glyph(0, Some(true))]), RuleOutcome::Passed);
    assert!(eval(vec![glyph(0, Some(true)), glyph(2, Some(false))]).is_failed());
}
