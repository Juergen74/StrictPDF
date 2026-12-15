//! ISO 19005-3 §6.1.7: streams.

use strictpdf_verification::{
    CryptFilterName, DeclaredFilters, Eol, EvidenceRequest, EvidenceSet, FactKind, StructuralDefect,
};

use super::{all_of, each, stopped_at};
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// R-6.1.7.1-1: `/Length` equals the bytes between the EOL after `stream`
/// and the EOL before `endstream`.
#[derive(Debug)]
pub(crate) struct StreamLength;

impl Rule for StreamLength {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.7.1-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.7.1")
    }

    fn description(&self) -> &'static str {
        "The Length of a stream matches the bytes between the EOL after stream and the EOL before endstream."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::StreamFraming).with(FactKind::ParseStop)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        all_of([
            each(evidence.stream_framing.as_ref(), |fact| {
                let measured = fact.measured_length();
                (measured != fact.declared_length).then(|| {
                    format!(
                        "stream {} {}: Length is {}, the data before the EOL preceding endstream has {measured} bytes",
                        fact.object.num, fact.object.generation, fact.declared_length
                    )
                })
            }),
            stopped_at(evidence, &[StructuralDefect::StreamLength]),
        ])
    }
}

/// R-6.1.7.1-2: `stream` is followed by CR LF or LF, and `endstream` is
/// preceded by an EOL marker that is not part of the data `/Length`
/// counts (as veraPDF and 0.8 read it: Isartor 6-1-7-t03).
#[derive(Debug)]
pub(crate) struct StreamKeywords;

impl Rule for StreamKeywords {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.7.1-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.7.1")
    }

    fn description(&self) -> &'static str {
        "The stream keyword is followed by CR LF or LF, and endstream is preceded by an EOL marker."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::StreamFraming).with(FactKind::ParseStop)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let framing = each(evidence.stream_framing.as_ref(), |fact| {
            let what = if fact.keyword_eol == Eol::Cr {
                "the stream keyword is followed by CR alone"
            } else if fact.eol_after_data.is_none() {
                "endstream is not preceded by an EOL marker after the data"
            } else {
                return None;
            };
            Some(format!(
                "stream {} {}: {what}",
                fact.object.num, fact.object.generation
            ))
        });
        all_of([
            framing,
            stopped_at(
                evidence,
                &[
                    StructuralDefect::StreamKeywordEol,
                    StructuralDefect::EndstreamEol,
                ],
            ),
        ])
    }
}

/// R-6.1.7.1-3: no `/F`, `/FFilter` or `/FDecodeParms` in a stream
/// dictionary. `/FDecodeParams`, the spelling ISO 19005-3 prints, is
/// checked too (DESIGN_RATIONALE §3).
#[derive(Debug)]
pub(crate) struct NoExternalStreams;

impl Rule for NoExternalStreams {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.7.1-3")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.7.1")
    }

    fn description(&self) -> &'static str {
        "A stream dictionary does not contain the F, FFilter or FDecodeParms keys."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::StreamDeclarations)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        each(evidence.stream_declarations.as_ref(), |fact| {
            let keys: Vec<String> = fact
                .external
                .iter()
                .filter(|k| !k.null)
                .map(|k| String::from_utf8_lossy(&k.key).into_owned())
                .collect();
            (!keys.is_empty()).then(|| {
                format!(
                    "stream {} {} has the key(s) {}",
                    fact.object.num,
                    fact.object.generation,
                    keys.join(", ")
                )
            })
        })
    }
}

/// The filters of ISO 32000-1 Table 6 other than LZWDecode and Crypt.
const PERMITTED_FILTERS: [&[u8]; 8] = [
    b"ASCIIHexDecode",
    b"ASCII85Decode",
    b"FlateDecode",
    b"RunLengthDecode",
    b"CCITTFaxDecode",
    b"JBIG2Decode",
    b"DCTDecode",
    b"JPXDecode",
];

/// R-6.1.7.2-1: only Table 6 filters, no LZWDecode, and Crypt only as the
/// Identity filter (in first position, ISO 32000-1 §7.4.10).
#[derive(Debug)]
pub(crate) struct StreamFilters;

impl Rule for StreamFilters {
    fn id(&self) -> RuleId {
        RuleId("R-6.1.7.2-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.7.2")
    }

    fn description(&self) -> &'static str {
        "Streams use only standard filters other than LZWDecode, and Crypt only with the Identity crypt filter."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::StreamDeclarations)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        each(evidence.stream_declarations.as_ref(), |fact| {
            let id = format!("stream {} {}", fact.object.num, fact.object.generation);
            let stages = match &fact.filters {
                DeclaredFilters::Stages(stages) => stages,
                DeclaredFilters::Malformed { detail } => {
                    return Some(format!(
                        "{id}: the filter declaration is malformed ({detail})"
                    ));
                }
                _ => {
                    return Some(format!(
                        "{id}: the filter declaration could not be classified"
                    ));
                }
            };
            let problems: Vec<String> = stages
                .iter()
                .filter_map(|stage| {
                    let name = String::from_utf8_lossy(&stage.name);
                    if PERMITTED_FILTERS.contains(&stage.name.as_slice()) {
                        return None;
                    }
                    if stage.name != b"Crypt" {
                        return Some(format!("{name} is not permitted"));
                    }
                    if stage.index > 0 {
                        return Some("Crypt is not the first filter".to_string());
                    }
                    match &stage.crypt {
                        Some(CryptFilterName::Default) => None,
                        Some(CryptFilterName::Named(n)) if n == b"Identity" => None,
                        Some(CryptFilterName::Named(n)) => Some(format!(
                            "Crypt uses the crypt filter {}, not Identity",
                            String::from_utf8_lossy(n)
                        )),
                        _ => Some("Crypt's /Name is not a name".to_string()),
                    }
                })
                .collect();
            (!problems.is_empty()).then(|| format!("{id}: {}", problems.join("; ")))
        })
    }
}
