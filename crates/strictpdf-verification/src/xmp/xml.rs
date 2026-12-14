//! A minimal, namespace-aware XML 1.0 reader for XMP packets.
//!
//! It reads a decoded document into a tree and reports the first
//! well-formedness or namespace problem. It is deliberately small: no DTDs
//! (a `DOCTYPE` is a problem, as in a secure XML parser), no entities other
//! than the five predefined ones and character references, and no
//! validation. Text that the XMP parser needs to tell apart (comments, CDATA
//! sections, processing instructions) stays as separate nodes.

/// The XML namespace, bound to the `xml` prefix.
pub(crate) const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS_NS: &str = "http://www.w3.org/2000/xmlns/";

/// Nesting deeper than this is reported as a limit, not a problem.
const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    pub prefix: Option<String>,
    pub local: String,
    /// The namespace URI the prefix (or the default namespace) is bound to.
    pub namespace: Option<String>,
}

impl Name {
    pub fn is(&self, namespace: &str, local: &str) -> bool {
        self.namespace.as_deref() == Some(namespace) && self.local == local
    }

    /// The name as written, `prefix:local`.
    pub fn qualified(&self) -> String {
        match &self.prefix {
            Some(prefix) => format!("{prefix}:{}", self.local),
            None => self.local.clone(),
        }
    }

