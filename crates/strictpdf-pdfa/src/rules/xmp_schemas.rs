//! ISO 19005-3 §6.6.2.3.2 and §6.6.2.3.3: PDF/A extension schemas in XMP.
//!
//! The rules read the `pdfaExtension:schemas` property of every packet's
//! tree. Which value types count as defined follows veraPDF's model: the
//! XMP 2005 types predefined for PDF/A-2 and -3, plus the value types of
//! the schema with the same namespace URI (in this packet, and for packets
//! other than the Catalog's also in the Catalog's packet). A schema that
//! has no `pdfaSchema:property` array is not registered, so its properties
//! see only the basic simple types.

use std::rc::Rc;

use strictpdf_verification::{
    EvidenceRequest, EvidenceSet, FactKind, XmpArrayKind, XmpNode, XmpPacket, XmpPacketFact,
    XmpReading, XmpValue,
};

use super::xmp_types::{
    EXTENSION, FIELD, PROPERTY, SCHEMA, Schemas, TYPE, Types, children, is_array, schemas,
};
use super::{each, only_if};
use crate::RuleOutcome;

const PACKETS: EvidenceRequest = EvidenceRequest::of(FactKind::XmpPackets);

fn child<'n>(node: &'n XmpNode, namespace: &str, name: &str) -> Option<&'n XmpNode> {
    children(node)
        .iter()
        .find(|c| c.namespace == namespace && c.name == name)
}

fn items(node: Option<&XmpNode>) -> &[XmpNode] {
    match node.map(|n| &n.value) {
        Some(XmpValue::Array { items, .. }) => items,
        _ => &[],
    }
}

fn is_simple(node: &XmpNode) -> bool {
    node.text().is_some()
}

fn value(node: &XmpNode) -> &str {
    node.text().unwrap_or_default()
}

pub(super) fn container(packet: &XmpPacket) -> Option<&XmpNode> {
    packet.property(EXTENSION, "schemas")
}

/// The schema definitions of a packet's container.
fn definitions(packet: &XmpPacket) -> &[XmpNode] {
    match container(packet) {
        Some(c) if is_array(c) => items(Some(c)),
        _ => &[],
    }
}

/// The extension schemas a packet defines; for a packet other than the
/// Catalog's, extending those of the Catalog's packet (`main`).
pub(super) fn packet_schemas(packet: &XmpPacket, main: Option<&XmpPacket>) -> Schemas {
    let base = match main {
        Some(main) => schemas(container(main), &Schemas::new()),
        None => Schemas::new(),
    };
    schemas(container(packet), &base)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Definition,
    Property,
    ValueType,
    Field,
}

/// One extension schema object, with the value types it may use.
struct Object<'p> {
    kind: Kind,
    label: String,
    node: &'p XmpNode,
    known: Rc<Types>,
}

fn objects<'p>(packet: &'p XmpPacket, main: Option<&XmpPacket>) -> Vec<Object<'p>> {
    let registry = packet_schemas(packet, main);
    let basic = Rc::new(Types::simple());
    let mut found = Vec::new();
    for (d, schema) in definitions(packet).iter().enumerate() {
        let namespace = child(schema, SCHEMA, "namespaceURI").map(value);
        let known = namespace
            .and_then(|n| registry.get(n))
            .map(|s| Rc::clone(&s.types))
            .unwrap_or_else(|| Rc::clone(&basic));
        let label = format!("extension schema {}", d + 1);
        for (p, property) in items(child(schema, SCHEMA, "property")).iter().enumerate() {
            found.push(Object {
                kind: Kind::Property,
                label: format!("{label}, property {}", p + 1),
                node: property,
                known: Rc::clone(&known),
            });
        }
        for (v, value_type) in items(child(schema, SCHEMA, "valueType")).iter().enumerate() {
            let type_label = format!("{label}, value type {}", v + 1);
            for (f, field) in items(child(value_type, TYPE, "field")).iter().enumerate() {
                found.push(Object {
                    kind: Kind::Field,
                    label: format!("{type_label}, field {}", f + 1),
                    node: field,
                    known: Rc::clone(&known),
                });
            }
            found.push(Object {
                kind: Kind::ValueType,
                label: type_label,
                node: value_type,
                known: Rc::clone(&known),
            });
        }
        found.push(Object {
            kind: Kind::Definition,
            label,
            node: schema,
            known,
        });
    }
    found
}

