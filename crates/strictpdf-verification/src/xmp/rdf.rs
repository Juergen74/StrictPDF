//! XMP's RDF serialization (XMP Specification Part 1, §7), read from the
//! `rdf:RDF` element into a property tree.
//!
//! The structure and the problems it reports follow the RDF reader of the
//! XMP Toolkit as veraPDF uses it, so that "the serialization is valid"
//! means the same thing here: for example duplicate properties, comments
//! between node elements and `rdf:parseType="Literal"` are problems.

use super::xml::{Element, Name, Node, XML_NS};
use super::{XmpArrayKind, XmpNode, XmpValue};

pub(crate) const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const DC_DEPRECATED_NS: &str = "http://purl.org/dc/1.1/";

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Term {
    Other,
    Rdf,
    Id,
    About,
    ParseType,
    Resource,
    NodeId,
    Datatype,
    Description,
    Li,
    Old,
}

impl Term {
    fn is_core(self) -> bool {
        matches!(
            self,
            Term::Rdf
                | Term::Id
                | Term::About
                | Term::ParseType
                | Term::Resource
                | Term::NodeId
                | Term::Datatype
        )
    }

    fn is_property_element(self) -> bool {
        !matches!(self, Term::Description | Term::Old) && !self.is_core()
    }
}

/// The term of an element name, or of an attribute of an element whose
/// namespace is `owner`.
fn term(name: &Name, owner: Option<&Name>) -> Term {
    let rdf = name.namespace.as_deref() == Some(RDF_NS)
        || (name.namespace.is_none()
            && matches!(name.local.as_str(), "about" | "ID")
            && owner.is_some_and(|o| o.namespace.as_deref() == Some(RDF_NS)));
    if !rdf {
        return Term::Other;
    }
    match name.local.as_str() {
        "li" => Term::Li,
        "parseType" => Term::ParseType,
        "Description" => Term::Description,
        "about" => Term::About,
        "resource" => Term::Resource,
        "RDF" => Term::Rdf,
        "ID" => Term::Id,
        "nodeID" => Term::NodeId,
        "datatype" => Term::Datatype,
        "aboutEach" | "aboutEachPrefix" | "bagID" => Term::Old,
        _ => Term::Other,
    }
}

fn is_lang(name: &Name) -> bool {
    name.is(XML_NS, "lang")
}

fn is_rdf(name: &Name, local: &str) -> bool {
    name.is(RDF_NS, local)
}

/// Java's `Character.isWhitespace`.
fn is_java_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | '\u{1C}'..='\u{1F}'
    ) || (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{A0}' | '\u{2007}' | '\u{202F}'))
}

fn is_whitespace_node(node: &Node) -> bool {
    matches!(node, Node::Text(text) if text.chars().all(is_java_space))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Simple,
    Struct,
    Array(XmpArrayKind),
}

/// A node while it is built.
#[derive(Debug, Clone)]
struct Build {
    namespace: String,
    name: String,
    prefix: Option<String>,
    text: String,
    uri: bool,
    kind: Kind,
    children: Vec<Build>,
    qualifiers: Vec<Build>,
    has_value_child: bool,
}

impl Build {
    fn new(namespace: String, name: String, prefix: Option<String>) -> Self {
        Build {
            namespace,
            name,
            prefix,
            text: String::new(),
            uri: false,
            kind: Kind::Simple,
            children: Vec::new(),
            qualifiers: Vec::new(),
            has_value_child: false,
        }
    }

    fn is(&self, namespace: &str, name: &str) -> bool {
        self.namespace == namespace && self.name == name
    }

    fn has_language(&self) -> bool {
        self.qualifiers.iter().any(|q| q.is(XML_NS, "lang"))
    }

    fn add_qualifier(&mut self, qualifier: Build) -> Result<()> {
        if self
            .qualifiers
            .iter()
            .any(|q| q.is(&qualifier.namespace, &qualifier.name))
        {
            return Err("duplicate qualifier");
        }
        self.qualifiers.push(qualifier);
        Ok(())
    }

