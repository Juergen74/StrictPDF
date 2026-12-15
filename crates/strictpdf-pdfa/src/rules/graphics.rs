//! ISO 19005-3 §6.2.5, §6.2.6, §6.2.8 (without JPEG 2000), §6.2.9 and
//! §6.2.10 (blend modes): graphics states, rendering intents, image and
//! form XObjects.

use strictpdf_verification::{
    EvidenceRequest, EvidenceSet, ExtGStateFact, FactKind, HalftoneFact, ImageEntries, ImageRole,
    InlineFlag, JpxData, JpxHeader, XObjectFact,
};

use super::{all_of, each, only_if};
use crate::RuleOutcome;

const XOBJECTS: EvidenceRequest = EvidenceRequest::of(FactKind::XObjects);
const STATES: EvidenceRequest = EvidenceRequest::of(FactKind::ExtGStates);

fn xobject(x: &XObjectFact) -> String {
    let kind = match (&x.image, &x.form) {
        (
            Some(ImageEntries {
                role: ImageRole::Mask,
                ..
            }),
            _,
        ) => "mask image",
        (
            Some(ImageEntries {
                role: ImageRole::SoftMask,
                ..
            }),
            _,
        ) => "soft-mask image",
        (Some(_), _) => "image",
        (_, Some(_)) => "form XObject",
        _ => "XObject",
    };
    format!("{kind} {} {}", x.object.num, x.object.generation)
}

fn state(s: &ExtGStateFact) -> String {
    match s.object {
        Some(o) => format!("ExtGState {} {}", o.num, o.generation),
        None => "a direct ExtGState".to_owned(),
    }
}

/// `check` on images only; not applicable without images.
fn on_images(
    evidence: &strictpdf_verification::EvidenceSet,
    check: impl Fn(&XObjectFact, &ImageEntries) -> Option<String>,
) -> crate::RuleOutcome {
    let facts = evidence.xobjects.as_ref();
    let outcome = each(facts, |x| x.image.as_ref().and_then(|i| check(x, i)));
    only_if(facts, |x| x.image.is_some(), outcome)
}

/// `check` on forms only; not applicable without forms.
fn on_forms(
    evidence: &strictpdf_verification::EvidenceSet,
    check: impl Fn(&XObjectFact) -> Option<String>,
) -> crate::RuleOutcome {
    let facts = evidence.xobjects.as_ref();
    let outcome = each(facts, |x| x.form.as_ref().and_then(|_| check(x)));
    only_if(facts, |x| x.form.is_some(), outcome)
}

rule!(
    /// R-6.2.5-1: no transfer function `/TR`.
    NoTransfer,
    "R-6.2.5-1",
    "6.2.5",
    "An ExtGState has no TR (transfer function) entry.",
    STATES,
    |evidence| each(evidence.ext_gstates.as_ref(), |s| {
        s.transfer.then(|| format!("{} has TR", state(s)))
    })
);

rule!(
    /// R-6.2.5-2: `/TR2` only as `/Default`.
    Transfer2Default,
    "R-6.2.5-2",
    "6.2.5",
    "An ExtGState's TR2 entry, if any, is the name Default.",
    STATES,
    |evidence| each(evidence.ext_gstates.as_ref(), |s| {
        let tr2 = s.transfer2.as_ref()?;
        (!tr2.is(b"Default")).then(|| format!("{} has TR2 other than /Default", state(s)))
    })
);

rule!(
    /// R-6.2.5-3: no halftone phase `/HTP`.
    NoHalftonePhase,
    "R-6.2.5-3",
    "6.2.5",
    "An ExtGState has no HTP entry.",
    STATES,
    |evidence| each(evidence.ext_gstates.as_ref(), |s| {
        s.halftone_phase.then(|| format!("{} has HTP", state(s)))
    })
);

/// `check` on every halftone of every ExtGState; not applicable without
/// one.
fn on_halftones(
    evidence: &EvidenceSet,
    check: impl Fn(&HalftoneFact) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.ext_gstates.as_ref();
    let outcome = each(facts, |s| {
        let problems: Vec<String> = s
            .halftones
            .iter()
            .filter_map(|h| {
                check(h).map(|problem| match &h.colorant {
                    Some(c) => format!("its /{} halftone {problem}", String::from_utf8_lossy(c)),
                    None => format!("its halftone {problem}"),
                })
            })
            .collect();
        (!problems.is_empty()).then(|| format!("{}: {}", state(s), problems.join("; ")))
    });
    only_if(facts, |s| !s.halftones.is_empty(), outcome)
}

