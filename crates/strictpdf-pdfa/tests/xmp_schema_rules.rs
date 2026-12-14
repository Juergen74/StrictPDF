//! Rules over XMP properties and PDF/A extension schemas (§6.6.2.3), on
//! hand-made property trees.

#![allow(clippy::unwrap_used, clippy::panic)]

use strictpdf_core::{ByteSpan, Completeness, ObjRef, Provenance};
use strictpdf_pdfa::{Profile, Rule, RuleOutcome};
use strictpdf_verification::{
    EvidenceSet, Facts, Observation, XmpArrayKind, XmpNode, XmpPacket, XmpPacketFact, XmpReading,
    XmpValue,
};

const EXTENSION: &str = "http://www.aiim.org/pdfa/ns/extension/";
const SCHEMA: &str = "http://www.aiim.org/pdfa/ns/schema#";
const PROPERTY: &str = "http://www.aiim.org/pdfa/ns/property#";
const TYPE: &str = "http://www.aiim.org/pdfa/ns/type#";
const FIELD: &str = "http://www.aiim.org/pdfa/ns/field#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

fn node(namespace: &str, name: &str, prefix: Option<&str>, value: XmpValue) -> XmpNode {
    XmpNode {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        prefix: prefix.map(str::to_owned),
        value,
        qualifiers: Vec::new(),
    }
}

fn text(namespace: &str, prefix: &str, name: &str, value: &str) -> XmpNode {
    node(
        namespace,
        name,
        Some(prefix),
        XmpValue::Text(value.to_owned()),
    )
}

fn item(fields: Vec<XmpNode>) -> XmpNode {
    node(RDF, "li", Some("rdf"), XmpValue::Struct(fields))
}

fn array(
    namespace: &str,
    prefix: &str,
    name: &str,
    kind: XmpArrayKind,
    items: Vec<XmpNode>,
) -> XmpNode {
    node(
        namespace,
        name,
        Some(prefix),
        XmpValue::Array { kind, items },
    )
}

fn property(name: &str, value_type: &str) -> XmpNode {
    item(vec![
        text(PROPERTY, "pdfaProperty", "name", name),
        text(PROPERTY, "pdfaProperty", "valueType", value_type),
        text(PROPERTY, "pdfaProperty", "category", "internal"),
        text(PROPERTY, "pdfaProperty", "description", "d"),
    ])
}

fn mail_type() -> XmpNode {
    item(vec![
        text(TYPE, "pdfaType", "type", "mailaddress"),
        text(TYPE, "pdfaType", "namespaceURI", "urn:mail/"),
        text(TYPE, "pdfaType", "prefix", "mail"),
        text(TYPE, "pdfaType", "description", "d"),
        array(
            TYPE,
            "pdfaType",
            "field",
            XmpArrayKind::Seq,
            vec![item(vec![
                text(FIELD, "pdfaField", "name", "name"),
                text(FIELD, "pdfaField", "valueType", "Text"),
                text(FIELD, "pdfaField", "description", "d"),
            ])],
        ),
    ])
}

fn schema(properties: Vec<XmpNode>, value_types: Vec<XmpNode>) -> XmpNode {
    item(vec![
        text(SCHEMA, "pdfaSchema", "schema", "ACME"),
        text(SCHEMA, "pdfaSchema", "namespaceURI", "urn:acme/"),
        text(SCHEMA, "pdfaSchema", "prefix", "acme"),
        array(
            SCHEMA,
            "pdfaSchema",
            "property",
            XmpArrayKind::Seq,
            properties,
        ),
        array(
            SCHEMA,
            "pdfaSchema",
            "valueType",
            XmpArrayKind::Seq,
            value_types,
        ),
    ])
}

fn container(kind: XmpArrayKind, schemas: Vec<XmpNode>) -> XmpNode {
    array(EXTENSION, "pdfaExtension", "schemas", kind, schemas)
}

fn good() -> XmpNode {
    container(
        XmpArrayKind::Bag,
        vec![schema(
            vec![property("From", "mailaddress"), property("Date", "Date")],
            vec![mail_type()],
        )],
    )
}

fn fact(catalog: bool, properties: Vec<XmpNode>) -> XmpPacketFact {
    XmpPacketFact {
        stream: ObjRef {
            num: 3,
            generation: 0,
        },
        catalog,
        reading: XmpReading::Packet(XmpPacket {
            header: None,
            encoding: "UTF-8",
            repaired: false,
            has_rdf: true,
            properties,
        }),
    }
}