    fn finish(self) -> XmpNode {
        let value = match self.kind {
            Kind::Simple if self.uri => XmpValue::Uri(self.text),
            Kind::Simple => XmpValue::Text(self.text),
            Kind::Struct => {
                XmpValue::Struct(self.children.into_iter().map(Build::finish).collect())
            }
            Kind::Array(kind) => XmpValue::Array {
                kind,
                items: self.children.into_iter().map(Build::finish).collect(),
            },
        };
        XmpNode {
            namespace: self.namespace,
            name: self.name,
            prefix: self.prefix,
            value,
            qualifiers: self.qualifiers.into_iter().map(Build::finish).collect(),
        }
    }
}

fn qualifier(namespace: &str, name: &str, prefix: &str, text: &str) -> Build {
    let mut q = Build::new(
        namespace.to_owned(),
        name.to_owned(),
        Some(prefix.to_owned()),
    );
    q.text = text.to_owned();
    q
}

fn lang_qualifier(text: &str) -> Build {
    qualifier(XML_NS, "lang", "xml", text)
}

/// A node named after an element or attribute.
fn named(name: &Name) -> Result<Build> {
    let Some(namespace) = name.namespace.as_deref() else {
        return Err("an XMP element or attribute outside any namespace");
    };
    let namespace = if namespace == DC_DEPRECATED_NS {
        DC_NS
    } else {
        namespace
    };
    Ok(Build::new(
        namespace.to_owned(),
        name.local.clone(),
        name.prefix.clone(),
    ))
}

struct Reader {
    /// The value of the top-level `rdf:about` attributes.
    about: Option<String>,
}

/// Reads the properties under `rdf`, the `rdf:RDF` element.
pub(crate) fn read(rdf: &Element) -> Result<Vec<XmpNode>> {
    let mut reader = Reader { about: None };
    let mut root = Build::new(String::new(), String::new(), None);
    for child in &rdf.children {
        if !is_whitespace_node(child) {
            reader.node_element(child, &mut root, true)?;
        }
    }
    Ok(root.children.into_iter().map(Build::finish).collect())
}

impl Reader {
    /// Adds `child` to `parent`, with the XMP Toolkit's checks.
    fn add_child(parent: &mut Build, child: Build, top: bool) -> Result<()> {
        let is_value = child.is(RDF_NS, "value");
        let is_item = child.is(RDF_NS, "li");
        if !is_item
            && parent
                .children
                .iter()
                .any(|c| c.is(&child.namespace, &child.name))
        {
            return Err("duplicate property or field");
        }
        if is_value {
            if top || parent.kind != Kind::Struct {
                return Err("misplaced rdf:value element");
            }
            parent.has_value_child = true;
            parent.children.insert(0, child);
            return Ok(());
        }
        if is_item && (top || !matches!(parent.kind, Kind::Array(_))) {
            return Err("misplaced rdf:li element");
        }
        parent.children.push(child);
        Ok(())
    }

    fn node_element(&mut self, node: &Node, parent: &mut Build, top: bool) -> Result<()> {
        let Some(element) = node.element() else {
            return Err(if top {
                "top level typed node not allowed"
            } else {
                "node element expected"
            });
        };
        match term(&element.name, None) {
            Term::Description => {}
            Term::Other if top => return Err("top level typed node not allowed"),
            Term::Other => {}
            _ => return Err("node element must be rdf:Description or typed node"),
        }
        self.node_element_attributes(element, parent, top)?;
        self.property_element_list(element, parent, top)
    }

    fn node_element_attributes(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        let mut exclusive = 0;
        for attribute in &element.attributes {
            if attribute.name.is_namespace_declaration() {
                continue;
            }
            match term(&attribute.name, Some(&element.name)) {
                t @ (Term::Id | Term::NodeId | Term::About) => {
                    if exclusive > 0 {
                        return Err("mutually exclusive about, ID and nodeID attributes");
                    }
                    exclusive += 1;
                    if top && t == Term::About {
                        match self.about.as_deref() {
                            Some(about) if !about.is_empty() => {
                                if about != attribute.value && !attribute.value.is_empty() {
                                    return Err("mismatched top level rdf:about values");
                                }
                            }
                            _ => self.about = Some(attribute.value.clone()),
                        }
                    }
                }
                Term::Other => {
                    let mut child = named(&attribute.name)?;
                    child.text = attribute.value.clone();
                    Self::add_child(parent, child, top)?;
                }
                _ => return Err("invalid node element attribute"),
            }
        }
        Ok(())
    }

