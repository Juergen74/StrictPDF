//! Rules over XMP packet facts (§6.6.2.1, §6.6.4), on hand-made evidence.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    EvidenceSet, Facts, Observation, XmpNode, XmpPacket, XmpPacketFact, XmpReading, XmpValue,
};

const PDFA_ID: &str = "http://www.aiim.org/pdfa/ns/id/";

fn rule(id: &str) -> &'static dyn Rule {
    *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap()
}

fn evaluate(id: &str, facts: Vec<XmpPacketFact>) -> RuleOutcome {
    let mut set = EvidenceSet::default();
    set.xmp_packets = Some(Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness: Completeness::Complete,
    });
    rule(id).evaluate(&set)
}

fn id(name: &str, value: &str, prefix: Option<&str>) -> XmpNode {
    XmpNode {
        namespace: PDFA_ID.to_owned(),
        name: name.to_owned(),
        prefix: prefix.map(str::to_owned),
        value: XmpValue::Text(value.to_owned()),
        qualifiers: Vec::new(),
    }
}

fn packet(header: &str, properties: Vec<XmpNode>) -> XmpPacket {
    XmpPacket {
        header: Some(header.to_owned()),
        encoding: "UTF-8",
        repaired: false,
        has_rdf: true,
        properties,
    }
}

fn main(packet: XmpPacket) -> XmpPacketFact {
    XmpPacketFact {
        stream: ObjRef {
            num: 3,
            generation: 0,
        },
        catalog: true,
        reading: XmpReading::Packet(packet),
    }
}

fn good() -> XmpPacket {
    packet(
        "begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"",
        vec![
            id("part", "3", Some("pdfaid")),
            id("conformance", "B", Some("pdfaid")),
        ],
    )
}

fn problem() -> XmpPacketFact {
    XmpPacketFact {
        reading: XmpReading::Problem {
            detail: "unclosed element",
            offset: Some(3),
        },
        ..main(good())
    }
}

fn failed(outcome: &RuleOutcome) -> bool {
    matches!(outcome, RuleOutcome::Failed(_))
}

#[test]
fn packet_header_and_serialization() {
    for id in ["R-6.6.2.1-2", "R-6.6.2.1-3", "R-6.6.2.1-4", "R-6.6.2.1-5"] {
        assert_eq!(
            evaluate(id, vec![main(good())]),
            RuleOutcome::Passed,
            "{id}"
        );
    }
    let header = |h: &str| main(packet(h, Vec::new()));
    assert!(failed(&evaluate(
        "R-6.6.2.1-2",
        vec![header("begin='' bytes = '12'")]
    )));
    assert!(failed(&evaluate(
        "R-6.6.2.1-3",
        vec![header("begin='' encoding=\"UTF-8\"")]
    )));
    assert!(failed(&evaluate("R-6.6.2.1-4", vec![problem()])));
    // ISO 19005-3 §6.6.2.1: well-formed XML 1.0, so a packet that reads
    // only after repair fails (veraPDF passes it).
    let repaired = XmpPacket {
        repaired: true,
        ..good()
    };
    assert!(failed(&evaluate("R-6.6.2.1-4", vec![main(repaired)])));
    // A packet that does not read has no header attributes, and no encoding.
    assert_eq!(
        evaluate("R-6.6.2.1-2", vec![problem()]),
        RuleOutcome::Passed
    );
    assert!(failed(&evaluate("R-6.6.2.1-5", vec![problem()])));
    let latin = XmpPacket {
        encoding: "ISO-8859-1",
        ..good()
    };
    assert!(failed(&evaluate("R-6.6.2.1-5", vec![main(latin)])));
    assert_eq!(evaluate("R-6.6.2.1-4", vec![]), RuleOutcome::NotApplicable);
}

#[test]
fn identification() {
    for id in [
        "R-6.6.4-1",
        "R-6.6.4-2",
        "R-6.6.4-3",
        "R-6.6.4-4",
        "R-6.6.4-5",
    ] {
        assert_eq!(
            evaluate(id, vec![main(good())]),
            RuleOutcome::Passed,
            "{id}"
        );
    }
    // amd and corr are absent: their prefix rules have no subject.
    assert_eq!(
        evaluate("R-6.6.4-6", vec![main(good())]),
        RuleOutcome::NotApplicable
    );
    let with = |properties| main(packet("", properties));
    assert!(failed(&evaluate("R-6.6.4-1", vec![with(Vec::new())])));
    assert!(failed(&evaluate("R-6.6.4-1", vec![problem()])));
    assert!(failed(&evaluate(
        "R-6.6.4-2",
        vec![with(vec![id("part", "1", Some("pdfaid"))])]
    )));
    assert!(failed(&evaluate(
        "R-6.6.4-3",
        vec![with(vec![
            id("part", "3", None),
            id("conformance", "C", None)
        ])]
    )));
    assert!(failed(&evaluate(
        "R-6.6.4-4",
        vec![with(vec![id("part", "3", Some("a"))])]
    )));
    assert_eq!(
        evaluate("R-6.6.4-4", vec![with(vec![id("part", "3", None)])]),
        RuleOutcome::Passed
    );
    assert!(failed(&evaluate(
        "R-6.6.4-7",
        vec![with(vec![id("corr", "1", Some("x"))])]
    )));
    // Without the Catalog's packet there is nothing to identify.
    let page = XmpPacketFact {
        catalog: false,
        ..main(packet("", Vec::new()))
    };
    assert_eq!(
        evaluate("R-6.6.4-1", vec![page]),
        RuleOutcome::NotApplicable
    );
}
