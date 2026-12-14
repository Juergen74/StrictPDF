//! ISO 19005-3 §6.3: annotations.

use strictpdf_verification::{
    AnnotationFact, AnnotationFlags, Appearance, EvidenceRequest, FactKind, NameEntry,
    NormalAppearance,
};

use super::each;

const REQUEST: EvidenceRequest = EvidenceRequest::of(FactKind::Annotations);

/// "annotation 12 0 on page 3" or "a direct annotation on page 3".
fn subject(annotation: &AnnotationFact) -> String {
    let page = annotation.page + 1;
    match annotation.object {
        Some(object) => format!(
            "annotation {} {} on page {page}",
            object.num, object.generation
        ),
        None => format!("a direct annotation on page {page}"),
    }
}

fn name(entry: &NameEntry) -> String {
    match entry {
        NameEntry::Name(name) => format!("/{}", String::from_utf8_lossy(name)),
        NameEntry::Absent => "absent".to_owned(),
        _ => "not a name".to_owned(),
    }
}

/// veraPDF's `AP == "N"`: an appearance dictionary whose only key is `N`.
fn only_normal(annotation: &AnnotationFact) -> Option<&NormalAppearance> {
    match &annotation.appearance {
        Appearance::Dictionary { keys, normal } if keys.len() == 1 && keys[0] == b"N" => {
            Some(normal)
        }
        _ => None,
    }
}

fn button(annotation: &AnnotationFact) -> bool {
    annotation.subtype.is(b"Widget") && annotation.field_type.is(b"Btn")
}

const PERMITTED: &[&[u8]] = &[
    b"Text",
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Stamp",
    b"Caret",
    b"Ink",
    b"Popup",
    b"FileAttachment",
    b"Widget",
    b"PrinterMark",
    b"TrapNet",
    b"Watermark",
    b"Redact",
];

rule!(
    /// R-6.3.1-1: only the annotation types ISO 32000-1 defines, except
    /// 3D, Sound, Screen and Movie.
    PermittedSubtype,
    "R-6.3.1-1",
    "6.3.1",
    "Annotation types are those ISO 32000-1 defines, without 3D, Sound, Screen and Movie.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let permitted =
            matches!(&a.subtype, NameEntry::Name(n) if PERMITTED.contains(&n.as_slice()));
        (!permitted).then(|| format!("{}: Subtype is {}", subject(a), name(&a.subtype)))
    })
);

rule!(
    /// R-6.3.2-1: every annotation except Popup has flags.
    FlagsPresent,
    "R-6.3.2-1",
    "6.3.2",
    "Every annotation except a Popup has an F (flags) entry.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        // veraPDF reads a non-integer F as null.
        let flags = matches!(a.flags, AnnotationFlags::Value(_));
        (!flags && !a.subtype.is(b"Popup"))
            .then(|| format!("{} has no integer F entry", subject(a)))
    })
);

rule!(
    /// R-6.3.2-2: Print set; Invisible, Hidden, NoView and ToggleNoView
    /// clear.
    FlagValues,
    "R-6.3.2-2",
    "6.3.2",
    "Annotation flags set Print and clear Invisible, Hidden, NoView and ToggleNoView.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let AnnotationFlags::Value(f) = a.flags else {
            return None;
        };
        let ok = f & 1 == 0 && f & 2 == 0 && f & 4 == 4 && f & 32 == 0 && f & 256 == 0;
        (!ok).then(|| format!("{}: flags are {f}", subject(a)))
    })
);

rule!(
    /// R-6.3.3-1: an appearance dictionary unless the annotation is a
    /// Popup, a Link, or has a zero-size Rect.
    AppearancePresent,
    "R-6.3.3-1",
    "6.3.3",
    "Every annotation except Popup, Link and zero-size ones has an appearance dictionary.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let exempt = a.zero_size == Some(true)
            || a.subtype.is(b"Popup")
            || a.subtype.is(b"Link")
            || matches!(a.appearance, Appearance::Dictionary { .. });
        (!exempt).then(|| format!("{} has no appearance dictionary", subject(a)))
    })
);

rule!(
    /// R-6.3.3-2: an appearance dictionary has only the `N` key.
    NormalAppearanceOnly,
    "R-6.3.3-2",
    "6.3.3",
    "An annotation's appearance dictionary contains only the N (normal) entry.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let Appearance::Dictionary { keys, .. } = &a.appearance else {
            return None;
        };
        (only_normal(a).is_none()).then(|| {
            let keys: Vec<String> = keys
                .iter()
                .map(|k| format!("/{}", String::from_utf8_lossy(k)))
                .collect();
            format!("{}: appearance keys are {}", subject(a), keys.join(" "))
        })
    })
);

rule!(
    /// R-6.3.3-3: a button widget's normal appearance is a dictionary of
    /// appearance states.
    ButtonAppearanceStates,
    "R-6.3.3-3",
    "6.3.3",
    "A button field widget's normal appearance is a non-empty dictionary of appearance streams.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let normal = only_normal(a)?;
        if !button(a) || matches!(normal, NormalAppearance::States { streams } if *streams > 0) {
            return None;
        }
        Some(format!(
            "{}: button normal appearance is not a dictionary of appearance streams",
            subject(a)
        ))
    })
);

rule!(
    /// R-6.3.3-4: any other annotation's normal appearance is a stream.
    NormalAppearanceStream,
    "R-6.3.3-4",
    "6.3.3",
    "The normal appearance of every annotation except a button widget is a stream.",
    REQUEST,
    |evidence| each(evidence.annotations.as_ref(), |a| {
        let normal = only_normal(a)?;
        (!button(a) && *normal != NormalAppearance::Stream)
            .then(|| format!("{}: normal appearance is not a stream", subject(a)))
    })
);
