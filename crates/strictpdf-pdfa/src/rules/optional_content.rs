//! ISO 19005-3 §6.9: optional content.

use strictpdf_verification::{
    ConfigPosition, EvidenceRequest, FactKind, OptionalContentConfigFact,
};

use super::each;

const REQUEST: EvidenceRequest = EvidenceRequest::of(FactKind::OptionalContentConfigs);

fn subject(config: &OptionalContentConfigFact) -> String {
    match config.position {
        ConfigPosition::Default => "the default optional content configuration".to_owned(),
        ConfigPosition::Alternate { index } => {
            format!("optional content configuration {index} of Configs")
        }
        _ => "an optional content configuration".to_owned(),
    }
}

rule!(
    /// R-6.9-1: every configuration has a non-empty `/Name`.
    ConfigName,
    "R-6.9-1",
    "6.9",
    "Every optional content configuration dictionary has a non-empty Name.",
    REQUEST,
    |evidence| each(evidence.optional_content_configs.as_ref(), |c| {
        let named = c.name.as_ref().is_some_and(|n| !n.is_empty());
        (!named).then(|| format!("{} has no Name", subject(c)))
    })
);

rule!(
    /// R-6.9-2: configuration names are unique.
    UniqueConfigName,
    "R-6.9-2",
    "6.9",
    "Optional content configuration names are unique.",
    REQUEST,
    |evidence| each(evidence.optional_content_configs.as_ref(), |c| {
        c.duplicate_name.then(|| {
            let name = String::from_utf8_lossy(c.name.as_deref().unwrap_or_default());
            format!("{} repeats the name ({name})", subject(c))
        })
    })
);

rule!(
    /// R-6.9-3: `/Order` lists every optional content group.
    OrderListsGroups,
    "R-6.9-3",
    "6.9",
    "A configuration's Order array lists every optional content group.",
    REQUEST,
    |evidence| each(evidence.optional_content_configs.as_ref(), |c| {
        (!c.groups_not_in_order.is_empty()).then(|| {
            let names: Vec<String> = c
                .groups_not_in_order
                .iter()
                .map(|n| format!("({})", String::from_utf8_lossy(n)))
                .collect();
            format!("{}: Order misses {}", subject(c), names.join(", "))
        })
    })
);

rule!(
    /// R-6.9-4: no `/AS` (auto state) entry.
    NoAutoState,
    "R-6.9-4",
    "6.9",
    "No optional content configuration dictionary has an AS entry.",
    REQUEST,
    |evidence| each(evidence.optional_content_configs.as_ref(), |c| {
        c.has_auto_state
            .then(|| format!("{} has an AS entry", subject(c)))
    })
);