    /// True for `xmlns` and `xmlns:*` attributes.
    pub fn is_namespace_declaration(&self) -> bool {
        self.namespace.as_deref() == Some(XMLNS_NS)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attribute {
    pub name: Name,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: Name,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    Element(Element),
    Text(String),
    CData(String),
    Comment,
    Pi { target: String, data: String },
}

impl Node {
    pub fn element(&self) -> Option<&Element> {
        match self {
            Node::Element(element) => Some(element),
            _ => None,
        }
    }
}

/// A well-formed document: the nodes at document level (one element,
/// processing instructions and comments).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct XmlDocument {
    pub declared_encoding: Option<String>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum XmlError {
    /// Not well-formed, or a namespace error; `at` is a byte offset into
    /// the decoded text.
    Malformed { detail: &'static str, at: usize },
    /// Nested deeper than the reader follows.
    TooDeep,
}

type Result<T> = std::result::Result<T, XmlError>;

/// Reads only the XML declaration's `encoding` pseudo-attribute, if the
/// text starts with a declaration. Used to choose a decoder.
pub(crate) fn declared_encoding(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !starts_declaration(text) {
        return None;
    }
    let end = text.find("?>")?;
    let mut reader = Reader::new(&text[..end + 2]);
    reader.pos = 5;
    reader.declaration().ok().flatten()
}

fn starts_declaration(text: &str) -> bool {
    text.starts_with("<?xml") && text[5..].starts_with(|c: char| is_space(c))
}

/// Parses `text`, a whole decoded document.
pub(crate) fn parse(text: &str) -> Result<XmlDocument> {
    let mut reader = Reader::new(text);
    if reader.rest().starts_with('\u{feff}') {
        reader.pos += '\u{feff}'.len_utf8();
    }
    let mut declared_encoding = None;
    if starts_declaration(reader.rest()) {
        reader.pos += 5;
        declared_encoding = reader.declaration()?;
    }
    let mut children = Vec::new();
    let mut root = false;
    let mut scopes = vec![Scope::root()];
    loop {
        let start = reader.pos;
        let Some(c) = reader.peek() else { break };
        if is_space(c) {
            reader.pos += c.len_utf8();
            continue;
        }
        if c != '<' {
            return reader.error("text outside the root element", start);
        }
        let rest = reader.rest();
        if rest.starts_with("<?") {
            children.push(reader.pi()?);
        } else if rest.starts_with("<!--") {
            reader.comment()?;
            children.push(Node::Comment);
        } else if rest.starts_with("<!DOCTYPE") {
            return reader.error("a DOCTYPE is not allowed", start);
        } else if rest.starts_with("<!") {
            return reader.error("markup outside the root element", start);
        } else if root {
            return reader.error("more than one root element", start);
        } else {
            root = true;
            children.push(Node::Element(reader.element(&mut scopes, 0)?));
        }
    }
    if !root {
        return reader.error("no root element", reader.pos);
    }
    Ok(XmlDocument {
        declared_encoding,
        children,
    })
}

/// Namespace bindings introduced by one element.
struct Scope {
    bindings: Vec<(Option<String>, String)>,
}

impl Scope {
    fn root() -> Self {
        Scope {
            bindings: vec![(Some("xml".to_owned()), XML_NS.to_owned())],
        }
    }
}

fn lookup(scopes: &[Scope], prefix: Option<&str>) -> Option<String> {
    for scope in scopes.iter().rev() {
        for (bound, uri) in scope.bindings.iter().rev() {
            if bound.as_deref() == prefix {
                return Some(uri.clone());
            }
        }
    }
    None
}

struct Reader<'t> {
    text: &'t str,
    pos: usize,
}

/// A name as written, before namespace resolution.
struct RawName {
    prefix: Option<String>,
    local: String,
}

impl<'t> Reader<'t> {
    fn new(text: &'t str) -> Self {
        Reader { text, pos: 0 }
    }

    fn rest(&self) -> &'t str {
        &self.text[self.pos..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn error<T>(&self, detail: &'static str, at: usize) -> Result<T> {
        Err(XmlError::Malformed { detail, at })
    }

    fn expect(&mut self, literal: &str, detail: &'static str) -> Result<()> {
        if self.rest().starts_with(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            self.error(detail, self.pos)
        }
    }

    fn skip_space(&mut self) -> bool {
        let before = self.pos;
        while let Some(c) = self.peek().filter(|c| is_space(*c)) {
            self.pos += c.len_utf8();
        }
        self.pos > before
    }

    /// The rest of an XML declaration after `<?xml`; returns its encoding.
    fn declaration(&mut self) -> Result<Option<String>> {
        let mut encoding = None;
        let mut seen = Vec::new();
        loop {
            let spaced = self.skip_space();
            if self.rest().starts_with("?>") {
                self.pos += 2;
                break;
            }
            if !spaced {
                return self.error("malformed XML declaration", self.pos);
            }
            let start = self.pos;
            let name = self.plain_name()?;
            self.skip_space();
            self.expect("=", "malformed XML declaration")?;
            self.skip_space();
            let value = self.quoted_raw()?;
            let expected: &[&str] = match seen.len() {
                0 => &["version"],
                _ => &["encoding", "standalone"],
            };
            if !expected.contains(&name.as_str()) || seen.contains(&name) {
                return self.error("malformed XML declaration", start);
            }
            if name == "encoding" {
                if seen.iter().any(|s| s == "standalone") {
                    return self.error("malformed XML declaration", start);
                }
                encoding = Some(value);
            }
            seen.push(name);
        }
        if seen.first().map(String::as_str) != Some("version") {
            return self.error("XML declaration without version", self.pos);
        }
        Ok(encoding)
    }

    /// A quoted value with no references, as in the XML declaration.
    fn quoted_raw(&mut self) -> Result<String> {
        let Some(quote) = self.peek().filter(|c| *c == '"' || *c == '\'') else {
            return self.error("expected a quoted value", self.pos);
        };
        self.pos += 1;
        let Some(end) = self.rest().find(quote) else {
            return self.error("unterminated quoted value", self.pos);
        };
        let value = self.rest()[..end].to_owned();
        self.pos += end + 1;
        Ok(value)
    }

    fn pi(&mut self) -> Result<Node> {
        let start = self.pos;
        self.pos += 2;
        let target = self.plain_name()?;
        if target.eq_ignore_ascii_case("xml") {
            return self.error("misplaced XML declaration", start);
        }
        let Some(end) = self.rest().find("?>") else {
            return self.error("unterminated processing instruction", start);
        };
        let body = &self.rest()[..end];
        let data = if body.is_empty() {
            ""
        } else if body.starts_with(is_space) {
            body.trim_start_matches(is_space)
        } else {
            return self.error("malformed processing instruction", self.pos);
        };
        self.check_chars(data, self.pos)?;
        let data = data.to_owned();
        self.pos += end + 2;
        Ok(Node::Pi { target, data })
    }

    fn comment(&mut self) -> Result<()> {
        let start = self.pos;
        self.pos += 4;
        let Some(end) = self.rest().find("--") else {
            return self.error("unterminated comment", start);
        };
        self.check_chars(&self.rest()[..end], self.pos)?;
        self.pos += end;
        if !self.rest().starts_with("-->") {
            return self.error("'--' inside a comment", self.pos);
        }
        self.pos += 3;
        Ok(())
    }

    fn cdata(&mut self) -> Result<String> {
        let start = self.pos;
        self.pos += "<![CDATA[".len();
        let Some(end) = self.rest().find("]]>") else {
            return self.error("unterminated CDATA section", start);
        };
        let text = &self.rest()[..end];
        self.check_chars(text, self.pos)?;
        let text = normalize_newlines(text);
        self.pos += end + 3;
        Ok(text)
    }

    fn check_chars(&self, text: &str, at: usize) -> Result<()> {
        match text.char_indices().find(|(_, c)| !is_char(*c)) {
            Some((offset, _)) => self.error("a character XML does not allow", at + offset),
            None => Ok(()),
        }
    }

    /// An XML name without namespace structure.
    fn plain_name(&mut self) -> Result<String> {
        let start = self.pos;
        let mut chars = self.rest().char_indices();
        match chars.next() {
            Some((_, c)) if is_name_start(c) => {}
            _ => return self.error("expected a name", start),
        }
        let len = chars
            .find(|(_, c)| !is_name_char(*c))
            .map_or(self.rest().len(), |(i, _)| i);
        self.pos += len;
        Ok(self.text[start..self.pos].to_owned())
    }

    /// A qualified name: at most one colon, not first or last.
    fn qname(&mut self) -> Result<RawName> {
        let start = self.pos;
        let name = self.plain_name()?;
        let mut parts = name.split(':');
        let (Some(first), second, None) = (parts.next(), parts.next(), parts.next()) else {
            return self.error("a name with more than one colon", start);
        };
        match second {
            None => Ok(RawName {
                prefix: None,
                local: first.to_owned(),
            }),
            Some(local) if !first.is_empty() && !local.is_empty() && is_ncname(local) => {
                Ok(RawName {
                    prefix: Some(first.to_owned()),
                    local: local.to_owned(),
                })
            }
            Some(_) => self.error("malformed qualified name", start),
        }
    }

    fn element(&mut self, scopes: &mut Vec<Scope>, depth: usize) -> Result<Element> {
        if depth >= MAX_DEPTH {
            return Err(XmlError::TooDeep);
        }
        let start = self.pos;
        self.pos += 1;
        let raw = self.qname()?;
        let mut raw_attributes: Vec<(RawName, String, usize)> = Vec::new();
        let empty = loop {
            let spaced = self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.pos += 2;
                break true;
            }
            if rest.starts_with('>') {
                self.pos += 1;
                break false;
            }
            if !spaced {
                return self.error("malformed start tag", self.pos);
            }
            let at = self.pos;
            let name = self.qname()?;
            self.skip_space();
            self.expect("=", "attribute without a value")?;
            self.skip_space();
            let value = self.attribute_value()?;
            if raw_attributes
                .iter()
                .any(|(n, _, _)| n.prefix == name.prefix && n.local == name.local)
            {
                return self.error("duplicate attribute", at);
            }
            raw_attributes.push((name, value, at));
        };
        // Namespace declarations first, then resolve names.
        let mut scope = Scope {
            bindings: Vec::new(),
        };
        for (name, value, at) in &raw_attributes {
            let prefix = match (&name.prefix, name.local.as_str()) {
                (None, "xmlns") => None,
                (Some(p), local) if p == "xmlns" => Some(local.to_owned()),
                _ => continue,
            };
            match prefix.as_deref() {
                Some("xmlns") => return self.error("the xmlns prefix cannot be declared", *at),
                Some("xml") if value != XML_NS => {
                    return self.error("the xml prefix is bound to another namespace", *at);
                }
                Some(_) if value.is_empty() => {
                    return self.error("a prefix bound to the empty namespace", *at);
                }
                _ => {}
            }
            if prefix.as_deref() != Some("xml") && (value == XML_NS || value == XMLNS_NS) {
                return self.error("a reserved namespace bound to another prefix", *at);
            }
            scope.bindings.push((prefix, value.clone()));
        }
        scopes.push(scope);
        let name = self.resolve(scopes, raw, true, start)?;
        let mut attributes: Vec<Attribute> = Vec::with_capacity(raw_attributes.len());
        for (raw, value, at) in raw_attributes {
            let name = self.resolve(scopes, raw, false, at)?;
            if attributes.iter().any(|a| {
                a.name.namespace.is_some()
                    && a.name.namespace == name.namespace
                    && a.name.local == name.local
            }) {
                return self.error("duplicate attribute", at);
            }
            attributes.push(Attribute { name, value });
        }
        let children = if empty {
            Vec::new()
        } else {
            self.content(scopes, depth, &name)?
        };
        scopes.pop();
        Ok(Element {
            name,
            attributes,
            children,
        })
    }

    fn resolve(&self, scopes: &[Scope], raw: RawName, element: bool, at: usize) -> Result<Name> {
        let namespace = match raw.prefix.as_deref() {
            Some("xmlns") => Some(XMLNS_NS.to_owned()),
            None if !element && raw.local == "xmlns" => Some(XMLNS_NS.to_owned()),
            None if !element => None,
            None => lookup(scopes, None).filter(|uri| !uri.is_empty()),
            Some(prefix) => match lookup(scopes, Some(prefix)) {
                Some(uri) => Some(uri),
                None => return self.error("an undeclared namespace prefix", at),
            },
        };
        if element && raw.prefix.as_deref() == Some("xmlns") {
            return self.error("an element in the xmlns namespace", at);
        }
        Ok(Name {
            prefix: raw.prefix,
            local: raw.local,
            namespace,
        })
    }

    fn content(&mut self, scopes: &mut Vec<Scope>, depth: usize, name: &Name) -> Result<Vec<Node>> {
        let mut children: Vec<Node> = Vec::new();
        let mut text = String::new();
        loop {
            let start = self.pos;
            let rest = self.rest();
            if rest.is_empty() {
                return self.error("unclosed element", start);
            }
            if !rest.starts_with('<') && !rest.starts_with('&') {
                let end = rest.find(['<', '&']).unwrap_or(rest.len());
                let chunk = &rest[..end];
                if let Some(offset) = chunk.find("]]>") {
                    return self.error("']]>' in text", start + offset);
                }
                self.check_chars(chunk, start)?;
                text.push_str(&normalize_newlines(chunk));
                self.pos += end;
                continue;
            }
            if rest.starts_with('&') {
                text.push(self.reference()?);
                continue;
            }
            if !text.is_empty() {
                children.push(Node::Text(std::mem::take(&mut text)));
            }
            if rest.starts_with("</") {
                self.pos += 2;
                let raw = self.qname()?;
                if raw.prefix != name.prefix || raw.local != name.local {
                    return self.error("mismatched end tag", start);
                }
                self.skip_space();
                self.expect(">", "malformed end tag")?;
                return Ok(children);
            } else if rest.starts_with("<!--") {
                self.comment()?;
                children.push(Node::Comment);
            } else if rest.starts_with("<![CDATA[") {
                let data = self.cdata()?;
                children.push(Node::CData(data));
            } else if rest.starts_with("<?") {
                children.push(self.pi()?);
            } else if rest.starts_with("<!") {
                return self.error("markup not allowed in content", start);
            } else {
                children.push(Node::Element(self.element(scopes, depth + 1)?));
            }
        }
    }

    fn attribute_value(&mut self) -> Result<String> {
        let Some(quote) = self.peek().filter(|c| *c == '"' || *c == '\'') else {
            return self.error("attribute value not quoted", self.pos);
        };
        self.pos += 1;
        let mut value = String::new();
        loop {
            let Some(c) = self.peek() else {
                return self.error("unterminated attribute value", self.pos);
            };
            match c {
                c if c == quote => {
                    self.pos += 1;
                    return Ok(value);
                }
                '<' => return self.error("'<' in an attribute value", self.pos),
                '&' => {
                    let r = self.reference()?;
                    value.push(r);
                }
                '\r' => {
                    self.pos += 1;
                    if self.peek() == Some('\n') {
                        self.pos += 1;
                    }
                    value.push(' ');
                }
                '\t' | '\n' => {
                    self.pos += 1;
                    value.push(' ');
                }
                c if !is_char(c) => {
                    return self.error("a character XML does not allow", self.pos);
                }
                c => {
                    self.pos += c.len_utf8();
                    value.push(c);
                }
            }
        }
    }

    /// An entity or character reference starting at `&`.
    fn reference(&mut self) -> Result<char> {
        let start = self.pos;
        let Some(end) = self.rest().find(';') else {
            return self.error("unterminated reference", start);
        };
        let body = &self.rest()[1..end];
        let c = match body {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "apos" => Some('\''),
            "quot" => Some('"'),
            _ => {
                if let Some(hex) = body.strip_prefix("#x") {
                    char_ref(hex, 16)
                } else if let Some(dec) = body.strip_prefix('#') {
                    char_ref(dec, 10)
                } else {
                    return self.error("an undeclared entity", start);
                }
            }
        };
        match c.filter(|c| is_char(*c)) {
            Some(c) => {
                self.pos += end + 1;
                Ok(c)
            }
            None => self.error("an invalid character reference", start),
        }
    }
}

fn char_ref(digits: &str, radix: u32) -> Option<char> {
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(digits, radix)
        .ok()
        .and_then(char::from_u32)
}

fn normalize_newlines(text: &str) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text.to_owned()
    }
}

