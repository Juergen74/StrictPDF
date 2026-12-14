//! ISO 19005-3 §6.2.5, §6.2.6, §6.2.8 (without JPEG 2000), §6.2.9 and
//! §6.2.10 (blend modes): graphics states, rendering intents, image and
//! form XObjects.

use strictpdf_verification::{
    EvidenceRequest, ExtGStateFact, FactKind, ImageEntries, ImageRole, XObjectFact,
};

use super::{each, only_if};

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
    "An image XObject's Interpolate entry is absent or false.",
    XOBJECTS,
    |evidence| on_images(evidence, |x, i| {
        i.interpolate
            .then(|| format!("{} has Interpolate true", xobject(x)))
    })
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