rule!(
    /// R-6.2.5-4: halftones are type 1 or 5 (`/Default` counts as 1).
    HalftoneTypes,
    "R-6.2.5-4",
    "6.2.5",
    "A halftone has HalftoneType 1 or 5.",
    STATES,
    |evidence| on_halftones(evidence, |h| match h.halftone_type {
        Some(1 | 5) => None,
        Some(other) => Some(format!("has HalftoneType {other}")),
        None => Some("has no HalftoneType".to_owned()),
    })
);

rule!(
    /// R-6.2.5-5: halftones have no `/HalftoneName`.
    NoHalftoneName,
    "R-6.2.5-5",
    "6.2.5",
    "A halftone has no HalftoneName.",
    STATES,
    |evidence| on_halftones(evidence, |h| h
        .name
        .as_ref()
        .map(|name| { format!("is named {}", String::from_utf8_lossy(name)) }))
);

/// The process colorants whose halftones take no transfer function.
const PROCESS_COLORANTS: [&[u8]; 4] = [b"Cyan", b"Magenta", b"Yellow", b"Black"];

rule!(
    /// R-6.2.5-6: a transfer function only in the halftone of a colorant
    /// other than the process colorants, and there always.
    HalftoneTransferFunctions,
    "R-6.2.5-6",
    "6.2.5",
    "A halftone has a TransferFunction exactly when it is for a non-primary colorant.",
    STATES,
    |evidence| on_halftones(evidence, |h| {
        let colorant = h.colorant.as_deref();
        if colorant == Some(b"Default".as_slice()) {
            return None;
        }
        let primary = colorant.is_none_or(|c| PROCESS_COLORANTS.contains(&c));
        match (primary, h.transfer_function) {
            (true, true) => Some("has a TransferFunction".to_owned()),
            (false, false) => Some("has no TransferFunction".to_owned()),
            _ => None,
        }
    })
);

rule!(
    /// R-6.2.6-1: only the four standard rendering intents.
    RenderingIntents,
    "R-6.2.6-1",
    "6.2.6",
    "Rendering intents are RelativeColorimetric, AbsoluteColorimetric, Perceptual or Saturation.",
    EvidenceRequest::of(FactKind::RenderingIntents),
    |evidence| each(evidence.rendering_intents.as_ref(), |i| {
        let known = matches!(
            i.intent.as_slice(),
            b"RelativeColorimetric" | b"AbsoluteColorimetric" | b"Perceptual" | b"Saturation"
        );
        (!known).then(|| format!("rendering intent /{}", String::from_utf8_lossy(&i.intent)))
    })
);

rule!(
    /// R-6.2.8-1: images have no `/Alternates`.
    NoImageAlternates,
    "R-6.2.8-1",
    "6.2.8",
    "An image XObject has no Alternates entry.",
    XOBJECTS,
    |evidence| on_images(evidence, |x, _| {
        x.alternates
            .then(|| format!("{} has Alternates", xobject(x)))
    })
);

rule!(
    /// R-6.2.8-2: images have no `/OPI`.
    NoImageOpi,
    "R-6.2.8-2",
    "6.2.8",
    "An image XObject has no OPI entry.",
    XOBJECTS,
    |evidence| on_images(evidence, |x, _| x
        .opi
        .then(|| format!("{} has OPI", xobject(x))))
);

rule!(
    /// R-6.2.8-3: images do not interpolate.
    NoImageInterpolate,
    "R-6.2.8-3",
    "6.2.8",
    "An image's Interpolate entry (I for an inline image) is absent or false.",
    XOBJECTS.union(EvidenceRequest::of(FactKind::InlineImages)),
    |evidence| all_of([
        on_images(evidence, |x, i| {
            i.interpolate
                .then(|| format!("{} has Interpolate true", xobject(x)))
        }),
        // veraPDF's PDInlineImage is a PDXImage; a value that is not a
        // boolean reads as false there.
        each(evidence.inline_images.as_ref(), |fact| {
            (fact.interpolate == InlineFlag::Value(true))
                .then(|| "inline image has I (Interpolate) true".to_owned())
        }),
    ])
);

