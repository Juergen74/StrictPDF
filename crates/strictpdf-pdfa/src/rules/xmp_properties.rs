//! ISO 19005-3 §6.6.2.3.1: XMP properties are predefined or defined in an
//! extension schema, and their values are of the defined type.
//!
//! The model follows veraPDF's `XMPProperty`: every top-level property of
//! every packet except `pdfaExtension:schemas`. A property is defined by the
//! XMP 2005 tables, by an extension schema of its own packet, or by one of
//! the Catalog's packet ("main"); for the Catalog's packet main is its own
//! packet. A non-Catalog packet's schemas extend the main packet's schemas
//! of the same namespace with their value types. For the value type, the
//! packet's own definition wins over main's, and main's over the predefined
//! one. A property with no definition has no type to be correct against, so
//! it fails both rules.

use strictpdf_verification::{EvidenceRequest, EvidenceSet, FactKind, XmpNode};

use super::xmp_schemas::{container, main_packet, packet, packet_schemas, stream};
use super::xmp_types::{EXTENSION, Schemas, Types, predefined, schemas};
use super::{each, only_if};
use crate::RuleOutcome;

const PACKETS: EvidenceRequest = EvidenceRequest::of(FactKind::XmpPackets);

/// Where a property's definition comes from.
enum Definition<'s> {
    /// Its value type and the types it is checked against.
    Extension(&'s str, &'s Types),
    Predefined(&'static str),
}

fn defined_in<'s>(schemas: &'s Schemas, property: &XmpNode) -> Option<(&'s str, &'s Types)> {
    let schema = schemas.get(&property.namespace)?;
    let value_type = schema.property(&property.name)?;
    Some((value_type, &*schema.types))
}

fn label(property: &XmpNode) -> String {
    match &property.prefix {
        Some(prefix) => format!("{prefix}:{} ({})", property.name, property.namespace),
        None => format!("{} ({})", property.name, property.namespace),
    }
}

/// `check` on every property of every packet, with the definition it
/// finds; not applicable without a property.
fn on_properties(
    evidence: &EvidenceSet,
    check: impl Fn(&XmpNode, Option<Definition<'_>>) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.xmp_packets.as_ref();
    let main = main_packet(evidence);
    let main_schemas = main
        .map(|m| schemas(container(m), &Schemas::new()))
        .unwrap_or_default();
    let outcome = each(facts, |f| {
        let p = packet(f)?;
        let current = packet_schemas(p, if f.catalog { None } else { main });
        let main = if f.catalog { &current } else { &main_schemas };
        let problems: Vec<String> = p
            .properties
            .iter()
            .filter(|property| !(property.namespace == EXTENSION && property.name == "schemas"))
            .filter_map(|property| {
                let definition = defined_in(&current, property)
                    .or_else(|| defined_in(main, property))
                    .map(|(t, types)| Definition::Extension(t, types))
                    .or_else(|| {
                        predefined()
                            .property(&property.namespace, &property.name)
                            .map(Definition::Predefined)
                    });
                check(property, definition).map(|problem| format!("{}: {problem}", label(property)))
            })
            .collect();
        (!problems.is_empty()).then(|| format!("{}: {}", stream(f), problems.join("; ")))
    });
    only_if(
        facts,
        |f| {
            packet(f).is_some_and(|p| {
                p.properties.iter().any(|property| {
                    !(property.namespace == EXTENSION && property.name == "schemas")
                })
            })
        },
        outcome,
    )
}

rule!(
    /// R-6.6.2.3.1-1: every XMP property is predefined or defined.
    PropertyDefined,
    "R-6.6.2.3.1-1",
    "6.6.2.3.1",
    "XMP properties are predefined in XMP 2005 or defined in an extension schema of the current or the Catalog's packet.",
    PACKETS,
    |evidence| on_properties(evidence, |_, definition| definition
        .is_none()
        .then(|| "not predefined and not defined in an extension schema".to_owned()))
);

rule!(
    /// R-6.6.2.3.1-2: every XMP property value is of its defined type.
    PropertyValueTypeCorrect,
    "R-6.6.2.3.1-2",
    "6.6.2.3.1",
    "XMP property values are of the type their definition gives.",
    PACKETS,
    |evidence| on_properties(evidence, |property, definition| match definition {
        None => Some("no definition, so no value type to check".to_owned()),
        Some(Definition::Extension(value_type, types)) => (!types.validate(property, value_type))
            .then(|| format!("value is not of the defined type {value_type}")),
        Some(Definition::Predefined(value_type)) =>
            (!predefined().types.validate(property, value_type))
                .then(|| format!("value is not of the predefined type {value_type}")),
    })
);
