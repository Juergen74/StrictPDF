//! ISO 19005-3 §6.2.3: output intents.

use strictpdf_core::IncompleteReason;
use strictpdf_verification::{
    EvidenceRequest, EvidenceSet, FactKind, IntentSubtype, OutputIntentFact, OutputProfile,
};

use super::each;
use crate::{Clause, Rule, RuleId, RuleOutcome, Violation};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Not applicable when no intent has a profile; otherwise `outcome`.
fn needs_profile(evidence: &EvidenceSet, outcome: RuleOutcome) -> RuleOutcome {
    let Some(facts) = evidence.output_intents.as_ref() else {
        return outcome;
    };
    let any = facts.observations.iter().any(|o| o.fact.profile.is_some());
    match outcome {
        RuleOutcome::Passed | RuleOutcome::NotApplicable
            if !any && facts.completeness.is_complete() =>
        {
            RuleOutcome::NotApplicable
        }
        outcome => outcome,
    }
}

/// R-6.2.3-1: an output profile is an output (`prtr`) or monitor (`mntr`)
/// profile for RGB, CMYK or Gray data, ICC version 4 or earlier.
#[derive(Debug)]
pub(crate) struct OutputProfileHeader;

impl Rule for OutputProfileHeader {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.3-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.3")
    }

    fn description(&self) -> &'static str {
        "An output intent's ICC profile is a printer or monitor profile for RGB, CMYK or Gray, version 4 or earlier."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::OutputIntents)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let outcome = each(evidence.output_intents.as_ref(), |intent| {
            let Some(OutputProfile::Stream { reference, header }) = &intent.profile else {
                return None;
            };
            let class = matches!(&header.device_class, b"prtr" | b"mntr");
            let space = matches!(&header.colour_space, b"RGB " | b"CMYK" | b"GRAY");
            let version = header.version[0] < 5;
            (!(class && space && version)).then(|| {
                format!(
                    "output profile {} {}: class '{}', colour space '{}', version {}",
                    reference.num,
                    reference.generation,
                    text(&header.device_class),
                    text(&header.colour_space),
                    header.version[0]
                )
            })
        });
        needs_profile(evidence, outcome)
    }
}

/// R-6.2.3-2: every output intent with a profile uses the same indirect
/// profile stream.
#[derive(Debug)]
pub(crate) struct SharedOutputProfile;

impl Rule for SharedOutputProfile {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.3-2")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.3")
    }

    fn description(&self) -> &'static str {
        "All output intents with a destination profile share the same indirect profile stream."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::OutputIntents)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let Some(facts) = evidence.output_intents.as_ref() else {
            return each::<OutputIntentFact>(None, |_| None);
        };
        let mut first = None;
        let mut violations = Vec::new();
        for observation in &facts.observations {
            match &observation.fact.profile {
                Some(OutputProfile::Stream { reference, .. }) => match first {
                    None => first = Some(*reference),
                    Some(first) if first != *reference => violations.push(Violation::new(
                        format!(
                            "output intent {} uses profile {} {}, another uses {} {}",
                            observation.fact.index,
                            reference.num,
                            reference.generation,
                            first.num,
                            first.generation
                        ),
                        observation.provenance,
                    )),
                    Some(_) => {}
                },
                Some(_) => violations.push(Violation::new(
                    format!(
                        "output intent {}: DestOutputProfile is not an indirect stream",
                        observation.fact.index
                    ),
                    observation.provenance,
                )),
                None => {}
            }
        }
        if !violations.is_empty() {
            return RuleOutcome::Failed(violations);
        }
        needs_profile(evidence, each(Some(facts), |_| None))
    }
}

/// R-6.2.3-3: a `GTS_PDFX` output intent has no `/DestOutputProfileRef`.
#[derive(Debug)]
pub(crate) struct NoPdfxProfileRef;

impl Rule for NoPdfxProfileRef {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.3-3")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.3")
    }

    fn description(&self) -> &'static str {
        "A GTS_PDFX output intent does not contain DestOutputProfileRef."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::OutputIntents)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let outcome = each(evidence.output_intents.as_ref(), |intent| {
            (intent.subtype == IntentSubtype::Name(b"GTS_PDFX".to_vec()) && intent.profile_ref)
                .then(|| {
                    format!(
                        "GTS_PDFX output intent {} contains DestOutputProfileRef",
                        intent.index
                    )
                })
        });
        // An intent without a readable /S may be a GTS_PDFX one.
        let unknown = evidence.output_intents.as_ref().is_some_and(|f| {
            f.observations
                .iter()
                .any(|o| o.fact.profile_ref && !matches!(o.fact.subtype, IntentSubtype::Name(_)))
        });
        match outcome {
            RuleOutcome::Passed if unknown => {
                RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
                    feature: "output intent with DestOutputProfileRef and no readable S",
                })
            }
            outcome => outcome,
        }
    }
}
