//! XMP value types and property definitions for PDF/A-3 (ISO 19005-3
//! §6.6.2.3): the XMP 2005 value types and the extension-schema model,
//! checked so that results line up with veraPDF's (choice lists are not
//! checked).
//!
//! A [`Types`] set maps simplified type names to the check of a value of
//! that type. A [`Schema`] is the definition of one extension schema
//! namespace: the types its properties may use and the properties it
//! defines. [`predefined`] is the XMP 2005 set every packet may use.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use strictpdf_verification::{XmpArrayKind, XmpNode, XmpValue};

use super::xmp_predefined::{PROPERTIES, STRUCTURES};

pub(super) const EXTENSION: &str = "http://www.aiim.org/pdfa/ns/extension/";
pub(super) const SCHEMA: &str = "http://www.aiim.org/pdfa/ns/schema#";
pub(super) const PROPERTY: &str = "http://www.aiim.org/pdfa/ns/property#";
pub(super) const TYPE: &str = "http://www.aiim.org/pdfa/ns/type#";
pub(super) const FIELD: &str = "http://www.aiim.org/pdfa/ns/field#";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// How a value of one type is checked.
#[derive(Debug, Clone)]
enum Check {
    /// Any simple value (Text, ProperName, URI, URL, Locale, ...).
    Simple,
    Date,
    LangAlt,
    Boolean,
    Integer,
    Real,
    MimeType,
    GpsCoordinate,
    /// A struct whose fields are all in `namespace` and of these types.
    Struct {
        namespace: String,
        fields: HashMap<String, String>,
    },
}

/// The value types one schema may use, by simplified name.
#[derive(Debug, Clone)]
pub(super) struct Types(HashMap<String, Check>);

/// veraPDF's basic simple types (`new ValidatorsContainer()`).
const SIMPLE: &[(&str, Check)] = &[
    ("date", Check::Date),
    ("lang alt", Check::LangAlt),
    ("uri", Check::Simple),
    ("url", Check::Simple),
    // veraPDF compiles the value as a Java XPath expression; StrictPDF
    // reads XPath values as simple text (no XPath grammar yet).
    ("xpath", Check::Simple),
    ("boolean", Check::Boolean),
    ("integer", Check::Integer),
    ("real", Check::Real),
    ("mimetype", Check::MimeType),
    ("propername", Check::Simple),
    ("text", Check::Simple),
    ("agentname", Check::Simple),
    ("rational", Check::Simple),
    ("renditionclass", Check::Simple),
];

impl Types {
    /// Only the basic simple types: what objects of an unregistered
    /// extension schema may use.
    pub(super) fn simple() -> Self {
        Self(
            SIMPLE
                .iter()
                .map(|(name, check)| ((*name).to_owned(), check.clone()))
                .collect(),
        )
    }

    /// The XMP 2005 types predefined for PDF/A-2 and -3.
    pub(super) fn predefined() -> Self {
        let mut types = Self::simple();
        for (name, namespace, fields) in STRUCTURES {
            types.0.insert(
                (*name).to_owned(),
                Check::Struct {
                    namespace: (*namespace).to_owned(),
                    fields: fields
                        .iter()
                        .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
                        .collect(),
                },
            );
        }
        types
            .0
            .insert("gpscoordinate".to_owned(), Check::GpsCoordinate);
        types.0.insert("locale".to_owned(), Check::Simple);
        types
    }

    /// Adds the value types of a `pdfaSchema:valueType` array.
    fn extend(&mut self, value_types: &XmpNode) {
        for value_type in children(value_types) {
            let mut name = None;
            let mut namespace = None;
            let mut fields: Option<HashMap<String, String>> = None;
            for c in children(value_type).iter().filter(|c| c.namespace == TYPE) {
                match c.name.as_str() {
                    "type" => name = c.text(),
                    "namespaceURI" => namespace = c.text(),
                    "field" if is_array(c) => fields = Some(field_types(c)),
                    _ => {}
                }
            }
            let Some(name) = name else { continue };
            match (fields, namespace) {
                (Some(fields), Some(namespace)) if !fields.is_empty() => {
                    self.0.insert(
                        simplified(name),
                        Check::Struct {
                            namespace: namespace.to_owned(),
                            fields,
                        },
                    );
                }
                (Some(fields), _) if !fields.is_empty() => {}
                _ => {
                    self.0.insert(simplified(name), Check::Simple);
                }
            }
        }
    }

    /// Whether `name`, without its array kinds, is a type of this set.
    pub(super) fn is_known(&self, name: &str) -> bool {
        let mut name = simplified(name);
        while let Some(rest) = ["bag ", "seq ", "alt "]
            .iter()
            .find_map(|p| name.strip_prefix(p))
        {
            name = rest.to_owned();
        }
        self.0.contains_key(&name)
    }

