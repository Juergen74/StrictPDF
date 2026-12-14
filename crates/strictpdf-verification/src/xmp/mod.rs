//! XMP metadata packets (ISO 32000-1 §14.3.2, XMP Specification Part 1).
//!
//! Every metadata stream (`/Type /Metadata`, `/Subtype /XML`) of the
//! selected revision is decoded, read as XML with our own minimal reader
//! ([`xml`]) and then as XMP's RDF serialization ([`rdf`]). The facts are
//! what was read: the packet header, the encoding, the top-level properties
//! as a tree, or the problem that stopped the reading.

mod encoding;
mod rdf;
mod xml;

use std::borrow::Cow;

use strictpdf_core::{BudgetKind, Completeness, IncompleteReason, ObjRef, WorkBudget};
use strictpdf_document::{Decoded, Deref, Document, Field, Resolution};

use crate::{CatalogMetadataFact, Facts, Observation};

/// The kind of an XMP array.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum XmpArrayKind {
    Bag,
    Seq,
    Alt,
}

/// The value of an XMP property, field, qualifier or array item.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum XmpValue {
    /// A simple value.
    Text(String),
    /// A simple value given as `rdf:resource`.
    Uri(String),
    Struct(Vec<XmpNode>),
    /// Items are nodes named `rdf:li`.
    Array {
        kind: XmpArrayKind,
        items: Vec<XmpNode>,
    },
}

/// An XMP node: a property, a struct field, a qualifier or an array item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmpNode {
    /// The namespace URI (the deprecated Dublin Core URI is replaced by
    /// the current one, as XMP processors do).
    pub namespace: String,
    pub name: String,
    /// The prefix as written; `None` for the default namespace.
    pub prefix: Option<String>,
    pub value: XmpValue,
    /// Qualifiers such as `xml:lang` and `rdf:type`, as nodes.
    pub qualifiers: Vec<XmpNode>,
}

impl XmpNode {
    /// The text of a simple value.
    pub fn text(&self) -> Option<&str> {
        match &self.value {
            XmpValue::Text(text) | XmpValue::Uri(text) => Some(text),
            _ => None,
        }
    }
}

/// A packet that could be read as XMP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmpPacket {
    /// The data of the last `<?xpacket ...?>` processing instruction met
    /// before the `rdf:RDF` element.
    pub header: Option<String>,
    /// The encoding the text was read in ("UTF-8", "UTF-16BE",
    /// "ISO-8859-1", ...).
    pub encoding: &'static str,
    /// True when the text was only well-formed after a lenient second
    /// reading: stray bytes taken as Windows-1252, control characters
    /// replaced, the declared encoding ignored.
    pub repaired: bool,
    /// False when the XML has no `rdf:RDF` element (then it has no
    /// properties).
    pub has_rdf: bool,
    /// The top-level properties, in document order.
    pub properties: Vec<XmpNode>,
}

impl XmpPacket {
    /// A pseudo-attribute of the packet header, such as `bytes` or
    /// `encoding`: the value of the first `name="..."` or `name='...'`.
    pub fn header_attribute(&self, name: &str) -> Option<&str> {
        let header = self.header.as_deref()?;
        let mut from = 0;
        while let Some(found) = header[from..].find(name) {
            let start = from + found;
            from = start + name.len();
            let rest = header[from..].trim_start_matches(char::is_whitespace);
            let Some(rest) = rest.strip_prefix('=') else {
                continue;
            };
            let rest = rest.trim_start_matches(char::is_whitespace);
            let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                continue;
            };
            if let Some(end) = rest[1..].find(quote) {
                return Some(&rest[1..=end]);
            }
        }
        None
    }

    /// The top-level property `name` in `namespace`.
    pub fn property(&self, namespace: &str, name: &str) -> Option<&XmpNode> {
        self.properties
            .iter()
            .find(|p| p.namespace == namespace && p.name == name)
    }
}

