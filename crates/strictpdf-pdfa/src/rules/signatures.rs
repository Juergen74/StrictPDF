//! ISO 19005-3 §6.1.12 and §6.4.3: permissions and digital signatures.

use strictpdf_core::{Completeness, IncompleteReason};
use strictpdf_verification::{
    EvidenceRequest, ExpectedByteRange, FactKind, Facts, PkcsData, SignatureFact,
};

use super::{each, only_if};
use crate::RuleOutcome;

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub(super) fn signature(fact: &SignatureFact) -> String {
    match fact.object {
        Some(object) => format!("signature {} {}", object.num, object.generation),
        None => "direct signature dictionary".to_owned(),
    }
}

/// Keys a permissions dictionary may have (ISO 32000-1 Table 258).
const PERMISSION_KEYS: [&[u8]; 2] = [b"UR3", b"DocMDP"];
/// Keys a signature reference dictionary must not have beside DocMDP
/// permissions.
const DIGEST_KEYS: [&[u8]; 3] = [b"DigestLocation", b"DigestMethod", b"DigestValue"];

rule!(
    /// R-6.1.12-1: the permissions dictionary has only UR3 and DocMDP.
    PermissionKeys,
    "R-6.1.12-1",
    "6.1.12",
    "The permissions dictionary contains no keys other than UR3 and DocMDP.",
    EvidenceRequest::of(FactKind::Permissions),
    |evidence| each(evidence.permissions.as_ref(), |perms| {
        let extra: Vec<String> = perms
            .keys
            .iter()
            .filter(|k| !PERMISSION_KEYS.contains(&k.as_slice()))
            .map(|k| format!("/{}", text(k)))
            .collect();
        (!extra.is_empty()).then(|| format!("permissions dictionary has {}", extra.join(", ")))
    })
);

rule!(
    /// R-6.1.12-2: with DocMDP permissions, signature references have no
    /// DigestLocation, DigestMethod or DigestValue.
    SignatureReferenceDigests,
    "R-6.1.12-2",
    "6.1.12",
    "If the permissions dictionary contains DocMDP, signature reference dictionaries contain no DigestLocation, DigestMethod or DigestValue.",
    EvidenceRequest::of(FactKind::Permissions).with(FactKind::Signatures),
    |evidence| {
        let doc_mdp = evidence.permissions.as_ref().map(|p| {
            (
                p.observations
                    .iter()
                    .any(|o| o.fact.keys.iter().any(|k| k == b"DocMDP")),
                p.completeness.clone(),
            )
        });
        let signatures = evidence.signatures.as_ref();
        let has_digest = |keys: &Vec<Vec<u8>>| {
            keys.iter()
                .filter(|k| DIGEST_KEYS.contains(&k.as_slice()))
                .map(|k| format!("/{}", text(k)))
                .collect::<Vec<_>>()
        };
        let outcome = each(signatures, |fact| {
            let digests: Vec<String> = fact.references.iter().flat_map(has_digest).collect();
            if digests.is_empty() {
                return None;
            }
            match &doc_mdp {
                Some((true, _)) => Some(format!(
                    "{} has a signature reference with {} beside DocMDP permissions",
                    signature(fact),
                    digests.join(", ")
                )),
                _ => None,
            }
        });
        // Without knowing whether DocMDP is present, digest keys leave
        // the rule undecided.
        let digests_anywhere = signatures.is_some_and(|s| {
            s.observations
                .iter()
                .any(|o| o.fact.references.iter().any(|r| !has_digest(r).is_empty()))
        });
        let outcome = match (&doc_mdp, outcome) {
            (Some((false, Completeness::Incomplete(reason))), outcome)
                if digests_anywhere && outcome.is_satisfied() =>
            {
                RuleOutcome::Indeterminate(reason.clone())
            }
            (None, outcome) if digests_anywhere && outcome.is_satisfied() => {
                RuleOutcome::Indeterminate(IncompleteReason::Unsupported {
                    feature: "evidence was not collected",
                })
            }
            (_, outcome) => outcome,
        };
        only_if(signatures, |fact| !fact.references.is_empty(), outcome)
    }
);