    /// Whether `node` is a value of type `name`.
    pub(super) fn validate(&self, node: &XmpNode, name: &str) -> bool {
        let name = simplified(name);
        if name == "any" {
            return true;
        }
        for (prefix, kind) in [
            ("bag ", XmpArrayKind::Bag),
            ("alt ", XmpArrayKind::Alt),
            ("seq ", XmpArrayKind::Seq),
        ] {
            if let Some(item_type) = name.strip_prefix(prefix) {
                return match &node.value {
                    XmpValue::Array { kind: k, items } if *k == kind => {
                        items.iter().all(|item| self.validate(item, item_type))
                    }
                    _ => false,
                };
            }
        }
        let Some(check) = self.0.get(&name) else {
            return false;
        };
        let text = node.text();
        match check {
            Check::Simple => text.is_some(),
            Check::Date => text.is_some_and(is_date),
            Check::LangAlt => match &node.value {
                XmpValue::Array {
                    kind: XmpArrayKind::Alt,
                    items,
                } => items.is_empty() || items.iter().any(has_language),
                _ => false,
            },
            Check::Boolean => matches!(text, Some("True" | "False")),
            Check::Integer => text.is_some_and(is_integer),
            Check::Real => text.is_some_and(is_real),
            Check::MimeType => text.is_some_and(is_mime_type),
            Check::GpsCoordinate => text.is_some_and(is_gps_coordinate),
            Check::Struct { namespace, fields } => match &node.value {
                XmpValue::Struct(children) => children.iter().all(|c| {
                    c.namespace == *namespace
                        && fields
                            .get(&c.name)
                            .is_some_and(|field_type| self.validate(c, field_type))
                }),
                _ => false,
            },
        }
    }
}

/// The definition of one extension schema namespace.
#[derive(Debug, Clone)]
pub(super) struct Schema {
    pub(super) types: Rc<Types>,
    properties: HashMap<String, String>,
}

impl Schema {
    /// The value type of property `name`, if the schema defines it.
    pub(super) fn property(&self, name: &str) -> Option<&str> {
        self.properties.get(name).map(String::as_str)
    }
}

/// Extension schema definitions by namespace URI.
pub(super) type Schemas = HashMap<String, Schema>;

/// The definitions of a `pdfaExtension:schemas` container, each schema's
/// types extending those of `base` for the same namespace (veraPDF's
/// `createExtendedSchemasDefinition`). A schema without a namespace URI
/// or without a property array is not registered; a later schema with
/// the same namespace replaces an earlier one.
pub(super) fn schemas(container: Option<&XmpNode>, base: &Schemas) -> Schemas {
    let mut found = Schemas::new();
    let Some(container) = container.filter(|c| is_array(c)) else {
        return found;
    };
    for schema in children(container) {
        let mut properties = None;
        let mut value_types = None;
        let mut namespace = None;
        for c in children(schema).iter().filter(|c| c.namespace == SCHEMA) {
            match c.name.as_str() {
                "property" if is_array(c) => properties = Some(c),
                "valueType" if is_array(c) => value_types = Some(c),
                "namespaceURI" => namespace = c.text(),
                _ => {}
            }
        }
        let (Some(namespace), Some(properties)) = (namespace, properties) else {
            continue;
        };
        let mut types = match base.get(namespace) {
            Some(inherited) => (*inherited.types).clone(),
            None => Types::predefined(),
        };
        if let Some(value_types) = value_types {
            types.extend(value_types);
        }
        let mut defined = HashMap::new();
        for property in children(properties) {
            let mut name = None;
            let mut value_type = None;
            for c in children(property)
                .iter()
                .filter(|c| c.namespace == PROPERTY)
            {
                match c.name.as_str() {
                    "name" => name = c.text(),
                    "valueType" => value_type = c.text(),
                    _ => {}
                }
            }
            if let (Some(name), Some(value_type)) = (name, value_type)
                && types.is_known(value_type)
            {
                defined
                    .entry(name.to_owned())
                    .or_insert_with(|| value_type.to_owned());
            }
        }
        found.insert(
            namespace.to_owned(),
            Schema {
                types: Rc::new(types),
                properties: defined,
            },
        );
    }
    found
}

/// The XMP 2005 properties and types predefined for PDF/A-2 and -3.
pub(super) struct Predefined {
    pub(super) types: Types,
    properties: HashMap<(&'static str, &'static str), &'static str>,
}

static PREDEFINED: LazyLock<Predefined> = LazyLock::new(|| {
    let types = Types::predefined();
    let mut properties = HashMap::new();
    for (namespace, name, value_type) in PROPERTIES {
        if types.is_known(value_type) {
            properties.entry((*namespace, *name)).or_insert(*value_type);
        }
    }
    Predefined { types, properties }
});

