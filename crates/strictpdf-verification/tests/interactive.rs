//! Annotation, action, additional-action and form facts (0.8 cases behind
//! R-6.3.x, R-6.4.x and R-6.5.x).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::ObjRef;
use strictpdf_verification::{
    AcroFormEntries, ActionFact, ActionSource, AdditionalActionsHolder, AnnotationFact,
    AnnotationFlags, Appearance, EvidenceSet, FactKind, Facts, NameEntry, NormalAppearance,
};
use test_pdf::{E, Pdf, zero};

/// Catalog (1) with `catalog` added, one page (3) with `page` added,
/// further objects from 4.
fn file(catalog: &str, page: &str, objects: &[&str]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(1, &format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"))),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] {page} >>"),
            )),
        ),
    ];
    for (i, body) in objects.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 4;
        let at = if body.starts_with("stream ") {
            pdf.stream_obj(number, "", b"q Q")
        } else {
            pdf.obj(number, body)
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

fn all(bytes: &[u8]) -> EvidenceSet {
    let mut set = collect(bytes, FactKind::Annotations);
    for (kind, slot) in [
        (FactKind::Actions, 0),
        (FactKind::AdditionalActions, 1),
        (FactKind::FormFields, 2),
        (FactKind::InteractiveForm, 3),
    ] {
        let other = collect(bytes, kind);
        match slot {
            0 => set.actions = other.actions,
            1 => set.additional_actions = other.additional_actions,
            2 => set.form_fields = other.form_fields,
            _ => set.interactive_form = other.interactive_form,
        }
    }
    set
}

fn facts<T>(found: Option<Facts<T>>) -> Vec<T> {
    let found = found.unwrap();
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn annotations(bytes: &[u8]) -> Vec<AnnotationFact> {
    facts(collect(bytes, FactKind::Annotations).annotations)
}

fn actions(bytes: &[u8]) -> Vec<ActionFact> {
    facts(collect(bytes, FactKind::Actions).actions)
}

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

fn r(num: u32) -> ObjRef {
    ObjRef { num, generation: 0 }
}

#[test]
fn a_file_without_interactive_features_has_none() {
    let set = all(&file("", "", &[]));
    assert!(facts(set.annotations).is_empty());
    assert!(facts(set.actions).is_empty());
    assert!(facts(set.additional_actions).is_empty());
    assert!(facts(set.form_fields).is_empty());
    let form = facts(set.interactive_form);
    assert_eq!(form.len(), 1);
    assert_eq!(form[0].acro_form, None);
    assert!(!form[0].needs_rendering);
}

#[test]
fn annotation_entries_are_read() {
    let bytes = file(
        "",
        "/Annots [4 0 R << /Subtype /Popup /Rect [5 5 5 5] >>]",
        &[
            "<< /Subtype /Text /F 4 /Rect [0 0 10 10] /AP << /N 5 0 R >> >>",
            "stream ",
        ],
    );
    let found = annotations(&bytes);
    assert_eq!(found.len(), 2);
    let text = &found[0];
    assert_eq!(text.page, 0);
    assert_eq!(text.object, Some(r(4)));
    assert_eq!(text.subtype, name("Text"));
    assert_eq!(text.flags, AnnotationFlags::Value(4));
    assert_eq!(text.zero_size, Some(false));
    assert_eq!(
        text.appearance,
        Appearance::Dictionary {
            keys: vec![b"N".to_vec()],
            normal: NormalAppearance::Stream
        }
    );
    assert_eq!(text.field_type, NameEntry::Absent);
    let popup = &found[1];
    assert_eq!(popup.object, None);
    assert_eq!(popup.flags, AnnotationFlags::Absent);
    assert_eq!(popup.zero_size, Some(true));
    assert_eq!(popup.appearance, Appearance::Absent);
}

#[test]
fn malformed_entries_are_recorded_as_such() {
    let bytes = file(
        "",
        "/Annots [<< /Subtype 3 /F 4.0 /Rect [0 0 1] /AP 7 >>]",
        &[],
    );
    let found = annotations(&bytes);
    assert_eq!(found[0].subtype, NameEntry::Malformed);
    assert_eq!(found[0].flags, AnnotationFlags::Malformed);
    assert_eq!(found[0].zero_size, None);
    assert_eq!(found[0].appearance, Appearance::NotDictionary);
}

#[test]
fn appearance_states_and_keys() {
    let bytes = file(
        "",
        "/Annots [<< /Subtype /Widget /FT /Btn /AP << /N << /On 4 0 R /Off 5 0 R /X 1 >> /D 4 0 R /N 4 0 R >> >>]",
        &["stream ", "stream "],
    );
    // A key given twice makes the annotation unreadable.
    let found = collect(&bytes, FactKind::Annotations).annotations.unwrap();
    assert!(found.observations.is_empty());
    assert!(!found.completeness.is_complete());
    let bytes = file(
        "",
        "/Annots [<< /Subtype /Widget /FT /Btn /AP << /N << /On 4 0 R /Off 5 0 R /X 1 >> /D 4 0 R >> >>]",
        &["stream ", "stream "],
    );
    let found = annotations(&bytes);
    assert_eq!(
        found[0].appearance,
        Appearance::Dictionary {
            keys: vec![b"N".to_vec(), b"D".to_vec()],
            normal: NormalAppearance::States { streams: 2 }
        }
    );
    assert_eq!(found[0].field_type, name("Btn"));
}

#[test]
fn widget_field_type_is_inherited_through_parent() {
    let bytes = file(
        "",
        "/Annots [4 0 R]",
        &[
            "<< /Subtype /Widget /Parent 5 0 R /A << /S /URI >> >>",
            "<< /T (child) /Parent 6 0 R /Kids [4 0 R] >>",
            "<< /T (root) /FT /Tx /Kids [5 0 R] >>",
        ],
    );
    let found = annotations(&bytes);
    assert_eq!(found[0].field_type, name("Tx"));
    assert!(found[0].has_action);
    assert!(!found[0].has_additional_actions);
}

#[test]
fn a_parent_loop_is_a_gap() {
    let bytes = file(
        "",
        "/Annots [4 0 R]",
        &[
            "<< /Subtype /Widget /Parent 5 0 R >>",
            "<< /Parent 6 0 R >>",
            "<< /Parent 5 0 R >>",
        ],
    );
    let found = collect(&bytes, FactKind::Annotations).annotations.unwrap();
    assert!(found.observations.is_empty());
    assert!(!found.completeness.is_complete());
}

#[test]
fn actions_are_found_from_every_root_once() {
    let bytes = file(
        "/OpenAction 4 0 R /AA << /WC 5 0 R /XX << /S /Launch >> >> /Outlines 6 0 R",
        "/AA << /O 4 0 R >> /Annots [<< /Subtype /Link /A << /S /Named /N /Print >> >>]",
        &[
            "<< /S /GoTo /D [3 0 R /Fit] /Next [5 0 R << /S /URI >>] >>",
            "<< /S /JavaScript >>",
            "<< /First 7 0 R >>",
            "<< /Title (a) /A << /S /Thread >> /Next 8 0 R >>",
            "<< /Title (b) /A 4 0 R >>",
        ],
    );
    let found = actions(&bytes);
    let summary: Vec<(ActionSource, Option<ObjRef>, NameEntry)> = found
        .iter()
        .map(|a| (a.source, a.object, a.subtype.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (ActionSource::OpenAction, Some(r(4)), name("GoTo")),
            (ActionSource::Next, Some(r(5)), name("JavaScript")),
            (ActionSource::Next, None, name("URI")),
            (ActionSource::Outline, None, name("Thread")),
            (ActionSource::Annotation { page: 0 }, None, name("Named")),
        ]
    );
    // The unknown Catalog event XX is not an action.
    assert_eq!(found[4].named, Some(name("Print")));
    assert_eq!(found[0].named, None);
}

#[test]
fn a_destination_open_action_is_not_an_action() {
    assert!(actions(&file("/OpenAction [3 0 R /Fit]", "", &[])).is_empty());
}

#[test]
fn additional_actions_holders() {
    let set = all(&file("/AA << >>", "/AA << >>", &[]));
    let holders: Vec<_> = facts(set.additional_actions)
        .into_iter()
        .map(|f| f.holder)
        .collect();
    assert_eq!(
        holders,
        vec![
            AdditionalActionsHolder::Catalog,
            AdditionalActionsHolder::Page { index: 0 }
        ]
    );
}

#[test]
fn form_fields_and_flags() {
    let bytes = file(
        "/AcroForm << /Fields [4 0 R] /NeedAppearances true /XFA 7 0 R >> /NeedsRendering false",
        "",
        &[
            "<< /T (a) /Kids [5 0 R 6 0 R] >>",
            "<< /T (b) /AA << /K << /S /JavaScript >> >> >>",
            "<< /Subtype /Widget /AA << >> >>",
            "[]",
        ],
    );
    let set = all(&bytes);
    let fields = facts(set.form_fields);
    let summary: Vec<_> = fields
        .iter()
        .map(|f| (f.object, f.has_additional_actions))
        .collect();
    // The widget kid 6 has no /T: it is not a field.
    assert_eq!(summary, vec![(Some(r(4)), false), (Some(r(5)), true)]);
    let form = facts(set.interactive_form);
    assert_eq!(
        form[0].acro_form,
        Some(AcroFormEntries {
            need_appearances: true,
            xfa: true
        })
    );
    // The key is present, though false (ISO 19005-3 §6.4.2 forbids the key).
    assert!(form[0].needs_rendering);
    let actions = facts(set.actions);
    assert_eq!(actions[0].source, ActionSource::FieldEvent);
    assert_eq!(actions[0].subtype, name("JavaScript"));
}
