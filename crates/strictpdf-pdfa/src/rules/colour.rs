//! ISO 19005-3 §6.2.3 and §6.2.4: output intents and the colour spaces
//! content uses.

use strictpdf_core::{Completeness, IncompleteReason, Provenance};
use strictpdf_verification::{
    ColourSource, ColourSpaceUse, DeviceFamily, EvidenceRequest, EvidenceSet, FactKind, Facts,
    IntentSubtype, ObjectShape, OutputIntentFact, OutputProfile, SpotColourFact, SpotSpace,
};

use super::{each, only_if};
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
            let (reference, header) = match &intent.profile {
                Some(OutputProfile::Stream { reference, header }) => (reference, header),
                // veraPDF's ICCProfile has no device class then.
                Some(OutputProfile::Unreadable { reference, detail }) => {
                    return Some(format!(
                        "output profile {} {}: no ICC header can be read ({detail})",
                        reference.num, reference.generation
                    ));
                }
                _ => return None,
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
                Some(
                    OutputProfile::Stream { reference, .. }
                    | OutputProfile::Unreadable { reference, .. },
                ) => match first {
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

/// The colour space of the PDF/A output intent's profile (the first
/// `GTS_PDFA1` intent with a profile). `Err` when the intents are unknown.
fn output_colour_space(evidence: &EvidenceSet) -> Result<Option<[u8; 4]>, IncompleteReason> {
    let Some(facts) = evidence.output_intents.as_ref() else {
        return Err(IncompleteReason::Unsupported {
            feature: "evidence was not collected",
        });
    };
    let found = facts
        .observations
        .iter()
        .find_map(|o| match (&o.fact.subtype, &o.fact.profile) {
            (IntentSubtype::Name(name), Some(OutputProfile::Stream { header, .. }))
                if name == b"GTS_PDFA1" =>
            {
                Some(Some(header.colour_space))
            }
            // A profile without a readable header has no colour space
            // (veraPDF's gOutputCS is null).
            (IntentSubtype::Name(name), Some(OutputProfile::Unreadable { .. }))
                if name == b"GTS_PDFA1" =>
            {
                Some(None)
            }
            _ => None,
        });
    match (&facts.completeness, found) {
        (_, Some(space)) => Ok(space),
        (Completeness::Complete, None) => Ok(None),
        (Completeness::Incomplete(reason), None) => Err(reason.clone()),
        _ => Err(IncompleteReason::Unsupported {
            feature: "unknown completeness",
        }),
    }
}

/// A device colour space use is allowed when `allowed` accepts the output
/// intent's colour space (§6.2.4.3).
fn device_rule(
    evidence: &EvidenceSet,
    family: DeviceFamily,
    allowed: fn(Option<[u8; 4]>) -> bool,
    needs: &'static str,
) -> RuleOutcome {
    let uses = evidence.colour_use.as_ref();
    let any = uses.is_some_and(|f| {
        f.observations
            .iter()
            .any(|o| o.fact.space == ColourSpaceUse::Device(family))
    });
    if !any {
        // No use: not applicable when complete, unknown otherwise.
        return match each(uses, |_| None) {
            RuleOutcome::Passed => RuleOutcome::NotApplicable,
            outcome => outcome,
        };
    }
    let output = match output_colour_space(evidence) {
        Ok(output) => output,
        Err(reason) => return RuleOutcome::Indeterminate(reason),
    };
    if allowed(output) {
        // Every use of the family is allowed; others are not this rule's.
        return match each(uses, |_| None) {
            RuleOutcome::NotApplicable => RuleOutcome::Passed,
            outcome => outcome,
        };
    }
    let output = output.map_or_else(
        || "no PDF/A output intent with a readable profile".to_owned(),
        |s| format!("an output intent profile for '{}'", text(&s)),
    );
    each(uses, |fact| {
        (fact.space == ColourSpaceUse::Device(family)).then(|| {
            if fact.source == ColourSource::Group {
                // A group's colour space is taken as written.
                format!("{family:?} is a transparency group's blending colour space with {output}")
            } else {
                format!("{family:?} device colour is used with {output}; it needs {needs}")
            }
        })
    })
}

macro_rules! device_rule {
    ($name:ident, $id:literal, $description:literal, $family:expr, $allowed:expr, $needs:literal) => {
        #[derive(Debug)]
        pub(crate) struct $name;

        impl Rule for $name {
            fn id(&self) -> RuleId {
                RuleId($id)
            }

            fn clause(&self) -> Clause {
                Clause("6.2.4.3")
            }

            fn description(&self) -> &'static str {
                $description
            }

            fn requires(&self) -> EvidenceRequest {
                EvidenceRequest::of(FactKind::ColourUse).with(FactKind::OutputIntents)
            }

            fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
                device_rule(evidence, $family, $allowed, $needs)
            }
        }
    };
}

