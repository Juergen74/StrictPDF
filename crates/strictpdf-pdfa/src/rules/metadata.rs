//! ISO 19005-3 §6.6: metadata.

use strictpdf_core::IncompleteReason;
use strictpdf_verification::{
    CatalogMetadataFact, EvidenceRequest, EvidenceSet, FactKind, XmpNode, XmpPacket, XmpPacketFact,
    XmpReading,
};

use super::file_structure::outcome;
use super::{complete, each, only_if};
use crate::{Clause, Rule, RuleId, RuleOutcome, Violation};

/// R-6.6.2.1-1: the Catalog has a `/Metadata` stream.
#[derive(Debug)]
pub(crate) struct CatalogMetadataPresent;

impl Rule for CatalogMetadataPresent {
    fn id(&self) -> RuleId {
        RuleId("R-6.6.2.1-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.6.2.1")
    }

    fn description(&self) -> &'static str {
        "The document Catalog has a Metadata entry that is a stream."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::CatalogMetadata)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let facts = match complete(evidence.catalog_metadata.as_ref()) {
            Ok(facts) => facts,
            Err(outcome) => return outcome,
        };
        let mut violations = Vec::new();
        for observation in &facts.observations {
            let message = match &observation.fact {
                CatalogMetadataFact::Stream { .. } => continue,
                // Two values and no rule for choosing one: not a confirmed
                // absence.
                CatalogMetadataFact::Duplicate => {
                    return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
                        feature: "duplicate Catalog Metadata key",
                    });
                }
                CatalogMetadataFact::Absent => "the Catalog has no Metadata entry",
                CatalogMetadataFact::Null(_) => {
                    "the Catalog's Metadata entry is null or refers to no object"
                }
                CatalogMetadataFact::NotAStream { .. } => {
                    "the Catalog's Metadata entry is not a stream"
                }
                _ => "the Catalog's Metadata entry could not be classified",
            };
            violations.push(Violation::new(message, observation.provenance));
        }
        outcome(violations, facts.observations.is_empty())
    }
}

const PACKETS: EvidenceRequest = EvidenceRequest::of(FactKind::XmpPackets);
const PDFA_ID: &str = "http://www.aiim.org/pdfa/ns/id/";

fn stream(fact: &XmpPacketFact) -> String {
    format!(
        "metadata stream {} {}",
        fact.stream.num, fact.stream.generation
    )
}

fn packet(fact: &XmpPacketFact) -> Option<&XmpPacket> {
    match &fact.reading {
        XmpReading::Packet(packet) => Some(packet),
        _ => None,
    }
}

/// The Catalog's packet when it has PDF/A identification properties.
fn identification(fact: &XmpPacketFact) -> Option<&XmpPacket> {
    packet(fact).filter(|p| fact.catalog && p.properties.iter().any(|q| q.namespace == PDFA_ID))
}

/// `check` on the identification; not applicable without one.
fn on_identification(
    evidence: &EvidenceSet,
    check: impl Fn(&XmpPacketFact, &XmpPacket) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.xmp_packets.as_ref();
    let outcome = each(facts, |f| identification(f).and_then(|p| check(f, p)));
    only_if(facts, |f| identification(f).is_some(), outcome)
}

fn identification_property<'f>(fact: &'f XmpPacketFact, name: &str) -> Option<&'f XmpNode> {
    identification(fact).and_then(|p| p.property(PDFA_ID, name))
}

/// The prefix rule for the identification property `name`; not
/// applicable when the property is absent.
fn prefix(evidence: &EvidenceSet, name: &'static str) -> RuleOutcome {
    let facts = evidence.xmp_packets.as_ref();
    let outcome = each(facts, |f| {
        let prefix = identification_property(f, name)?.prefix.as_deref()?;
        (prefix != "pdfaid").then(|| format!("{}: pdfaid:{name} has prefix {prefix}", stream(f)))
    });
    only_if(
        facts,
        |f| identification_property(f, name).is_some(),
        outcome,
    )
}

rule!(
    /// R-6.6.2.1-2: the packet header has no `bytes` attribute.
    PacketBytes,
    "R-6.6.2.1-2",
    "6.6.2.1",
    "The xpacket header of an XMP packet has no bytes attribute.",
    PACKETS,
    |evidence| each(evidence.xmp_packets.as_ref(), |f| {
        packet(f)?
            .header_attribute("bytes")
            .map(|_| format!("{}: the packet header has a bytes attribute", stream(f)))
    })
);

rule!(
    /// R-6.6.2.1-3: the packet header has no `encoding` attribute.
    PacketEncodingAttribute,
    "R-6.6.2.1-3",
    "6.6.2.1",
    "The xpacket header of an XMP packet has no encoding attribute.",
    PACKETS,
    |evidence| each(evidence.xmp_packets.as_ref(), |f| {
        packet(f)?
            .header_attribute("encoding")
            .map(|_| format!("{}: the packet header has an encoding attribute", stream(f)))
    })
);