pub(super) fn packet(fact: &XmpPacketFact) -> Option<&XmpPacket> {
    match &fact.reading {
        XmpReading::Packet(packet) => Some(packet),
        _ => None,
    }
}

pub(super) fn stream(fact: &XmpPacketFact) -> String {
    format!(
        "metadata stream {} {}",
        fact.stream.num, fact.stream.generation
    )
}

/// The Catalog's packet, if it reads.
pub(super) fn main_packet(evidence: &EvidenceSet) -> Option<&XmpPacket> {
    evidence.xmp_packets.as_ref().and_then(|f| {
        f.observations
            .iter()
            .find(|o| o.fact.catalog)
            .and_then(|o| packet(&o.fact))
    })
}

/// `check` on every object of `kinds`; not applicable without one.
fn on_objects(
    evidence: &EvidenceSet,
    kinds: &[Kind],
    check: impl Fn(&Object<'_>) -> Option<String>,
) -> RuleOutcome {
    let facts = evidence.xmp_packets.as_ref();
    let main = main_packet(evidence);
    let of_packet = |f: &XmpPacketFact| -> Vec<(String, Option<String>)> {
        let Some(p) = packet(f) else {
            return Vec::new();
        };
        let main = if f.catalog { None } else { main };
        objects(p, main)
            .iter()
            .filter(|o| kinds.contains(&o.kind))
            .map(|o| (o.label.clone(), check(o)))
            .collect()
    };
    let outcome = each(facts, |f| {
        let problems: Vec<String> = of_packet(f)
            .into_iter()
            .filter_map(|(label, problem)| problem.map(|p| format!("{label}: {p}")))
            .collect();
        (!problems.is_empty()).then(|| format!("{}: {}", stream(f), problems.join("; ")))
    });
    only_if(facts, |f| !of_packet(f).is_empty(), outcome)
}

/// A required text field written with `prefix`.
fn text(node: &XmpNode, namespace: &str, name: &str, prefix: &str) -> Option<String> {
    let Some(field) = child(node, namespace, name) else {
        return Some(format!("no {prefix}:{name}"));
    };
    if !is_simple(field) {
        return Some(format!("{prefix}:{name} is not text"));
    }
    written_with(field, name, prefix)
}

fn written_with(field: &XmpNode, name: &str, prefix: &str) -> Option<String> {
    match field.prefix.as_deref() {
        Some(p) if p == prefix => None,
        Some(p) => Some(format!("{name} has prefix {p}, not {prefix}")),
        None => Some(format!("{name} has no prefix, not {prefix}")),
    }
}

/// A required value type: text, defined, written with `prefix`.
fn value_type(object: &Object<'_>, namespace: &str, prefix: &str) -> Option<String> {
    if let Some(problem) = text(object.node, namespace, "valueType", prefix) {
        return Some(problem);
    }
    let name = child(object.node, namespace, "valueType").map(value)?;
    (!object.known.is_known(name)).then(|| format!("value type {name} is not defined"))
}

/// An optional ordered array written with `prefix`, if any.
fn sequence(node: &XmpNode, namespace: &str, name: &str, prefix: &str) -> Option<String> {
    let field = child(node, namespace, name)?;
    let ordered = matches!(
        field.value,
        XmpValue::Array {
            kind: XmpArrayKind::Seq | XmpArrayKind::Alt,
            ..
        }
    );
    if !ordered {
        return Some(format!("{prefix}:{name} is not a Seq"));
    }
    match field.prefix.as_deref() {
        None => None,
        Some(_) => written_with(field, name, prefix),
    }
}

rule!(
    /// R-6.6.2.3.2-1: extension schema objects have only their own fields.
    NoUndefinedFields,
    "R-6.6.2.3.2-1",
    "6.6.2.3.2",
    "Extension schema definitions, properties, value types and fields contain no undefined fields.",
    PACKETS,
    |evidence| on_objects(
        evidence,
        &[
            Kind::Definition,
            Kind::Property,
            Kind::ValueType,
            Kind::Field
        ],
        |o| {
            let (namespace, names): (&str, &[&str]) = match o.kind {
                Kind::Definition => (
                    SCHEMA,
                    &["namespaceURI", "prefix", "property", "schema", "valueType"],
                ),
                Kind::Property => (PROPERTY, &["category", "description", "name", "valueType"]),
                Kind::ValueType => (
                    TYPE,
                    &["namespaceURI", "prefix", "field", "description", "type"],
                ),
                Kind::Field => (FIELD, &["description", "name", "valueType"]),
            };
            // As in veraPDF, the items of an object that is an array are
            // its children too, and none of them is a defined field.
            let undefined: Vec<String> = children(o.node)
                .iter()
                .filter(|c| c.namespace != namespace || !names.contains(&c.name.as_str()))
                .map(|c| format!("{}({})", c.name, c.namespace))
                .collect();
            (!undefined.is_empty()).then(|| format!("undefined fields {}", undefined.join(", ")))
        }
    )
);

rule!(
    /// R-6.6.2.3.3-1: the container is a Bag written with `pdfaExtension`.
    SchemasContainer,
    "R-6.6.2.3.3-1",
    "6.6.2.3.3",
    "The pdfaExtension:schemas container is a Bag with the prefix pdfaExtension.",
    PACKETS,
    |evidence| {
        let facts = evidence.xmp_packets.as_ref();
        let outcome = each(facts, |f| {
            let c = container(packet(f)?)?;
            let bag = matches!(
                c.value,
                XmpValue::Array {
                    kind: XmpArrayKind::Bag,
                    ..
                }
            );
            let problem = if bag {
                written_with(c, "schemas", "pdfaExtension")?
            } else {
                "pdfaExtension:schemas is not a Bag".to_owned()
            };
            Some(format!("{}: {problem}", stream(f)))
        });
        only_if(facts, |f| packet(f).and_then(container).is_some(), outcome)
    }
);

rule!(
    /// R-6.6.2.3.3-2: a schema has a text `pdfaSchema:schema`.
    SchemaName,
    "R-6.6.2.3.3-2",
    "6.6.2.3.3",
    "An extension schema has a schema description of type Text with the prefix pdfaSchema.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Definition], |o| text(
        o.node,
        SCHEMA,
        "schema",
        "pdfaSchema"
    ))
);