device_rule!(
    DeviceRgb,
    "R-6.2.4.3-2",
    "DeviceRGB is used only with an RGB PDF/A output intent or a DefaultRGB colour space.",
    DeviceFamily::Rgb,
    |space| space == Some(*b"RGB "),
    "an RGB output intent or DefaultRGB"
);

device_rule!(
    DeviceCmyk,
    "R-6.2.4.3-3",
    "DeviceCMYK is used only with a CMYK PDF/A output intent or a DefaultCMYK colour space.",
    DeviceFamily::Cmyk,
    |space| space == Some(*b"CMYK"),
    "a CMYK output intent or DefaultCMYK"
);

device_rule!(
    DeviceGray,
    "R-6.2.4.3-4",
    "DeviceGray is used only with a PDF/A output intent or a DefaultGray colour space.",
    DeviceFamily::Gray,
    |space| space.is_some(),
    "an output intent or DefaultGray"
);

/// R-6.2.4.2-1: the profile of an ICCBased space in use is an input,
/// display, output or colour space profile for RGB, CMYK, Gray or Lab
/// data, ICC version 4 or earlier.
#[derive(Debug)]
pub(crate) struct InputProfileHeader;

impl Rule for InputProfileHeader {
    fn id(&self) -> RuleId {
        RuleId("R-6.2.4.2-1")
    }

    fn clause(&self) -> Clause {
        Clause("6.2.4.2")
    }

    fn description(&self) -> &'static str {
        "An ICCBased colour space's profile is a scnr, mntr, prtr or spac profile for RGB, CMYK, Gray or Lab, version 4 or earlier."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::ColourUse)
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        let any = evidence.colour_use.as_ref().is_some_and(|f| {
            f.observations
                .iter()
                .any(|o| matches!(o.fact.space, ColourSpaceUse::IccBased { .. }))
        });
        let outcome = each(evidence.colour_use.as_ref(), |fact| {
            let ColourSpaceUse::IccBased {
                profile, header, ..
            } = &fact.space
            else {
                return None;
            };
            let class = matches!(&header.device_class, b"prtr" | b"mntr" | b"scnr" | b"spac");
            let space = matches!(&header.colour_space, b"RGB " | b"CMYK" | b"GRAY" | b"Lab ");
            (!(class && space && header.version[0] < 5)).then(|| {
                format!(
                    "ICC profile {} {}: class '{}', colour space '{}', version {}",
                    profile.num,
                    profile.generation,
                    text(&header.device_class),
                    text(&header.colour_space),
                    header.version[0]
                )
            })
        });
        match outcome {
            RuleOutcome::Passed if !any => RuleOutcome::NotApplicable,
            outcome => outcome,
        }
    }
}

/// Process colorant names a DeviceN space may use without describing them
/// (as veraPDF reads ISO 19005-3 §6.2.4.4), and `None`.
const UNDESCRIBED_COLORANTS: [&[u8]; 5] = [b"Cyan", b"Magenta", b"Yellow", b"Black", b"None"];

rule!(
    /// R-6.2.4.4-1: every spot colorant of a DeviceN space has a
    /// `/Colorants` entry (or is a `/Process` component).
    DeviceNColorants,
    "R-6.2.4.4-1",
    "6.2.4.4",
    "Every spot colorant of a DeviceN colour space has an entry in its Colorants dictionary.",
    EvidenceRequest::of(FactKind::SpotColours),
    |evidence| {
        let facts = evidence.spot_colours.as_ref();
        let outcome = each(facts, |fact| {
            let SpotSpace::DeviceN {
                colorants,
                described,
                ..
            } = &fact.space
            else {
                return None;
            };
            let missing: Vec<String> = colorants
                .iter()
                .filter(|c| {
                    !UNDESCRIBED_COLORANTS.contains(&c.as_slice()) && !described.contains(c)
                })
                .map(|c| format!("/{}", text(c)))
                .collect();
            (!missing.is_empty()).then(|| {
                format!(
                    "DeviceN colorants without a Colorants entry: {}",
                    missing.join(", ")
                )
            })
        });
        only_if(
            facts,
            |fact: &SpotColourFact| matches!(fact.space, SpotSpace::DeviceN { .. }),
            outcome,
        )
    }
);

rule!(
    /// R-6.2.4.4-2: Separation spaces of the same name have the same
    /// alternate space and tint transform, compared as PDF objects.
    SeparationConsistency,
    "R-6.2.4.4-2",
    "6.2.4.4",
    "All Separation colour spaces with the same name have the same alternate space and tint transform.",
    EvidenceRequest::of(FactKind::SpotColours),
    |evidence| separation_consistency(evidence.spot_colours.as_ref())
);

type Definition<'f> = (&'f Option<ObjectShape>, &'f Option<ObjectShape>);