    fn property_element_list(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        for child in &element.children {
            if is_whitespace_node(child) {
                continue;
            }
            let Some(child) = child.element() else {
                return Err("expected property element node not found");
            };
            self.property_element(child, parent, top)?;
        }
        Ok(())
    }

    fn property_element(&mut self, element: &Element, parent: &mut Build, top: bool) -> Result<()> {
        if !term(&element.name, None).is_property_element() {
            return Err("invalid property element name");
        }
        let attributes: Vec<_> = element
            .attributes
            .iter()
            .filter(|a| !a.name.is_namespace_declaration())
            .collect();
        if attributes.len() > 3 {
            return self.empty_property_element(element, parent, top);
        }
        for attribute in attributes {
            if is_lang(&attribute.name) {
                continue;
            }
            return if is_rdf(&attribute.name, "datatype") {
                self.literal_property_element(element, parent, top)
            } else if !is_rdf(&attribute.name, "parseType") {
                self.empty_property_element(element, parent, top)
            } else {
                match attribute.value.as_str() {
                    "Literal" => Err("parseType Literal property element not allowed"),
                    "Resource" => self.parse_type_resource(element, parent, top),
                    "Collection" => Err("parseType Collection property element not allowed"),
                    _ => Err("parseType other property element not allowed"),
                }
            };
        }
        if element.children.is_empty() {
            self.empty_property_element(element, parent, top)
        } else if element.children.iter().any(|c| !matches!(c, Node::Text(_))) {
            self.resource_property_element(element, parent, top)
        } else {
            self.literal_property_element(element, parent, top)
        }
    }

    fn resource_property_element(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        if top && element.name.qualified() == "iX:changes" {
            return Ok(());
        }
        let mut compound = named(&element.name)?;
        for attribute in &element.attributes {
            if attribute.name.is_namespace_declaration() || is_rdf(&attribute.name, "ID") {
                continue;
            }
            if is_lang(&attribute.name) {
                compound.add_qualifier(lang_qualifier(&attribute.value))?;
            } else {
                return Err("invalid attribute for resource property element");
            }
        }
        let mut found = false;
        for child in &element.children {
            if is_whitespace_node(child) {
                continue;
            }
            let Some(node) = child.element().filter(|_| !found) else {
                return Err(if found {
                    "invalid child of resource property element"
                } else {
                    "children of resource property element must be XML elements"
                });
            };
            let in_rdf = node.name.namespace.as_deref() == Some(RDF_NS);
            compound.kind = match node.name.local.as_str() {
                "Bag" if in_rdf => Kind::Array(XmpArrayKind::Bag),
                "Seq" if in_rdf => Kind::Array(XmpArrayKind::Seq),
                "Alt" if in_rdf => Kind::Array(XmpArrayKind::Alt),
                local => {
                    if !in_rdf && local != "Description" {
                        let Some(namespace) = &node.name.namespace else {
                            return Err("an XMP element outside any namespace");
                        };
                        let type_name = format!("{namespace}:{local}");
                        compound.add_qualifier(qualifier(RDF_NS, "type", "rdf", &type_name))?;
                    }
                    Kind::Struct
                }
            };
            self.node_element(child, &mut compound, false)?;
            if compound.has_value_child {
                fixup_qualified(&mut compound)?;
            }
            found = true;
        }
        if !found {
            return Err("missing child of resource property element");
        }
        Self::add_child(parent, compound, top)
    }

    fn literal_property_element(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        let mut child = named(&element.name)?;
        for attribute in &element.attributes {
            if attribute.name.is_namespace_declaration() {
                continue;
            }
            if is_lang(&attribute.name) {
                child.add_qualifier(lang_qualifier(&attribute.value))?;
            } else if !is_rdf(&attribute.name, "ID") && !is_rdf(&attribute.name, "datatype") {
                return Err("invalid attribute for literal property element");
            }
        }
        for node in &element.children {
            match node {
                Node::Text(text) => child.text.push_str(text),
                _ => return Err("invalid child of literal property element"),
            }
        }
        Self::add_child(parent, child, top)
    }