rule!(
    /// R-6.6.2.1-4: the packet is well-formed XMP. A packet that reads
    /// only after veraPDF's lenient repair (stray bytes, control
    /// characters, a wrong declared encoding) is not well-formed XML 1.0,
    /// which ISO 19005-3 §6.6.2.1 requires; veraPDF passes it.
    PacketSerialization,
    "R-6.6.2.1-4",
    "6.6.2.1",
    "An XMP packet is well-formed XML in the RDF serialization of XMP.",
    PACKETS,
    |evidence| each(evidence.xmp_packets.as_ref(), |f| match &f.reading {
        XmpReading::Problem { detail, .. } => Some(format!("{}: {detail}", stream(f))),
        XmpReading::Packet(p) if p.repaired => Some(format!(
            "{}: the packet is not well-formed XML in its encoding (it reads only with bytes or characters replaced)",
            stream(f)
        )),
        _ => None,
    })
);

rule!(
    /// R-6.6.2.1-5: the packet is encoded in UTF-8. As in veraPDF, a packet
    /// that does not read, or has no RDF, establishes no encoding.
    PacketUtf8,
    "R-6.6.2.1-5",
    "6.6.2.1",
    "An XMP packet is encoded in UTF-8.",
    PACKETS,
    |evidence| each(evidence.xmp_packets.as_ref(), |f| match &f.reading {
        XmpReading::Packet(p) if p.has_rdf && p.encoding == "UTF-8" => None,
        XmpReading::Packet(p) if p.has_rdf => {
            Some(format!(
                "{}: the packet is encoded in {}",
                stream(f),
                p.encoding
            ))
        }
        XmpReading::Packet(_) => Some(format!(
            "{}: the packet has no RDF, so no encoding is established",
            stream(f)
        )),
        _ => Some(format!(
            "{}: the packet does not read, so no encoding is established",
            stream(f)
        )),
    })
);

rule!(
    /// R-6.6.4-1: the Catalog's packet identifies the PDF/A part.
    HasIdentification,
    "R-6.6.4-1",
    "6.6.4",
    "The document's XMP metadata contains PDF/A identification properties.",
    PACKETS,
    |evidence| {
        let facts = evidence.xmp_packets.as_ref();
        let outcome = each(facts, |f| {
            if !f.catalog || identification(f).is_some() {
                return None;
            }
            Some(match packet(f) {
                Some(_) => format!(
                    "{}: no property in the PDF/A identification schema",
                    stream(f)
                ),
                None => format!(
                    "{}: the packet does not read, so it has no identification",
                    stream(f)
                ),
            })
        });
        only_if(facts, |f| f.catalog, outcome)
    }
);

rule!(
    /// R-6.6.4-2: `pdfaid:part` is 3.
    IdentificationPart,
    "R-6.6.4-2",
    "6.6.4",
    "The PDF/A identification part is 3.",
    PACKETS,
    |evidence| on_identification(evidence, |f, p| {
        let part = p.property(PDFA_ID, "part").and_then(|n| n.text());
        (part.and_then(|t| t.parse::<i32>().ok()) != Some(3)).then(|| match part {
            Some(text) => format!("{}: pdfaid:part is {text}", stream(f)),
            None => format!("{}: pdfaid:part is missing or not simple", stream(f)),
        })
    })
);

rule!(
    /// R-6.6.4-3: `pdfaid:conformance` is A, B or U.
    IdentificationConformance,
    "R-6.6.4-3",
    "6.6.4",
    "The PDF/A identification conformance level is A, B or U.",
    PACKETS,
    |evidence| on_identification(evidence, |f, p| {
        let level = p.property(PDFA_ID, "conformance").and_then(|n| n.text());
        (!matches!(level, Some("A" | "B" | "U"))).then(|| match level {
            Some(text) => format!("{}: pdfaid:conformance is {text}", stream(f)),
            None => format!("{}: pdfaid:conformance is missing or not simple", stream(f)),
        })
    })
);

rule!(
    /// R-6.6.4-4: `part` is written with the `pdfaid` prefix.
    PartPrefix,
    "R-6.6.4-4",
    "6.6.4",
    "The part property uses the prefix pdfaid.",
    PACKETS,
    |evidence| prefix(evidence, "part")
);

rule!(
    /// R-6.6.4-5: `conformance` is written with the `pdfaid` prefix.
    ConformancePrefix,
    "R-6.6.4-5",
    "6.6.4",
    "The conformance property uses the prefix pdfaid.",
    PACKETS,
    |evidence| prefix(evidence, "conformance")
);

rule!(
    /// R-6.6.4-6: `amd` is written with the `pdfaid` prefix.
    AmendmentPrefix,
    "R-6.6.4-6",
    "6.6.4",
    "The amd property uses the prefix pdfaid.",
    PACKETS,
    |evidence| prefix(evidence, "amd")
);

rule!(
    /// R-6.6.4-7: `corr` is written with the `pdfaid` prefix.
    CorrigendumPrefix,
    "R-6.6.4-7",
    "6.6.4",
    "The corr property uses the prefix pdfaid.",
    PACKETS,
    |evidence| prefix(evidence, "corr")
);