/// The predefined XMP 2005 definitions.
pub(super) fn predefined() -> &'static Predefined {
    &PREDEFINED
}

impl Predefined {
    /// The value type of a predefined property, if any.
    pub(super) fn property(&self, namespace: &str, name: &str) -> Option<&'static str> {
        self.properties.get(&(namespace, name)).copied()
    }
}

/// veraPDF's type-name simplification: lower case, without choice
/// wording, a bare array kind meaning an array of Text.
pub(super) fn simplified(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut words: Vec<&str> = lower.split(' ').collect();
    // "(open |closed )?(choice |choice$)(of )?"
    let mut i = 0;
    while i < words.len() {
        let start = i;
        let mut j = i;
        if matches!(words[j], "open" | "closed") && words.get(j + 1) == Some(&"choice") {
            j += 1;
        }
        if words[j] == "choice" {
            j += 1;
            if words.get(j) == Some(&"of") {
                j += 1;
            }
            words.drain(start..j);
            continue;
        }
        i += 1;
    }
    let res = words.join(" ").trim().to_owned();
    if res.is_empty() {
        return "text".to_owned();
    }
    if res.ends_with("lang alt") {
        return res;
    }
    if ["bag", "alt", "seq"].iter().any(|kind| res.ends_with(kind)) {
        return format!("{res} text");
    }
    res
}

pub(super) fn children(node: &XmpNode) -> &[XmpNode] {
    match &node.value {
        XmpValue::Struct(fields) => fields,
        XmpValue::Array { items, .. } => items,
        _ => &[],
    }
}

pub(super) fn is_array(node: &XmpNode) -> bool {
    matches!(node.value, XmpValue::Array { .. })
}

/// `pdfaField:name` to `pdfaField:valueType` of a field array.
fn field_types(fields: &XmpNode) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for field in children(fields) {
        let mut name = None;
        let mut value_type = None;
        for c in children(field).iter().filter(|c| c.namespace == FIELD) {
            match c.name.as_str() {
                "name" => name = c.text(),
                "valueType" => value_type = c.text(),
                _ => {}
            }
        }
        if let (Some(name), Some(value_type)) = (name, value_type) {
            map.insert(name.to_owned(), value_type.to_owned());
        }
    }
    map
}

fn has_language(item: &XmpNode) -> bool {
    item.qualifiers
        .iter()
        .any(|q| q.namespace == XML && q.name == "lang")
}