/// Outcome over every signature: `check` gives a problem, or `None` to
/// pass, or `Err` when the signature leaves the rule undecided.
fn per_signature(
    facts: Option<&Facts<SignatureFact>>,
    subject: impl Fn(&SignatureFact) -> bool,
    check: impl Fn(&SignatureFact) -> Result<Option<String>, &'static str>,
) -> RuleOutcome {
    let undecided = facts.and_then(|f| {
        f.observations
            .iter()
            .filter(|o| subject(&o.fact))
            .find_map(|o| check(&o.fact).err())
    });
    let outcome = each(facts, |fact| {
        if !subject(fact) {
            return None;
        }
        check(fact).ok().flatten()
    });
    let outcome = match (outcome, undecided) {
        (outcome, Some(feature)) if outcome.is_satisfied() => {
            RuleOutcome::Indeterminate(IncompleteReason::Unsupported { feature })
        }
        (outcome, _) => outcome,
    };
    only_if(facts, subject, outcome)
}

rule!(
    /// R-6.4.3-1: the ByteRange covers the whole file but the signature.
    ByteRangeCoversFile,
    "R-6.4.3-1",
    "6.4.3",
    "A signature's ByteRange covers the entire file except the Contents string.",
    EvidenceRequest::of(FactKind::Signatures),
    |evidence| per_signature(
        evidence.signatures.as_ref(),
        |_| true,
        |fact| {
            let (range, end_of_line, at_file_end) = match &fact.expected {
                ExpectedByteRange::Located {
                    range,
                    end_of_line,
                    at_file_end,
                } => (range, *end_of_line, *at_file_end),
                ExpectedByteRange::NoContents => {
                    return Ok(Some(format!("{} has no Contents string", signature(fact))));
                }
                ExpectedByteRange::Compressed => {
                    return Err("a signature dictionary in an object stream");
                }
                _ => return Err("an unknown signature location"),
            };
            let Some(declared) = fact.byte_range else {
                return Ok(Some(format!(
                    "{} has no ByteRange of four integers",
                    signature(fact)
                )));
            };
            let declared = declared.map(|n| u64::try_from(n).ok());
            let first_three = (0..3).all(|i| declared[i] == Some(range[i]));
            let last = declared[3].is_some_and(|n| {
                if at_file_end {
                    n == range[3]
                } else {
                    n <= range[3] && n >= range[3].saturating_sub(end_of_line)
                }
            });
            Ok((!(first_three && last)).then(|| {
                format!(
                    "{} ByteRange {:?} does not cover the file; expected {:?}",
                    signature(fact),
                    fact.byte_range.unwrap_or_default(),
                    range
                )
            }))
        }
    )
);

rule!(
    /// R-6.4.3-2: the PKCS #7 data includes the signing certificate.
    SigningCertificate,
    "R-6.4.3-2",
    "6.4.3",
    "A signature's PKCS #7 data includes at least one X.509 certificate.",
    EvidenceRequest::of(FactKind::Signatures),
    |evidence| per_signature(
        evidence.signatures.as_ref(),
        |fact| fact.contents.is_some(),
        |fact| Ok(match fact.contents {
            Some(PkcsData::Parsed { certificates, .. }) if certificates > 0 => None,
            Some(PkcsData::Parsed { .. }) => Some(format!(
                "{} PKCS #7 data has no certificate",
                signature(fact)
            )),
            _ => Some(format!(
                "{} Contents is not readable PKCS #7 data",
                signature(fact)
            )),
        })
    )
);

rule!(
    /// R-6.4.3-3: the PKCS #7 data has exactly one SignerInfo.
    SingleSigner,
    "R-6.4.3-3",
    "6.4.3",
    "A signature's PKCS #7 data contains exactly one SignerInfo.",
    EvidenceRequest::of(FactKind::Signatures),
    |evidence| per_signature(
        evidence.signatures.as_ref(),
        |fact| fact.contents.is_some(),
        |fact| Ok(match fact.contents {
            Some(PkcsData::Parsed {
                signer_infos: 1, ..
            }) => None,
            Some(PkcsData::Parsed { signer_infos, .. }) => Some(format!(
                "{} PKCS #7 data has {signer_infos} SignerInfos",
                signature(fact)
            )),
            _ => Some(format!(
                "{} Contents is not readable PKCS #7 data",
                signature(fact)
            )),
        })
    )
);