rule!(
    /// R-6.6.2.3.3-3: a schema has a `pdfaSchema:namespaceURI`.
    SchemaNamespace,
    "R-6.6.2.3.3-3",
    "6.6.2.3.3",
    "An extension schema has a namespace URI with the prefix pdfaSchema.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Definition], |o| text(
        o.node,
        SCHEMA,
        "namespaceURI",
        "pdfaSchema"
    ))
);

rule!(
    /// R-6.6.2.3.3-4: a schema has a text `pdfaSchema:prefix`.
    SchemaPrefix,
    "R-6.6.2.3.3-4",
    "6.6.2.3.3",
    "An extension schema has a preferred prefix of type Text with the prefix pdfaSchema.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Definition], |o| text(
        o.node,
        SCHEMA,
        "prefix",
        "pdfaSchema"
    ))
);

rule!(
    /// R-6.6.2.3.3-5: `pdfaSchema:property`, if any, is a Seq.
    SchemaProperties,
    "R-6.6.2.3.3-5",
    "6.6.2.3.3",
    "An extension schema's property list, if any, is a Seq with the prefix pdfaSchema.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Definition], |o| sequence(
        o.node,
        SCHEMA,
        "property",
        "pdfaSchema"
    ))
);

rule!(
    /// R-6.6.2.3.3-6: `pdfaSchema:valueType`, if any, is a Seq.
    SchemaValueTypes,
    "R-6.6.2.3.3-6",
    "6.6.2.3.3",
    "An extension schema's value type list, if any, is a Seq with the prefix pdfaSchema.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Definition], |o| sequence(
        o.node,
        SCHEMA,
        "valueType",
        "pdfaSchema"
    ))
);

rule!(
    /// R-6.6.2.3.3-7: a property has a text `pdfaProperty:name`.
    PropertyName,
    "R-6.6.2.3.3-7",
    "6.6.2.3.3",
    "An extension schema property has a name of type Text with the prefix pdfaProperty.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Property], |o| text(
        o.node,
        PROPERTY,
        "name",
        "pdfaProperty"
    ))
);