fn strip_sign(text: &str) -> &str {
    text.strip_prefix(['+', '-']).unwrap_or(text)
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `^[+-]?\d+$`
fn is_integer(text: &str) -> bool {
    all_digits(strip_sign(text))
}

/// `^[+-]?\d+\.?\d*|[+-]?\d*\.?\d+$`: digits with at most one point.
fn is_real(text: &str) -> bool {
    let rest = strip_sign(text);
    let (whole, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    digits(whole) && digits(fraction) && whole.len() + fraction.len() > 0
}

/// `^[-\w+\.]+/[-\w+\.]+$` with ASCII word characters.
fn is_mime_type(text: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_+.".contains(&b))
    };
    text.split_once('/')
        .is_some_and(|(kind, subtype)| part(kind) && part(subtype))
}

/// `^\d{1,3},\d{1,2}(,\d{1,2}|\.\d+)[NSEW]$`
fn is_gps_coordinate(text: &str) -> bool {
    let Some(body) = text.strip_suffix(['N', 'S', 'E', 'W']) else {
        return false;
    };
    let Some((degrees, rest)) = body.split_once(',') else {
        return false;
    };
    if !all_digits(degrees) || degrees.len() > 3 {
        return false;
    }
    let short = |s: &str| all_digits(s) && s.len() <= 2;
    if let Some((minutes, seconds)) = rest.split_once(',') {
        short(minutes) && short(seconds)
    } else if let Some((minutes, fraction)) = rest.split_once('.') {
        short(minutes) && all_digits(fraction)
    } else {
        false
    }
}

/// Whether XMPCore's `ISO8601Converter.parse` accepts `text`. Out-of-range
/// numbers are clamped there, not rejected, so only the shape counts.
fn is_date(text: &str) -> bool {
    let s: Vec<char> = text.chars().collect();
    if s.is_empty() {
        return true;
    }
    let mut pos = 0;
    let ch = |pos: usize| s.get(pos).copied().unwrap_or('\0');
    let has_next = |pos: usize| pos < s.len();
    let gather = |pos: &mut usize| -> bool {
        let start = *pos;
        while ch(*pos).is_ascii_digit() {
            *pos += 1;
        }
        *pos > start
    };
    if ch(0) == '-' {
        pos += 1;
    }
    // Year, month, day.
    for (separator, last) in [('-', false), ('-', false), ('T', true)] {
        if !gather(&mut pos) {
            return false;
        }
        if has_next(pos) && ch(pos) != separator {
            return false;
        }
        if !has_next(pos) {
            return true;
        }
        pos += 1;
        if last {
            break;
        }
    }
    // Hour.
    if !gather(&mut pos) {
        return false;
    }
    if !has_next(pos) {
        return true;
    }
    if ch(pos) == ':' {
        pos += 1;
        if !gather(&mut pos) {
            return false;
        }
        if has_next(pos) && !matches!(ch(pos), ':' | 'Z' | '+' | '-') {
            return false;
        }
    }
    if !has_next(pos) {
        return true;
    }
    if ch(pos) == ':' {
        pos += 1;
        if !gather(&mut pos) {
            return false;
        }
        if has_next(pos) && !matches!(ch(pos), '.' | 'Z' | '+' | '-') {
            return false;
        }
        if ch(pos) == '.' {
            pos += 1;
            if !gather(&mut pos) {
                return false;
            }
            if has_next(pos) && !matches!(ch(pos), 'Z' | '+' | '-') {
                return false;
            }
        }
    } else if !matches!(ch(pos), 'Z' | '+' | '-') {
        return false;
    }
    if !has_next(pos) {
        return true;
    }
    if ch(pos) == 'Z' {
        pos += 1;
    } else {
        // '+' or '-', checked above.
        pos += 1;
        if !gather(&mut pos) {
            return false;
        }
        if has_next(pos) {
            if ch(pos) != ':' {
                return false;
            }
            pos += 1;
            if !gather(&mut pos) {
                return false;
            }
        }
    }
    !has_next(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> XmpNode {
        XmpNode {
            namespace: "urn:t".to_owned(),
            name: "p".to_owned(),
            prefix: Some("t".to_owned()),
            value: XmpValue::Text(value.to_owned()),
            qualifiers: Vec::new(),
        }
    }

    #[test]
    fn type_names_simplify_as_in_verapdf() {
        assert_eq!(simplified("Closed Choice of Text"), "text");
        assert_eq!(simplified("open choice"), "text");
        assert_eq!(simplified("bag ProperName"), "bag propername");
        assert_eq!(simplified("Seq"), "seq text");
        assert_eq!(simplified("Lang Alt"), "lang alt");
        let known = Types::predefined();
        assert!(known.is_known("seq ResourceEvent"));
        assert!(known.is_known("Bag Text"));
        assert!(known.is_known("Closed Choice of Integer"));
        assert!(!known.is_known("Unknown"));
        assert!(!Types::simple().is_known("Dimensions"));
    }

    #[test]
    fn dates_follow_xmpcore() {
        for ok in [
            "",
            "2024",
            "2024-01",
            "2024-01-02",
            "2024-01-02T10",
            "2024-01-02T10:20",
            "2024-01-02T10:20Z",
            "2024-01-02T10:20:30",
            "2024-01-02T10:20:30.123+01:00",
            "2024-01-02T10:20:30-05",
            "2024-13-40",
            "-0044",
            // The zone hour 0100 is clamped to 23, not rejected.
            "2024-01-02T10:20+0100",
        ] {
            assert!(is_date(ok), "{ok}");
        }
        for bad in [
            "x",
            "2024/01/02",
            "2024-01-02 10:20",
            "2024-01-02T",
            "2024-01-02T10:20:30.5x",
            "2024-01-02T10:20Z ",
            "D:20240102",
        ] {
            assert!(!is_date(bad), "{bad}");
        }
    }

    #[test]
    fn simple_patterns_match_the_verapdf_regexps() {
        assert!(is_integer("+12") && !is_integer("1.0") && !is_integer("-"));
        assert!(is_real("1.") && is_real(".5") && is_real("-3") && !is_real("."));
        assert!(!is_real("1.2.3") && !is_real("1e5"));
        assert!(is_mime_type("application/pdf") && !is_mime_type("pdf"));
        assert!(is_gps_coordinate("48,8.5N") && is_gps_coordinate("123,45,6W"));
        assert!(!is_gps_coordinate("48,8N") && !is_gps_coordinate("1234,1.0E"));
        let types = Types::predefined();
        assert!(types.validate(&text("True"), "Boolean"));
        assert!(!types.validate(&text("true"), "Boolean"));
        assert!(types.validate(&text("anything"), "Closed Choice of Text"));
        assert!(!types.validate(&text("x"), "seq Text"));
        assert!(types.validate(&text("x"), "any"));
    }
}