fn evaluate(id: &str, facts: Vec<XmpPacketFact>) -> RuleOutcome {
    let rule: &dyn Rule = *Profile::pdfa3b()
        .rules()
        .iter()
        .find(|rule| rule.id().0 == id)
        .unwrap();
    let mut set = EvidenceSet::default();
    set.xmp_packets = Some(Facts {
        observations: facts
            .into_iter()
            .map(|fact| Observation {
                fact,
                provenance: Provenance::at(ByteSpan { start: 0, end: 1 }),
            })
            .collect(),
        completeness: Completeness::Complete,
    });
    rule.evaluate(&set)
}

fn on(id: &str, container: XmpNode) -> RuleOutcome {
    evaluate(id, vec![fact(true, vec![container])])
}

fn failed(outcome: &RuleOutcome) -> bool {
    matches!(outcome, RuleOutcome::Failed(_))
}

const ALL: [&str; 19] = [
    "R-6.6.2.3.2-1",
    "R-6.6.2.3.3-1",
    "R-6.6.2.3.3-2",
    "R-6.6.2.3.3-3",
    "R-6.6.2.3.3-4",
    "R-6.6.2.3.3-5",
    "R-6.6.2.3.3-6",
    "R-6.6.2.3.3-7",
    "R-6.6.2.3.3-8",
    "R-6.6.2.3.3-9",
    "R-6.6.2.3.3-10",
    "R-6.6.2.3.3-11",
    "R-6.6.2.3.3-12",
    "R-6.6.2.3.3-13",
    "R-6.6.2.3.3-14",
    "R-6.6.2.3.3-15",
    "R-6.6.2.3.3-16",
    "R-6.6.2.3.3-17",
    "R-6.6.2.3.3-18",
];

#[test]
fn a_well_formed_extension_schema_passes() {
    for id in ALL {
        assert_eq!(on(id, good()), RuleOutcome::Passed, "{id}");
    }
    // Without a container nothing applies.
    for id in ALL {
        assert_eq!(
            evaluate(id, vec![fact(true, vec![])]),
            RuleOutcome::NotApplicable,
            "{id}"
        );
    }
}

#[test]
fn container_and_definition_problems() {
    assert!(failed(&on(
        "R-6.6.2.3.3-1",
        container(XmpArrayKind::Seq, vec![])
    )));
    let mut renamed = good();
    renamed.prefix = Some("pdfaExt".into());
    assert!(failed(&on("R-6.6.2.3.3-1", renamed)));
    // A schema without pdfaSchema:schema, and with a foreign field.
    let mut fields = match schema(vec![], vec![]).value {
        XmpValue::Struct(fields) => fields,
        _ => unreachable!(),
    };
    fields.remove(0);
    fields.push(text("urn:other", "o", "extra", "x"));
    let odd = container(XmpArrayKind::Bag, vec![item(fields)]);
    assert!(failed(&on("R-6.6.2.3.3-2", odd.clone())));
    assert!(failed(&on("R-6.6.2.3.2-1", odd.clone())));
    assert_eq!(on("R-6.6.2.3.3-3", odd), RuleOutcome::Passed);
    // A property list that is a Bag.
    let bag = container(
        XmpArrayKind::Bag,
        vec![item(vec![
            text(SCHEMA, "pdfaSchema", "schema", "s"),
            text(SCHEMA, "pdfaSchema", "namespaceURI", "urn:s/"),
            text(SCHEMA, "pdfaSchema", "prefix", "s"),
            array(SCHEMA, "pdfaSchema", "property", XmpArrayKind::Bag, vec![]),
        ])],
    );
    assert!(failed(&on("R-6.6.2.3.3-5", bag)));
}

#[test]
fn value_types_must_be_defined() {
    let undefined = container(
        XmpArrayKind::Bag,
        vec![schema(vec![property("From", "mailaddress")], vec![])],
    );
    assert!(failed(&on("R-6.6.2.3.3-8", undefined)));
    let choice = container(
        XmpArrayKind::Bag,
        vec![schema(
            vec![
                property("A", "Closed Choice of Integer"),
                property("B", "seq ResourceEvent"),
            ],
            vec![],
        )],
    );
    assert_eq!(on("R-6.6.2.3.3-8", choice), RuleOutcome::Passed);
    // A type defined in the Catalog's packet is known in another packet's
    // schema with the same namespace.
    let other = container(
        XmpArrayKind::Bag,
        vec![schema(vec![property("From", "mailaddress")], vec![])],
    );
    assert_eq!(
        evaluate(
            "R-6.6.2.3.3-8",
            vec![fact(true, vec![good()]), fact(false, vec![other])]
        ),
        RuleOutcome::Passed
    );
    let mut bad_category = good();
    if let XmpValue::Array { items, .. } = &mut bad_category.value
        && let XmpValue::Struct(fields) = &mut items[0].value
        && let XmpValue::Array {
            items: properties, ..
        } = &mut fields[3].value
        && let XmpValue::Struct(p) = &mut properties[0].value
    {
        p[2] = text(PROPERTY, "pdfaProperty", "category", "external-ish");
    }
    assert!(failed(&on("R-6.6.2.3.3-9", bad_category)));
}

