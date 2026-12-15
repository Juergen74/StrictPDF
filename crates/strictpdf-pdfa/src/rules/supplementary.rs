//! Supplementary checks: requirements of the standards that the pinned
//! veraPDF profile does not test. Their ids name the ISO clause
//! (DESIGN_RATIONALE §3). They never count as profile rules, but a
//! confirmed violation makes the file non-compliant like any other.

use strictpdf_verification::{
    AssociatedFileMarkFact, EmbeddedFileFact, EmbeddedFileParams, EvidenceRequest, EvidenceSet,
    FactKind, FontFact, GlyphFact, JpxData, MarkProperty, PkcsData, SignatureFact, XObjectFact,
};

use super::{each, fonts, graphics, only_if, signatures};
use crate::{Clause, Rule, RuleId, RuleOutcome};

/// ISO 32000-1 §14.4: the first file identifier is permanent and does not
/// change when the file is incrementally updated. ISO 19005-3 §6.1.3 makes
/// the trailer `/ID` mandatory; this checks the base-PDF rule about it.
#[derive(Debug)]
pub(crate) struct PermanentFileIdentifier;

impl Rule for PermanentFileIdentifier {
    fn id(&self) -> RuleId {
        RuleId("ISO-32000-1:2008/14.4/permanent-file-identifier")
    }

    fn clause(&self) -> Clause {
        Clause("6.1.3")
    }

    fn description(&self) -> &'static str {
        "The first file identifier does not change across incremental updates."
    }

    fn requires(&self) -> EvidenceRequest {
        EvidenceRequest::of(FactKind::FileIdHistory)
    }

    fn supplementary(&self) -> bool {
        true
    }

    fn evaluate(&self, evidence: &EvidenceSet) -> RuleOutcome {
        // No change in a single-revision file is still a pass: the
        // identifier exists and nothing altered it.
        match each(evidence.file_id_history.as_ref(), |change| {
            Some(format!(
                "the first file identifier of revision {} differs from the one of revision {}",
                change.later.0, change.earlier.0
            ))
        }) {
            RuleOutcome::NotApplicable => RuleOutcome::Passed,
            outcome => outcome,
        }
    }
}

/// ICC profile device classes and colour spaces ISO 32000-1 §8.6.5.5
/// Table 68 allows. No version cut-off (DESIGN_RATIONALE §3).
const ICC_CLASSES: [&[u8; 4]; 4] = [b"scnr", b"mntr", b"prtr", b"spac"];
const ICC_SPACES: [&[u8; 4]; 4] = [b"GRAY", b"RGB ", b"CMYK", b"Lab "];

fn jpx_icc(x: &XObjectFact) -> bool {
    matches!(
        x.image.as_ref().and_then(|i| i.jpx.as_ref()),
        Some(JpxData::Read(header)) if header.colr_icc.is_some()
    )
}

supplementary!(
    /// ISO 19005-3 §6.2.8.3: an ICC profile in JPEG 2000 data (`colr`
    /// method 2 or 3) meets ISO 32000-1 §8.6.5.5: a well-formed profile
    /// whose class and colour space Table 68 lists.
    JpxIccProfile,
    "ISO-19005-3:2012/6.2.8.3/jpx-embedded-icc-header",
    "6.2.8.3",
    "An ICC profile in JPEG 2000 data is a well-formed scnr, mntr, prtr or spac profile for Gray, RGB, CMYK or Lab.",
    EvidenceRequest::of(FactKind::XObjects),
    |evidence| {
        let outcome = graphics::on_jpx(evidence, |h| match h.colr_icc? {
            Err(problem) => Some(format!("has an ICC profile that does not read: {problem}")),
            Ok(icc) => {
                let fits = ICC_CLASSES.contains(&&icc.device_class)
                    && ICC_SPACES.contains(&&icc.colour_space);
                (!fits).then(|| {
                    format!(
                        "has an ICC profile of class '{}', colour space '{}'",
                        String::from_utf8_lossy(&icc.device_class),
                        String::from_utf8_lossy(&icc.colour_space)
                    )
                })
            }
        });
        only_if(evidence.xobjects.as_ref(), jpx_icc, outcome)
    }
);

supplementary!(
    /// ISO 19005-3 Annex E.1: an embedded file stream's `/Params`, when
    /// present, is a dictionary with a `/ModDate` date. (Having `/Params`
    /// at all is only a "should".)
    EmbeddedFileModDate,
    "ISO-19005-3:2012/E.1/embedded-file-params-moddate",
    "6.8",
    "An embedded file's Params dictionary, if present, contains a ModDate date string.",
    EvidenceRequest::of(FactKind::EmbeddedFiles),
    |evidence| {
        let facts = evidence.embedded_files.as_ref();
        let outcome = each(facts, |f| {
            let problem = match f.params {
                EmbeddedFileParams::Absent | EmbeddedFileParams::ModDate => return None,
                EmbeddedFileParams::NotADictionary => "Params is not a dictionary",
                EmbeddedFileParams::NoModDate => "Params has no ModDate",
                EmbeddedFileParams::ModDateNotAString => "Params ModDate is not a date string",
                _ => "Params could not be classified",
            };
            Some(format!(
                "embedded file {} {}: {problem}",
                f.stream.num, f.stream.generation
            ))
        });
        only_if(
            facts,
            |f: &EmbeddedFileFact| f.params != EmbeddedFileParams::Absent,
            outcome,
        )
    }
);

/// A `DP` point whose property list is an array: the form Annex E.5
/// gives a list of file specifications.
fn refers_to_files(mark: &AssociatedFileMarkFact) -> bool {
    matches!(
        mark.property,
        MarkProperty::Named {
            array: Some(true),
            ..
        }
    )
}