pub(crate) fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// XML 1.0 `Char`.
fn is_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// XML 1.0 (fifth edition) `NameStartChar`.
fn is_name_start(c: char) -> bool {
    matches!(c,
        ':' | 'A'..='Z' | '_' | 'a'..='z'
        | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}'
        | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

/// XML 1.0 (fifth edition) `NameChar`.
fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

fn is_ncname(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c != ':' && is_name_start(c))
        && chars.all(|c| c != ':' && is_name_char(c))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]

    use super::*;

    fn root(document: &XmlDocument) -> &Element {
        document.children.iter().find_map(Node::element).unwrap()
    }

    fn problem(text: &str) -> &'static str {
        match parse(text) {
            Err(XmlError::Malformed { detail, .. }) => detail,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn reads_elements_attributes_and_namespaces() {
        let document = parse(
            "<?xml version='1.0' encoding=\"UTF-8\"?>\n<?xpacket begin='' id='W'?>\
             <x:a xmlns:x='urn:x' xmlns='urn:d' x:k='1 &amp; 2'><b>t&#x41;&lt;<![CDATA[c]]></b><!-- c --></x:a>",
        )
        .unwrap();
        assert_eq!(document.declared_encoding.as_deref(), Some("UTF-8"));
        assert!(
            matches!(&document.children[0], Node::Pi { target, data } if target == "xpacket" && data == "begin='' id='W'")
        );
        let a = root(&document);
        assert!(a.name.is("urn:x", "a"));
        assert_eq!(a.attributes.len(), 3);
        let k = a.attributes.iter().find(|at| at.name.local == "k").unwrap();
        assert_eq!(k.name.namespace.as_deref(), Some("urn:x"));
        assert_eq!(k.value, "1 & 2");
        let b = a.children[0].element().unwrap();
        assert!(b.name.is("urn:d", "b"));
        assert_eq!(
            b.children,
            vec![Node::Text("tA<".into()), Node::CData("c".into())]
        );
        assert_eq!(a.children[1], Node::Comment);
    }

    #[test]
    fn reports_well_formedness_problems() {
        assert_eq!(problem("<a><b></a>"), "mismatched end tag");
        assert_eq!(problem("<a>"), "unclosed element");
        assert_eq!(problem("<a/><b/>"), "more than one root element");
        assert_eq!(problem("<p:a/>"), "an undeclared namespace prefix");
        assert_eq!(problem("<a x='1' x='2'/>"), "duplicate attribute");
        assert_eq!(
            problem("<a xmlns:p='u' xmlns:q='u' p:x='1' q:x='2'/>"),
            "duplicate attribute"
        );
        assert_eq!(problem("<a>&nbsp;</a>"), "an undeclared entity");
        assert_eq!(problem("<!DOCTYPE a><a/>"), "a DOCTYPE is not allowed");
        assert_eq!(problem("<a>\u{1}</a>"), "a character XML does not allow");
        assert_eq!(problem("<a><!-- a -- b --></a>"), "'--' inside a comment");
        assert_eq!(
            problem(" <?xml version='1.0'?><a/>"),
            "misplaced XML declaration"
        );
        assert_eq!(problem("<a b=c/>"), "attribute value not quoted");
        assert!(matches!(parse(&"<a>".repeat(300)), Err(XmlError::TooDeep)));
    }

    #[test]
    fn finds_the_declared_encoding() {
        assert_eq!(
            declared_encoding("<?xml version=\"1.0\" encoding='ISO-8859-1'?><a/>").as_deref(),
            Some("ISO-8859-1")
        );
        assert_eq!(declared_encoding("<a/>"), None);
    }
}