rule!(
    /// R-6.6.2.3.3-8: a property's value type is defined.
    PropertyValueType,
    "R-6.6.2.3.3-8",
    "6.6.2.3.3",
    "An extension schema property has a defined value type with the prefix pdfaProperty.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Property], |o| value_type(
        o,
        PROPERTY,
        "pdfaProperty"
    ))
);

rule!(
    /// R-6.6.2.3.3-9: a property's category is external or internal.
    PropertyCategory,
    "R-6.6.2.3.3-9",
    "6.6.2.3.3",
    "An extension schema property has the category external or internal with the prefix pdfaProperty.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Property], |o| {
        if let Some(problem) = text(o.node, PROPERTY, "category", "pdfaProperty") {
            return Some(problem);
        }
        let category = child(o.node, PROPERTY, "category").map(value)?;
        (!matches!(category, "external" | "internal"))
            .then(|| format!("category {category} is not external or internal"))
    })
);

rule!(
    /// R-6.6.2.3.3-10: a property has a text `pdfaProperty:description`.
    PropertyDescription,
    "R-6.6.2.3.3-10",
    "6.6.2.3.3",
    "An extension schema property has a description of type Text with the prefix pdfaProperty.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Property], |o| text(
        o.node,
        PROPERTY,
        "description",
        "pdfaProperty"
    ))
);

rule!(
    /// R-6.6.2.3.3-11: a value type has a text `pdfaType:type`.
    ValueTypeName,
    "R-6.6.2.3.3-11",
    "6.6.2.3.3",
    "An extension schema value type has a type name of type Text with the prefix pdfaType.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::ValueType], |o| text(
        o.node, TYPE, "type", "pdfaType"
    ))
);

rule!(
    /// R-6.6.2.3.3-12: a value type has a `pdfaType:namespaceURI`.
    ValueTypeNamespace,
    "R-6.6.2.3.3-12",
    "6.6.2.3.3",
    "An extension schema value type has a namespace URI with the prefix pdfaType.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::ValueType], |o| text(
        o.node,
        TYPE,
        "namespaceURI",
        "pdfaType"
    ))
);

rule!(
    /// R-6.6.2.3.3-13: a value type has a text `pdfaType:prefix`.
    ValueTypePrefix,
    "R-6.6.2.3.3-13",
    "6.6.2.3.3",
    "An extension schema value type has a preferred prefix of type Text with the prefix pdfaType.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::ValueType], |o| text(
        o.node, TYPE, "prefix", "pdfaType"
    ))
);

rule!(
    /// R-6.6.2.3.3-14: a value type has a text `pdfaType:description`.
    ValueTypeDescription,
    "R-6.6.2.3.3-14",
    "6.6.2.3.3",
    "An extension schema value type has a description of type Text with the prefix pdfaType.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::ValueType], |o| text(
        o.node,
        TYPE,
        "description",
        "pdfaType"
    ))
);

rule!(
    /// R-6.6.2.3.3-15: `pdfaType:field`, if any, is a Seq.
    ValueTypeFields,
    "R-6.6.2.3.3-15",
    "6.6.2.3.3",
    "An extension schema value type's field list, if any, is a Seq with the prefix pdfaType.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::ValueType], |o| sequence(
        o.node, TYPE, "field", "pdfaType"
    ))
);

rule!(
    /// R-6.6.2.3.3-16: a field has a text `pdfaField:name`.
    FieldName,
    "R-6.6.2.3.3-16",
    "6.6.2.3.3",
    "An extension schema field has a name of type Text with the prefix pdfaField.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Field], |o| text(
        o.node,
        FIELD,
        "name",
        "pdfaField"
    ))
);

rule!(
    /// R-6.6.2.3.3-17: a field's value type is defined.
    FieldValueType,
    "R-6.6.2.3.3-17",
    "6.6.2.3.3",
    "An extension schema field has a defined value type with the prefix pdfaField.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Field], |o| value_type(
        o,
        FIELD,
        "pdfaField"
    ))
);

rule!(
    /// R-6.6.2.3.3-18: a field has a text `pdfaField:description`.
    FieldDescription,
    "R-6.6.2.3.3-18",
    "6.6.2.3.3",
    "An extension schema field has a description of type Text with the prefix pdfaField.",
    PACKETS,
    |evidence| on_objects(evidence, &[Kind::Field], |o| text(
        o.node,
        FIELD,
        "description",
        "pdfaField"
    ))
);