/// How a metadata stream read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum XmpReading {
    Packet(XmpPacket),
    /// The data is not well-formed XML, or not XMP's RDF serialization.
    Problem {
        detail: &'static str,
        /// Offset in the decoded text, for XML problems.
        offset: Option<usize>,
    },
}

/// A metadata stream and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XmpPacketFact {
    pub stream: ObjRef,
    /// True for the Catalog's `/Metadata` stream.
    pub catalog: bool,
    pub reading: XmpReading,
}

pub(crate) fn collect(document: &Document<'_>, budget: &mut WorkBudget) -> Facts<XmpPacketFact> {
    let catalog_metadata = crate::metadata::collect(document, budget);
    let main = catalog_metadata
        .observations
        .iter()
        .find_map(|o| match o.fact {
            CatalogMetadataFact::Stream { reference } => Some(reference),
            _ => None,
        });
    let mut gap = match &catalog_metadata.completeness {
        Completeness::Incomplete(reason) => Some(reason.clone()),
        _ => None,
    };
    let streams = match document.stream_objects(budget) {
        Ok(streams) => streams,
        Err(reason) => return Facts::unknown(reason),
    };
    let mut observations = Vec::new();
    for reference in streams {
        if let Err(e) = budget.charge(BudgetKind::Work, 1) {
            gap.get_or_insert(IncompleteReason::BudgetExhausted { resource: e.kind });
            break;
        }
        let object = match document.resolve(reference, budget) {
            Resolution::Object(object) => object,
            Resolution::Incomplete(reason) => {
                gap.get_or_insert(reason);
                continue;
            }
            _ => continue,
        };
        let Some(dictionary) = object.body.as_dictionary() else {
            continue;
        };
        let mut name_of = |key: &[u8]| match document.field(dictionary, key, budget) {
            Field::Present(_, Deref::Value(value)) => {
                Ok(value.value().as_name().map(<[u8]>::to_vec))
            }
            Field::Present(_, Deref::Incomplete(reason)) | Field::Incomplete(reason) => Err(reason),
            _ => Ok(None),
        };
        // The Catalog's /Metadata is veraPDF's main packet whatever its
        // Type and Subtype; any other stream counts when typed as XMP.
        if main != Some(reference) {
            let typed = name_of(b"Type").and_then(|t| Ok((t, name_of(b"Subtype")?)));
            match typed {
                Ok((Some(t), Some(s))) if t == b"Metadata" && s == b"XML" => {}
                Ok(_) => continue,
                Err(reason) => {
                    gap.get_or_insert(reason);
                    continue;
                }
            }
        }
        let Some(access) = document.stream(&object, budget) else {
            continue;
        };
        let reading = match document.decode(&access, budget) {
            Decoded::Data(data) => read(&data.bytes),
            Decoded::Invalid { .. } => Ok(XmpReading::Problem {
                detail: "the stream data could not be decoded",
                offset: None,
            }),
            Decoded::Unsupported { feature } => Err(IncompleteReason::Unsupported {
                feature: match feature {
                    Cow::Borrowed(feature) => feature,
                    Cow::Owned(_) => "a filter of a metadata stream",
                },
            }),
            Decoded::Incomplete(reason) => Err(reason),
            _ => Err(IncompleteReason::Unsupported {
                feature: "unknown decoding outcome",
            }),
        };
        match reading {
            Ok(reading) => observations.push(Observation {
                fact: XmpPacketFact {
                    stream: reference,
                    catalog: main == Some(reference),
                    reading,
                },
                provenance: object.origin.provenance(),
            }),
            Err(reason) => {
                gap.get_or_insert(reason);
            }
        }
    }
    Facts {
        observations,
        completeness: gap.map_or(Completeness::Complete, Completeness::Incomplete),
    }
}