/// What one Separation name was seen with.
struct SeparationName<'f> {
    name: &'f [u8],
    /// The first definition that could be read.
    first: Option<Definition<'f>>,
    /// Where the name was first seen, or first seen with another
    /// definition.
    at: Provenance,
    unread: bool,
    inconsistent: bool,
}

fn separation_consistency(facts: Option<&Facts<SpotColourFact>>) -> RuleOutcome {
    let Some(facts) = facts else {
        return each::<SpotColourFact>(None, |_| None);
    };
    let mut names: Vec<SeparationName<'_>> = Vec::new();
    for observation in &facts.observations {
        let SpotSpace::Separation {
            name,
            alternate,
            tint_transform,
        } = &observation.fact.space
        else {
            continue;
        };
        let index = match names.iter().position(|n| n.name == name.as_slice()) {
            Some(index) => index,
            None => {
                names.push(SeparationName {
                    name,
                    first: None,
                    at: observation.provenance,
                    unread: false,
                    inconsistent: false,
                });
                names.len() - 1
            }
        };
        let entry = &mut names[index];
        if alternate.is_none() || tint_transform.is_none() {
            entry.unread = true;
            continue;
        }
        match entry.first {
            None => entry.first = Some((alternate, tint_transform)),
            Some(first) if first != (alternate, tint_transform) && !entry.inconsistent => {
                entry.inconsistent = true;
                entry.at = observation.provenance;
            }
            Some(_) => {}
        }
    }
    let violations: Vec<Violation> = names
        .iter()
        .filter(|n| n.inconsistent)
        .map(|n| {
            Violation::new(
                format!(
                    "Separation /{} is defined with different alternate spaces or tint transforms",
                    text(n.name)
                ),
                n.at,
            )
        })
        .collect();
    if !violations.is_empty() {
        return RuleOutcome::Failed(violations);
    }
    if names.iter().any(|n| n.unread) {
        return RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
            feature: "a Separation definition StrictPDF could not read",
        });
    }
    match &facts.completeness {
        Completeness::Incomplete(reason) => RuleOutcome::Indeterminate(reason.clone()),
        _ if names.is_empty() => RuleOutcome::NotApplicable,
        _ => RuleOutcome::Passed,
    }
}

rule!(
    /// R-6.1.13-9: a DeviceN space has at most 32 colourants.
    DeviceNComponentLimit,
    "R-6.1.13-9",
    "6.1.13",
    "A DeviceN colour space has no more than 32 colourants.",
    EvidenceRequest::of(FactKind::SpotColours),
    |evidence| {
        let facts = evidence.spot_colours.as_ref();
        let outcome = each(facts, |fact| match &fact.space {
            SpotSpace::DeviceN { components, .. } if *components > 32 => {
                Some(format!("DeviceN colour space has {components} colourants"))
            }
            _ => None,
        });
        only_if(
            facts,
            |fact: &SpotColourFact| matches!(fact.space, SpotSpace::DeviceN { .. }),
            outcome,
        )
    }
);

rule!(
    /// R-6.2.10-2: without a PDF/A output intent, a page that paints with
    /// transparency names a blending colour space in its `/Group`.
    PageGroupColourSpace,
    "R-6.2.10-2",
    "6.2.10",
    "Without a PDF/A output intent, every page with transparency has a group colour space.",
    EvidenceRequest::of(FactKind::PageTransparency).with(FactKind::OutputIntents),
    |evidence| {
        let pages = evidence.page_transparency.as_ref();
        match output_colour_space(evidence) {
            Ok(Some(_)) => each(pages, |_| None),
            output => {
                let outcome = each(pages, |page| {
                    (page.transparency && !page.group_colour_space).then(|| {
                        format!(
                            "page {} paints with transparency, has no group colour space and the file no PDF/A output intent",
                            page.page + 1
                        )
                    })
                });
                match (output, outcome) {
                    (Err(reason), RuleOutcome::Failed(_)) => RuleOutcome::Indeterminate(reason),
                    (_, outcome) => outcome,
                }
            }
        }
    }
);

rule!(
    /// R-6.2.4.2-2: an ICCBased CMYK space painted with overprinting on
    /// has overprint mode 0.
    CmykOverprintMode,
    "R-6.2.4.2-2",
    "6.2.4.2",
    "Overprint mode is 0 where an ICCBased CMYK colour space is painted with overprinting.",
    EvidenceRequest::of(FactKind::CmykOverprint),
    |evidence| each(evidence.cmyk_overprint.as_ref(), |f| {
        (f.overprint && f.mode != 0).then(|| {
            format!(
                "ICCBased CMYK {} with overprinting and overprint mode {}",
                if f.stroke { "stroke" } else { "fill" },
                f.mode
            )
        })
    })
);