const ACME: &str = "urn:acme/";
const PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

fn mail(field_namespace: &str) -> XmpNode {
    node(
        ACME,
        "From",
        Some("acme"),
        XmpValue::Struct(vec![text(field_namespace, "mail", "name", "Ann")]),
    )
}

fn title() -> XmpNode {
    let mut default = text(RDF, "rdf", "li", "Title");
    default
        .qualifiers
        .push(text(XML, "xml", "lang", "x-default"));
    array(DC, "dc", "title", XmpArrayKind::Alt, vec![default])
}

fn properties(id: &str, properties: Vec<XmpNode>) -> RuleOutcome {
    let mut all = vec![good()];
    all.extend(properties);
    evaluate(id, vec![fact(true, all)])
}

#[test]
fn defined_properties_of_the_right_type_pass() {
    let valid = || {
        vec![
            text(PDFAID, "pdfaid", "part", "3"),
            title(),
            mail("urn:mail/"),
            text(ACME, "acme", "Date", "2024-01-02T10:20:30+01:00"),
        ]
    };
    for id in ["R-6.6.2.3.1-1", "R-6.6.2.3.1-2"] {
        assert_eq!(properties(id, valid()), RuleOutcome::Passed, "{id}");
        // The container itself is not a property.
        assert_eq!(on(id, good()), RuleOutcome::NotApplicable, "{id}");
    }
}

#[test]
fn undefined_properties_fail_both_rules() {
    let other = || vec![text(ACME, "acme", "Other", "x")];
    for id in ["R-6.6.2.3.1-1", "R-6.6.2.3.1-2"] {
        assert!(failed(&properties(id, other())), "{id}");
        // A property in the right namespace but in a schema without a
        // property array is undefined too.
        let packet = vec![
            container(
                XmpArrayKind::Bag,
                vec![item(vec![
                    text(SCHEMA, "pdfaSchema", "namespaceURI", ACME),
                    text(SCHEMA, "pdfaSchema", "prefix", "acme"),
                ])],
            ),
            text(ACME, "acme", "Date", "2024"),
        ];
        assert!(failed(&evaluate(id, vec![fact(true, packet)])), "{id}");
    }
}

#[test]
fn values_must_match_their_type() {
    let cases = [
        text(PDFAID, "pdfaid", "part", "three"),
        text(ACME, "acme", "Date", "yesterday"),
        mail("urn:other/"),
        array(DC, "dc", "title", XmpArrayKind::Seq, vec![]),
        text(DC, "dc", "title", "plain"),
    ];
    for case in cases {
        let name = case.name.clone();
        assert_eq!(
            properties("R-6.6.2.3.1-1", vec![case.clone()]),
            RuleOutcome::Passed,
            "{name}"
        );
        assert!(failed(&properties("R-6.6.2.3.1-2", vec![case])), "{name}");
    }
}

#[test]
fn other_packets_use_the_catalog_packet_schemas() {
    let page = |properties: Vec<XmpNode>| fact(false, properties);
    for id in ["R-6.6.2.3.1-1", "R-6.6.2.3.1-2"] {
        let outcome = evaluate(
            id,
            vec![fact(true, vec![good()]), page(vec![mail("urn:mail/")])],
        );
        assert_eq!(outcome, RuleOutcome::Passed, "{id}");
        // Without the Catalog's schemas the page property is undefined.
        let outcome = evaluate(id, vec![fact(true, vec![]), page(vec![mail("urn:mail/")])]);
        assert!(failed(&outcome), "{id}");
        // The Catalog packet does not see a page packet's schemas.
        let outcome = evaluate(
            id,
            vec![fact(true, vec![mail("urn:mail/")]), page(vec![good()])],
        );
        assert!(failed(&outcome), "{id}");
    }
}