/// Reads decoded packet bytes. `Err` when StrictPDF cannot tell.
pub(crate) fn read(bytes: &[u8]) -> Result<XmpReading, IncompleteReason> {
    let unsupported = |feature: &'static str| IncompleteReason::Unsupported { feature };
    let strict = match encoding::strict(bytes) {
        encoding::Strict::Text(text) => match xml::parse(&text.text) {
            Ok(document) => Some((document, text.encoding)),
            Err(xml::XmlError::TooDeep) => return Err(unsupported("XML nested too deeply")),
            Err(xml::XmlError::Malformed { .. }) => None,
        },
        encoding::Strict::Invalid => None,
        encoding::Strict::Unsupported(_) => {
            return Err(unsupported(
                "an XMP packet encoding StrictPDF does not decode",
            ));
        }
    };
    let (document, encoding, repaired) = match strict {
        Some((document, encoding)) => (document, encoding, false),
        None => {
            let Some(text) = encoding::lenient(bytes) else {
                return Err(unsupported(
                    "an XMP packet encoding StrictPDF does not decode",
                ));
            };
            match xml::parse(&text.text) {
                Ok(document) => (document, text.encoding, true),
                Err(xml::XmlError::TooDeep) => return Err(unsupported("XML nested too deeply")),
                Err(xml::XmlError::Malformed { detail, at }) => {
                    return Ok(XmpReading::Problem {
                        detail,
                        offset: Some(at),
                    });
                }
            }
        }
    };
    let mut header = None;
    let Some(rdf_element) = find_rdf(&document.children, &mut header) else {
        return Ok(XmpReading::Packet(XmpPacket {
            header: None,
            encoding,
            repaired,
            has_rdf: false,
            properties: Vec::new(),
        }));
    };
    Ok(match rdf::read(rdf_element) {
        Ok(properties) => XmpReading::Packet(XmpPacket {
            header,
            encoding,
            repaired,
            has_rdf: true,
            properties,
        }),
        Err(detail) => XmpReading::Problem {
            detail,
            offset: None,
        },
    })
}

const META_NS: &str = "adobe:ns:meta/";

