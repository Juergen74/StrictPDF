//! Inline images (ISO 32000-1 §8.9.7): header facts, and the colour
//! components of a named colour space, which the data length needs.

use strictpdf_core::{IncompleteReason, WorkBudget};
use strictpdf_document::{CategoryEntries, CategoryLookup, Deref, Document, ResourceCategory};
use strictpdf_parser::content::InlineImageHeader;
use strictpdf_parser::{Value, ValueKind};

use super::discovery::Scope;
use super::{InlineFilters, InlineFlag, InlineImageFact};

/// The entries under the full key or its abbreviation (Table 93).
fn entries<'h>(
    header: &'h InlineImageHeader,
    long: &'static [u8],
    short: &'static [u8],
) -> impl Iterator<Item = &'h Value> {
    header
        .entries
        .iter()
        .filter(move |e| e.key == long || e.key == short)
        .map(|e| &e.value)
}

pub(super) fn fact(header: &InlineImageHeader) -> InlineImageFact {
    let mut filters = entries(header, b"Filter", b"F");
    let filters = match (filters.next(), filters.next()) {
        (None, _) => InlineFilters::Names(Vec::new()),
        (Some(_), Some(_)) => InlineFilters::Malformed,
        (Some(value), None) => match &value.kind {
            ValueKind::Null => InlineFilters::Names(Vec::new()),
            ValueKind::Name(name) => InlineFilters::Names(vec![name.clone()]),
            ValueKind::Array(items) => items
                .iter()
                .map(|v| v.as_name().map(<[u8]>::to_vec))
                .collect::<Option<Vec<_>>>()
                .map_or(InlineFilters::Malformed, InlineFilters::Names),
            _ => InlineFilters::Malformed,
        },
    };
    let mut interpolate = entries(header, b"Interpolate", b"I");
    let interpolate = match (interpolate.next(), interpolate.next()) {
        (None, _) => InlineFlag::Absent,
        (Some(_), Some(_)) => InlineFlag::Malformed,
        (Some(value), None) => match value.kind {
            ValueKind::Boolean(b) => InlineFlag::Value(b),
            _ => InlineFlag::Malformed,
        },
    };
    InlineImageFact {
        filters,
        interpolate,
    }
}

/// The colour space name of the header when it must be looked up in the
/// resources: a name that is neither a device space nor an abbreviation.
pub(super) fn named_colour_space(header: &InlineImageHeader) -> Option<&[u8]> {
    let mut found = entries(header, b"ColorSpace", b"CS");
    let name = found.next()?.as_name()?;
    if found.next().is_some() {
        return None;
    }
    match name {
        b"G" | b"DeviceGray" | b"CalGray" | b"RGB" | b"DeviceRGB" | b"CalRGB" | b"CMYK"
        | b"DeviceCMYK" | b"I" | b"Indexed" => None,
        other => Some(other),
    }
}

/// The number of colour components of the colour space `name` in the
/// resources (§8.6). `Ok(None)` when the resources do not define it or it
/// has no fixed count (a Pattern space).
pub(super) fn components(
    document: &Document<'_>,
    scope: Option<&Scope>,
    name: &[u8],
    budget: &mut WorkBudget,
) -> Result<Option<u32>, IncompleteReason> {
    let Some(scope) = scope else {
        return Ok(None);
    };
    let resources = scope.resources();
    let category =
        match document.resource_category(&resources, ResourceCategory::ColorSpace, budget) {
            CategoryLookup::Present(category) => category,
            CategoryLookup::Incomplete(reason) => return Err(reason),
            _ => return Ok(None),
        };
    let entries = match document.resource_entries(&category, budget) {
        CategoryEntries::Named(entries) => entries,
        CategoryEntries::Incomplete(reason) => return Err(reason),
        _ => return Ok(None),
    };
    let Some(entry) = entries.iter().find(|e| e.name() == name && !e.duplicate) else {
        return Ok(None);
    };
    match &entry.value {
        Deref::Value(value) => space_components(document, value.value(), budget),
        Deref::Incomplete(reason) => Err(reason.clone()),
        _ => Ok(None),
    }
}

fn space_components(
    document: &Document<'_>,
    space: &Value,
    budget: &mut WorkBudget,
) -> Result<Option<u32>, IncompleteReason> {
    let by_family = |family: &[u8]| match family {
        b"DeviceGray" | b"CalGray" | b"Indexed" | b"Separation" => Some(1),
        b"DeviceRGB" | b"CalRGB" | b"Lab" => Some(3),
        b"DeviceCMYK" => Some(4),
        _ => None,
    };
    if let Some(name) = space.as_name() {
        return Ok(by_family(name));
    }
    let Some(items) = space.as_array() else {
        return Ok(None);
    };
    let Some(family) = items.first().and_then(Value::as_name) else {
        return Ok(None);
    };
    let second = |budget: &mut WorkBudget| match items.get(1).map(|v| document.deref(v, budget)) {
        Some(Deref::Value(value)) => Ok(Some(value)),
        Some(Deref::Incomplete(reason)) => Err(reason),
        _ => Ok(None),
    };
    match family {
        b"ICCBased" => Ok(second(budget)?.and_then(|stream| {
            let n = stream.value().as_dictionary()?.get(b"N");
            match n {
                strictpdf_parser::Lookup::Unique(entry) => {
                    entry.value.as_integer().and_then(|n| u32::try_from(n).ok())
                }
                _ => None,
            }
        })),
        b"DeviceN" => Ok(second(budget)?
            .and_then(|names| names.value().as_array().map(<[Value]>::len))
            .and_then(|n| u32::try_from(n).ok())),
        other => Ok(by_family(other)),
    }
}