    fn parse_type_resource(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        let mut compound = named(&element.name)?;
        compound.kind = Kind::Struct;
        for attribute in &element.attributes {
            if attribute.name.is_namespace_declaration()
                || is_rdf(&attribute.name, "ID")
                || is_rdf(&attribute.name, "parseType")
            {
                continue;
            }
            if is_lang(&attribute.name) {
                compound.add_qualifier(lang_qualifier(&attribute.value))?;
            } else {
                return Err("invalid attribute for parseType Resource property element");
            }
        }
        self.property_element_list(element, &mut compound, false)?;
        if compound.has_value_child {
            fixup_qualified(&mut compound)?;
        }
        Self::add_child(parent, compound, top)
    }

    fn empty_property_element(
        &mut self,
        element: &Element,
        parent: &mut Build,
        top: bool,
    ) -> Result<()> {
        if !element.children.is_empty() {
            return Err("nested content not allowed with rdf:resource or property attributes");
        }
        let (mut has_property_attributes, mut has_resource, mut has_node_id, mut has_value) =
            (false, false, false, false);
        let mut value_attribute = None;
        for (index, attribute) in element.attributes.iter().enumerate() {
            if attribute.name.is_namespace_declaration() {
                continue;
            }
            match term(&attribute.name, Some(&element.name)) {
                Term::Id => {}
                Term::Resource => {
                    if has_node_id {
                        return Err("empty property element with rdf:resource and rdf:nodeID");
                    }
                    if has_value {
                        return Err("empty property element with rdf:value and rdf:resource");
                    }
                    has_resource = true;
                    value_attribute = Some(index);
                }
                Term::NodeId => {
                    if has_resource {
                        return Err("empty property element with rdf:resource and rdf:nodeID");
                    }
                    has_node_id = true;
                }
                Term::Other => {
                    if is_rdf(&attribute.name, "value") {
                        if has_resource {
                            return Err("empty property element with rdf:value and rdf:resource");
                        }
                        has_value = true;
                        value_attribute = Some(index);
                    } else if !is_lang(&attribute.name) {
                        has_property_attributes = true;
                    }
                }
                _ => return Err("unrecognized attribute of empty property element"),
            }
        }
        let mut child = named(&element.name)?;
        let mut is_struct = false;
        if has_value || has_resource {
            child.text = value_attribute
                .and_then(|i| element.attributes.get(i))
                .map(|a| a.value.clone())
                .unwrap_or_default();
            child.uri = !has_value;
        } else if has_property_attributes {
            child.kind = Kind::Struct;
            is_struct = true;
        }
        for (index, attribute) in element.attributes.iter().enumerate() {
            if Some(index) == value_attribute || attribute.name.is_namespace_declaration() {
                continue;
            }
            match term(&attribute.name, Some(&element.name)) {
                Term::Id | Term::NodeId => {}
                Term::Resource => {
                    child.add_qualifier(qualifier(RDF_NS, "resource", "rdf", &attribute.value))?;
                }
                Term::Other if !is_struct || is_lang(&attribute.name) => {
                    let mut q = named(&attribute.name)?;
                    q.text = attribute.value.clone();
                    child.add_qualifier(q)?;
                }
                Term::Other => {
                    let mut field = named(&attribute.name)?;
                    field.text = attribute.value.clone();
                    Self::add_child(&mut child, field, false)?;
                }
                _ => return Err("unrecognized attribute of empty property element"),
            }
        }
        Self::add_child(parent, child, top)
    }
}

/// Folds a struct with an `rdf:value` field into a qualified value.
fn fixup_qualified(parent: &mut Build) -> Result<()> {
    let mut children = std::mem::take(&mut parent.children);
    let index = children
        .iter()
        .position(|c| c.is(RDF_NS, "value"))
        .unwrap_or_default();
    let mut value = children.remove(index);
    if let Some(lang) = value.qualifiers.iter().position(|q| q.is(XML_NS, "lang")) {
        if parent.has_language() {
            return Err("redundant xml:lang for rdf:value element");
        }
        let lang = value.qualifiers.remove(lang);
        parent.add_qualifier(lang)?;
    }
    for q in std::mem::take(&mut value.qualifiers) {
        parent.add_qualifier(q)?;
    }
    for field in children {
        parent.add_qualifier(field)?;
    }
    parent.has_value_child = false;
    parent.kind = value.kind;
    parent.text = value.text;
    parent.uri = value.uri;
    parent.children = value.children;
    Ok(())
}