/// Finds `rdf:RDF` as the XMP Toolkit does, recording `xpacket`
/// instructions met on the way.
fn find_rdf<'d>(nodes: &'d [xml::Node], header: &mut Option<String>) -> Option<&'d xml::Element> {
    for node in nodes {
        match node {
            xml::Node::Pi { target, data } if target == "xpacket" => {
                *header = Some(data.clone());
            }
            xml::Node::Element(element) => {
                let name = &element.name;
                if name.is(META_NS, "xmpmeta") || name.is(META_NS, "xapmeta") {
                    return find_rdf(&element.children, header);
                }
                if name.is(rdf::RDF_NS, "RDF") {
                    return Some(element);
                }
                if let Some(found) = find_rdf(&element.children, header) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    const PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";
    const DC: &str = "http://purl.org/dc/elements/1.1/";

    fn wrap(body: &str) -> String {
        format!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
             <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
             <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">{body}</rdf:RDF>\
             </x:xmpmeta>\n<?xpacket end=\"w\"?>"
        )
    }

    fn packet(text: &str) -> XmpPacket {
        match read(text.as_bytes()).unwrap() {
            XmpReading::Packet(packet) => packet,
            other => panic!("{other:?}"),
        }
    }

    fn problem(text: &str) -> &'static str {
        match read(text.as_bytes()).unwrap() {
            XmpReading::Problem { detail, .. } => detail,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_properties_in_both_forms() {
        let p = packet(&wrap(
            "<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" \
             pdfaid:part=\"3\"><pdfaid:conformance>B</pdfaid:conformance></rdf:Description>\
             <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
             <dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">T</rdf:li></rdf:Alt></dc:title>\
             <dc:creator><rdf:Seq><rdf:li>A</rdf:li><rdf:li>B</rdf:li></rdf:Seq></dc:creator>\
             </rdf:Description>",
        ));
        assert_eq!(p.header_attribute("id"), Some("W5M0MpCehiHzreSzNTczkc9d"));
        assert_eq!(p.header_attribute("bytes"), None);
        assert_eq!(p.encoding, "UTF-8");
        assert!(p.has_rdf && !p.repaired);
        let part = p.property(PDFAID, "part").unwrap();
        assert_eq!(part.text(), Some("3"));
        assert_eq!(part.prefix.as_deref(), Some("pdfaid"));
        assert_eq!(p.property(PDFAID, "conformance").unwrap().text(), Some("B"));
        let XmpValue::Array { kind, items } = &p.property(DC, "title").unwrap().value else {
            panic!()
        };
        assert_eq!(*kind, XmpArrayKind::Alt);
        assert_eq!(items[0].qualifiers[0].text(), Some("x-default"));
        let XmpValue::Array { items, .. } = &p.property(DC, "creator").unwrap().value else {
            panic!()
        };
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn reads_structs_and_qualified_values() {
        let p = packet(&wrap(
            "<rdf:Description rdf:about=\"\" xmlns:e=\"urn:e\">\
             <e:s rdf:parseType=\"Resource\"><e:f>1</e:f></e:s>\
             <e:d><rdf:Description e:g=\"2\"/></e:d>\
             <e:q><rdf:Description><rdf:value>v</rdf:value><e:k>w</e:k></rdf:Description></e:q>\
             <e:r rdf:resource=\"http://example.com/\"/>\
             </rdf:Description>",
        ));
        let XmpValue::Struct(fields) = &p.property("urn:e", "s").unwrap().value else {
            panic!()
        };
        assert_eq!(fields[0].text(), Some("1"));
        let XmpValue::Struct(fields) = &p.property("urn:e", "d").unwrap().value else {
            panic!()
        };
        assert_eq!(fields[0].name, "g");
        let q = p.property("urn:e", "q").unwrap();
        assert_eq!(q.text(), Some("v"));
        assert_eq!(q.qualifiers[0].name, "k");
        assert_eq!(
            p.property("urn:e", "r").unwrap().value,
            XmpValue::Uri("http://example.com/".into())
        );
    }

    #[test]
    fn reports_rdf_problems() {
        let d = |body: &str| problem(&wrap(body));
        assert_eq!(
            d("<rdf:Description xmlns:e=\"urn:e\" e:a=\"1\"><e:a>2</e:a></rdf:Description>"),
            "duplicate property or field"
        );
        assert_eq!(
            d(
                "<rdf:Description xmlns:e=\"urn:e\" e:a=\"1\"/><rdf:Description xmlns:e=\"urn:e\" e:a=\"2\"/>"
            ),
            "duplicate property or field"
        );
        assert_eq!(
            d("<!-- c --><rdf:Description/>"),
            "top level typed node not allowed"
        );
        assert_eq!(
            d(
                "<rdf:Description xmlns:e=\"urn:e\"><e:a rdf:parseType=\"Literal\">x</e:a></rdf:Description>"
            ),
            "parseType Literal property element not allowed"
        );
        assert_eq!(
            d("<rdf:Description rdf:about=\"a\"/><rdf:Description rdf:about=\"b\"/>"),
            "mismatched top level rdf:about values"
        );
        assert_eq!(
            d("<rdf:Description xmlns:e=\"urn:e\"><e:a><rdf:li>x</rdf:li></e:a></rdf:Description>"),
            "node element must be rdf:Description or typed node"
        );
        assert_eq!(
            d("<rdf:Description a=\"1\"/>"),
            "an XMP element or attribute outside any namespace"
        );
    }

    #[test]
    fn encodings_and_repairs() {
        let latin =
            wrap("<rdf:Description xmlns:e=\"urn:e\" e:a=\"\u{e9}\"/>").replace('\u{e9}', "\u{1}");
        let p = packet(&latin);
        assert!(p.repaired);
        assert_eq!(p.property("urn:e", "a").unwrap().text(), Some(" "));
        let declared = format!(
            "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>{}",
            wrap("<rdf:Description/>")
        );
        assert_eq!(packet(&declared).encoding, "ISO-8859-1");
        let none = packet("<a/>");
        assert!(!none.has_rdf);
        assert!(problem("<a><b></a>").starts_with("mismatched"));
    }
}