rule!(
    /// R-6.2.8-4: image bit depth is 1, 2, 4, 8 or 16.
    ImageBitDepth,
    "R-6.2.8-4",
    "6.2.8",
    "An image XObject's BitsPerComponent is 1, 2, 4, 8 or 16.",
    XOBJECTS,
    |evidence| on_images(evidence, |x, i| {
        let bpc = i.bits_per_component?;
        (i.role == ImageRole::XObject && !matches!(bpc, 1 | 2 | 4 | 8 | 16))
            .then(|| format!("{} has BitsPerComponent {bpc}", xobject(x)))
    })
);

rule!(
    /// R-6.2.8-5: a stencil mask image has one bit per component.
    MaskBitDepth,
    "R-6.2.8-5",
    "6.2.8",
    "An image used as a Mask has BitsPerComponent 1, or none.",
    XOBJECTS,
    |evidence| {
        let facts = evidence.xobjects.as_ref();
        let mask = |x: &XObjectFact| matches!(&x.image, Some(i) if i.role == ImageRole::Mask);
        let outcome = each(facts, |x| {
            let bpc = x.image.as_ref()?.bits_per_component?;
            (mask(x) && bpc != 1).then(|| format!("{} has BitsPerComponent {bpc}", xobject(x)))
        });
        only_if(facts, mask, outcome)
    }
);

rule!(
    /// R-6.2.9-1: no PostScript or OPI in form XObjects.
    NoFormPostScript,
    "R-6.2.9-1",
    "6.2.9",
    "A form XObject has no Subtype2 /PS, no PS entry and no OPI entry.",
    XOBJECTS,
    |evidence| on_forms(evidence, |x| {
        let form = x.form.as_ref()?;
        let found = if form.subtype2.is(b"PS") {
            "Subtype2 /PS"
        } else if form.postscript {
            "a PS entry"
        } else if x.opi {
            "an OPI entry"
        } else {
            return None;
        };
        Some(format!("{} has {found}", xobject(x)))
    })
);

rule!(
    /// R-6.2.9-2: no reference XObjects.
    NoReferenceXObjects,
    "R-6.2.9-2",
    "6.2.9",
    "A form XObject has no Ref entry.",
    XOBJECTS,
    |evidence| on_forms(evidence, |x| {
        x.form
            .as_ref()
            .is_some_and(|f| f.reference)
            .then(|| format!("{} has Ref", xobject(x)))
    })
);

rule!(
    /// R-6.2.9-3: no PostScript XObjects.
    NoPostScriptXObjects,
    "R-6.2.9-3",
    "6.2.9",
    "No XObject has Subtype /PS.",
    XOBJECTS,
    |evidence| each(evidence.xobjects.as_ref(), |x| {
        x.subtype
            .is(b"PS")
            .then(|| format!("{} is a PostScript XObject", xobject(x)))
    })
);

const BLEND_MODES: &[&[u8]] = &[
    b"Normal",
    b"Compatible",
    b"Multiply",
    b"Screen",
    b"Overlay",
    b"Darken",
    b"Lighten",
    b"ColorDodge",
    b"ColorBurn",
    b"HardLight",
    b"SoftLight",
    b"Difference",
    b"Exclusion",
    b"Hue",
    b"Saturation",
    b"Color",
    b"Luminosity",
];

rule!(
    /// R-6.2.10-1: only the standard blend modes.
    BlendModes,
    "R-6.2.10-1",
    "6.2.10",
    "Blend modes are among the separable and non-separable modes of ISO 32000-1.",
    STATES,
    |evidence| {
        let facts = evidence.ext_gstates.as_ref();
        let outcome = each(facts, |s| {
            let mode = s.blend_mode.as_ref()?;
            (!BLEND_MODES.contains(&mode.as_slice())).then(|| {
                format!(
                    "{}: blend mode /{}",
                    state(s),
                    String::from_utf8_lossy(mode)
                )
            })
        });
        only_if(facts, |s| s.blend_mode.is_some(), outcome)
    }
);

