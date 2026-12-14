//! ISO 19005-3 §6.5: actions.

use strictpdf_verification::{
    ActionFact, AdditionalActionsHolder, EvidenceRequest, FactKind, NameEntry,
};

use super::{always_applies, each, only_if};

fn subject(action: &ActionFact) -> String {
    match action.object {
        Some(o) => format!("action {} {}", o.num, o.generation),
        None => "a direct action".to_owned(),
    }
}

fn name(entry: &NameEntry) -> String {
    match entry {
        NameEntry::Name(name) => format!("/{}", String::from_utf8_lossy(name)),
        NameEntry::Absent => "absent".to_owned(),
        _ => "not a name".to_owned(),
    }
}

const PERMITTED: &[&[u8]] = &[
    b"GoTo",
    b"GoToR",
    b"GoToE",
    b"Thread",
    b"URI",
    b"Named",
    b"SubmitForm",
];

const NAMED: &[&[u8]] = &[b"NextPage", b"PrevPage", b"FirstPage", b"LastPage"];

rule!(
    /// R-6.5.1-1: only the permitted action types.
    PermittedActions,
    "R-6.5.1-1",
    "6.5.1",
    "Actions are GoTo, GoToR, GoToE, Thread, URI, Named or SubmitForm.",
    EvidenceRequest::of(FactKind::Actions),
    |evidence| each(evidence.actions.as_ref(), |a| {
        let permitted =
            matches!(&a.subtype, NameEntry::Name(n) if PERMITTED.contains(&n.as_slice()));
        (!permitted).then(|| format!("{}: type S is {}", subject(a), name(&a.subtype)))
    })
);

rule!(
    /// R-6.5.1-2: named actions are page navigation only.
    PermittedNamedActions,
    "R-6.5.1-2",
    "6.5.1",
    "Named actions are NextPage, PrevPage, FirstPage or LastPage.",
    EvidenceRequest::of(FactKind::Actions),
    |evidence| {
        let facts = evidence.actions.as_ref();
        let outcome = each(facts, |a| {
            let named = a.named.as_ref()?;
            let permitted = matches!(named, NameEntry::Name(n) if NAMED.contains(&n.as_slice()));
            (!permitted).then(|| format!("{}: named action N is {}", subject(a), name(named)))
        });
        only_if(facts, |a| a.named.is_some(), outcome)
    }
);

rule!(
    /// R-6.5.2-1: the Catalog has no `/AA`.
    NoCatalogAdditionalActions,
    "R-6.5.2-1",
    "6.5.2",
    "The document Catalog has no AA (additional actions) entry.",
    EvidenceRequest::of(FactKind::AdditionalActions),
    |evidence| always_applies(each(evidence.additional_actions.as_ref(), |f| {
        (f.holder == AdditionalActionsHolder::Catalog)
            .then(|| "the Catalog has an AA entry".to_owned())
    }))
);

rule!(
    /// R-6.5.2-2: no page has `/AA`.
    NoPageAdditionalActions,
    "R-6.5.2-2",
    "6.5.2",
    "No page dictionary has an AA (additional actions) entry.",
    EvidenceRequest::of(FactKind::AdditionalActions),
    |evidence| always_applies(each(evidence.additional_actions.as_ref(), |f| {
        match f.holder {
            AdditionalActionsHolder::Page { index } => {
                Some(format!("page {} has an AA entry", index + 1))
            }
            _ => None,
        }
    }))
);
