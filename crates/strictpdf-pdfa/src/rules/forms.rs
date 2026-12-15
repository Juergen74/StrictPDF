//! ISO 19005-3 §6.4: interactive forms.

use strictpdf_verification::{EvidenceRequest, FactKind};

use super::{each, only_if, single};

rule!(
    /// R-6.4.1-1: a widget annotation has neither `/A` nor `/AA`.
    WidgetActions,
    "R-6.4.1-1",
    "6.4.1",
    "A Widget annotation has no A or AA entry.",
    EvidenceRequest::of(FactKind::Annotations),
    |evidence| {
        let facts = evidence.annotations.as_ref();
        let widget = |a: &strictpdf_verification::AnnotationFact| a.subtype.is(b"Widget");
        let outcome = each(facts, |a| {
            let key = match (a.has_action, a.has_additional_actions) {
                (true, true) => "A and AA entries",
                (true, false) => "an A entry",
                (false, true) => "an AA entry",
                (false, false) => return None,
            };
            widget(a).then(|| {
                let at = a.object.map_or_else(
                    || "direct".to_owned(),
                    |o| format!("{} {}", o.num, o.generation),
                );
                format!("widget {at} on page {} has {key}", a.page + 1)
            })
        });
        only_if(facts, widget, outcome)
    }
);

rule!(
    /// R-6.4.1-2: a form field has neither `/A` nor `/AA`. ISO 19005-3
    /// §6.4.1 names both keys; the veraPDF profile tests only `/AA`.
    FieldAdditionalActions,
    "R-6.4.1-2",
    "6.4.1",
    "A form field has no A or AA entry.",
    EvidenceRequest::of(FactKind::FormFields),
    |evidence| each(evidence.form_fields.as_ref(), |f| {
        let key = match (f.has_action, f.has_additional_actions) {
            (true, true) => "A and AA entries",
            (true, false) => "an A entry",
            (false, true) => "an AA entry",
            (false, false) => return None,
        };
        Some(match f.object {
            Some(o) => format!("form field {} {} has {key}", o.num, o.generation),
            None => format!("a direct form field has {key}"),
        })
    })
);

rule!(
    /// R-6.4.1-3: `/NeedAppearances` is absent or false.
    NoNeedAppearances,
    "R-6.4.1-3",
    "6.4.1",
    "The interactive form's NeedAppearances flag is absent or false.",
    EvidenceRequest::of(FactKind::InteractiveForm),
    |evidence| {
        let facts = evidence.interactive_form.as_ref();
        let outcome = each(facts, |f| {
            f.acro_form
                .as_ref()
                .is_some_and(|a| a.need_appearances)
                .then(|| "AcroForm NeedAppearances is true".to_owned())
        });
        only_if(facts, |f| f.acro_form.is_some(), outcome)
    }
);

rule!(
    /// R-6.4.2-1: no XFA forms.
    NoXfa,
    "R-6.4.2-1",
    "6.4.2",
    "The interactive form has no XFA entry.",
    EvidenceRequest::of(FactKind::InteractiveForm),
    |evidence| {
        let facts = evidence.interactive_form.as_ref();
        let outcome = each(facts, |f| {
            f.acro_form
                .as_ref()
                .is_some_and(|a| a.xfa)
                .then(|| "AcroForm has an XFA entry".to_owned())
        });
        only_if(facts, |f| f.acro_form.is_some(), outcome)
    }
);

rule!(
    /// R-6.4.2-2: the Catalog has no `/NeedsRendering`. ISO 19005-3
    /// §6.4.2 forbids the key; the veraPDF profile only its value `true`.
    NoNeedsRendering,
    "R-6.4.2-2",
    "6.4.2",
    "The Catalog has no NeedsRendering entry.",
    EvidenceRequest::of(FactKind::InteractiveForm),
    |evidence| single(evidence.interactive_form.as_ref(), |f| {
        f.needs_rendering
            .then(|| "the Catalog has a NeedsRendering entry".to_owned())
    })
);