/// `check` on the JPEG 2000 header of every image with `/JPXDecode` data;
/// not applicable without one. Data that was not read leaves the rule
/// undecided. ISO 19005-3 §6.2.8.3 restricts the JPEG 2000 data itself,
/// so an image `/ColorSpace` exempts none of the checks (the veraPDF
/// profile exempts such images from R-6.2.8.3-2, -3 and -4).
pub(super) fn on_jpx(
    evidence: &EvidenceSet,
    check: impl Fn(&JpxHeader) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.xobjects.as_ref();
    let jpx = |x: &XObjectFact| x.image.as_ref().and_then(|i| i.jpx.clone());
    let unread = facts.is_some_and(|f| {
        f.observations
            .iter()
            .any(|o| matches!(jpx(&o.fact), Some(JpxData::Unread)))
    });
    let outcome = each(facts, |x| match jpx(x)? {
        JpxData::Read(header) => {
            check(&header).map(|problem| format!("{}: JPEG 2000 data {problem}", xobject(x)))
        }
        _ => None,
    });
    let outcome = match outcome {
        outcome if unread && outcome.is_satisfied() => {
            RuleOutcome::Indeterminate(strictpdf_core::IncompleteReason::Unsupported {
                feature: "JPEG 2000 data behind other filters or encryption",
            })
        }
        outcome => outcome,
    };
    only_if(facts, |x| jpx(x).is_some(), outcome)
}

rule!(
    /// R-6.2.8.3-1: JPEG 2000 data has 1, 3 or 4 colour channels.
    JpxChannels,
    "R-6.2.8.3-1",
    "6.2.8.3",
    "JPEG 2000 data has 1, 3 or 4 colour channels.",
    XOBJECTS,
    |evidence| on_jpx(evidence, |h| {
        (![1, 3, 4].contains(&h.colour_channels))
            .then(|| format!("has {} colour channels", h.colour_channels))
    })
);

rule!(
    /// R-6.2.8.3-2: with several colour specifications, exactly one has
    /// APPROX 1. ISO 19005-3 §6.2.8.3 sets this on the JPEG 2000 data
    /// whatever the image dictionary says; the veraPDF profile exempts
    /// images with a `/ColorSpace`.
    JpxColourSpecifications,
    "R-6.2.8.3-2",
    "6.2.8.3",
    "JPEG 2000 data with more than one colour specification has exactly one with APPROX 1.",
    XOBJECTS,
    |evidence| on_jpx(evidence, |h| {
        (!(h.colour_space_specs == 1 || h.approximate_specs == 1)).then(|| {
            format!(
                "has {} colour specifications, {} with APPROX 1",
                h.colour_space_specs, h.approximate_specs
            )
        })
    })
);

rule!(
    /// R-6.2.8.3-3: the colour specification's METH is 1, 2 or 3, with
    /// or without an image `/ColorSpace` (the profile exempts those).
    JpxColourMethod,
    "R-6.2.8.3-3",
    "6.2.8.3",
    "The METH of a JPEG 2000 colour specification is 1, 2 or 3.",
    XOBJECTS,
    |evidence| on_jpx(evidence, |h| {
        (!(1..=3).contains(&h.colr_method)).then(|| format!("has colour method {}", h.colr_method))
    })
);

rule!(
    /// R-6.2.8.3-4: enumerated colour space 19 (CIEJab) is not used,
    /// with or without an image `/ColorSpace` (the profile exempts those).
    JpxNoCieJab,
    "R-6.2.8.3-4",
    "6.2.8.3",
    "JPEG 2000 data does not use enumerated colour space 19 (CIEJab).",
    XOBJECTS,
    |evidence| on_jpx(evidence, |h| {
        (h.colr_enum_cs == Some(19)).then(|| "uses CIEJab (19)".to_owned())
    })
);

rule!(
    /// R-6.2.8.3-5: one bit depth for all channels, 1 to 38.
    JpxBitDepth,
    "R-6.2.8.3-5",
    "6.2.8.3",
    "JPEG 2000 data has one bit depth of 1 to 38 for all colour channels (no bpcc box).",
    XOBJECTS,
    |evidence| on_jpx(evidence, |h| {
        if h.bpcc_box {
            Some("has a bpcc box (channels of different bit depths)".to_owned())
        } else {
            (!(1..=38).contains(&h.bit_depth)).then(|| format!("has bit depth {}", h.bit_depth))
        }
    })
);