supplementary!(
    /// ISO 19005-3 Annex E.5: content is associated with files by `BDC`
    /// … `EMC` tagged `/AF`, never by the point operators `DP` or `MP`.
    /// A point fails when its property list is an array in the resources
    /// (the list of file specifications Annex E.5 describes); other uses
    /// of the tag are not associations and stay allowed.
    AssociatedFileMarkedPoints,
    "ISO-19005-3:2012/E.5/af-marked-content-point",
    "6.8",
    "Marked-content points (DP, MP) are not used with the AF tag to refer to file specifications.",
    EvidenceRequest::of(FactKind::AssociatedFileMarks),
    |evidence| {
        let facts = evidence.associated_file_marks.as_ref();
        let outcome = each(facts, |m| {
            let MarkProperty::Named {
                name,
                array: Some(true),
            } = &m.property
            else {
                return None;
            };
            Some(format!(
                "{} /AF /{} refers to file specifications from a marked-content point",
                String::from_utf8_lossy(&m.operator),
                String::from_utf8_lossy(name)
            ))
        });
        only_if(facts, refers_to_files, outcome)
    }
);

fn readable_pkcs(fact: &SignatureFact) -> bool {
    matches!(fact.contents, Some(PkcsData::Parsed { .. }))
}

supplementary!(
    /// ISO 19005-3 Annex B.1: revocation information in the PDF signature
    /// is a signed attribute. It fails when the PKCS #7 data carries a
    /// `crls` field or a revocation attribute (adbe-revocationInfoArchival,
    /// CAdES revocation-values) among unsigned attributes. Whether the
    /// information was validated before signing cannot be seen in the
    /// file; PKCS #7 data that does not read is R-6.4.3-2's finding.
    RevocationSignedAttribute,
    "ISO-19005-3:2012/B.1/revocation-signed-attribute",
    "6.4.3",
    "Revocation information in a signature's PKCS #7 data is a signed attribute, not a crls field or an unsigned attribute.",
    EvidenceRequest::of(FactKind::Signatures),
    |evidence| {
        let facts = evidence.signatures.as_ref();
        let outcome = each(facts, |fact| match fact.contents {
            Some(PkcsData::Parsed {
                unsigned_revocation: true,
                ..
            }) => Some(format!(
                "{} PKCS #7 data carries revocation information outside the signed attributes",
                signatures::signature(fact)
            )),
            _ => None,
        });
        only_if(facts, readable_pkcs, outcome)
    }
);

/// The fsType of a font's embedded TrueType or OpenType program.
fn fs_type(font: &FontFact) -> Option<u16> {
    font.descriptor.as_ref()?.fs_type
}

fn declares_embedding_rights(font: &FontFact) -> bool {
    fs_type(font).is_some()
}

/// Why an fsType forbids embedding the program, if it does
/// (ISO/IEC 14496-22 `OS/2` fsType): Restricted License embedding (bit 1)
/// with no less restrictive bit (2 or 3) beside it, or Bitmap embedding
/// only (bit 9), which a PDF font program, an outline font, never is.
fn embedding_problem(fs_type: u16) -> Option<&'static str> {
    if fs_type & 0x000E == 0x0002 {
        Some("restricted licence embedding")
    } else if fs_type & 0x0200 != 0 {
        Some("bitmap embedding only")
    } else {
        None
    }
}

supplementary!(
    /// ISO 19005-3 §6.2.11.4.1: embedded font programs are legally
    /// embeddable for universal rendering. Whether a licence allows it
    /// cannot be seen in the file; what can is the program's own
    /// declaration, the `OS/2` fsType of a TrueType or OpenType program.
    /// It fails when that declares restricted licence or bitmap-only
    /// embedding. Type 1 and bare CFF programs declare nothing.
    EmbeddableFontProgram,
    "ISO-19005-3:2012/6.2.11.4.1/font-embedding-permitted",
    "6.2.11.4.1",
    "An embedded TrueType or OpenType program does not declare restricted licence or bitmap-only embedding in its OS/2 fsType.",
    EvidenceRequest::of(FactKind::Fonts),
    |evidence| fonts::on_fonts(evidence, declares_embedding_rights, |font| {
        let value = fs_type(font)?;
        embedding_problem(value)
            .map(|problem| format!("the program's OS/2 fsType 0x{value:04X} declares {problem}"))
    })
);

/// A glyph of a simple TrueType font shown other than in rendering mode 3.
fn rendered_true_type(glyph: &GlyphFact) -> bool {
    glyph.rendering_mode != 3 && glyph.standard_mapping.is_some()
}

supplementary!(
    /// ISO 19005-3 §6.2.11.6, last paragraph: every code a rendered
    /// TrueType font shows maps to a glyph by ISO 32000-1 §9.6.6.4 alone,
    /// not by a mapping the reader chooses. R-6.2.11.4.1-2 follows
    /// veraPDF's lookup, which also tries (1,0) beside (3,1) and counts
    /// code 0 as present; this check takes no such step.
    TrueTypeStandardMapping,
    "ISO-19005-3:2012/6.2.11.6/truetype-standard-mapping",
    "6.2.11.6",
    "Every character code a rendered TrueType font uses maps to a glyph as ISO 32000-1 9.6.6.4 describes, without a mapping chosen by the reader.",
    fonts::GLYPHS,
    |evidence| {
        let facts = evidence.glyphs.as_ref();
        let outcome = each(facts, |g| {
            (rendered_true_type(g) && g.standard_mapping == Some(false)).then(|| {
                format!(
                    "{}: ISO 32000-1 9.6.6.4 maps the code to no glyph (rendering mode {})",
                    fonts::glyph_label(g),
                    g.rendering_mode
                )
            })
        });
        only_if(facts, rendered_true_type, outcome)
    }
);
