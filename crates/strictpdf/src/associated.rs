//! Embedded and associated files, and Factur-X metadata, returned on
//! request with [`crate::Validator::with_associated_files`].
//!
//! Every type here belongs to this crate, like the rest of the report.

use std::fmt;

use strictpdf_core::{Completeness, WorkBudget};
use strictpdf_verification::{
    ContentData, EmbeddedFileContent, EvidenceRequest, FactKind, NameEntry, Verifier, XmpReading,
    text_string,
};

use crate::report::{ObjRef, Reason};
use crate::validator::{obj, reason};

/// The embedded files of the document, and its Factur-X metadata.
///
/// Reading them never changes the validation result: the report's status,
/// findings and rules are the same with and without this option.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct AssociatedFiles {
    /// Every embedded file of every reachable file specification, in the
    /// order they were found. A file specification with several embedded
    /// file streams (`/EF` with different `/F` and `/UF` streams) gives one
    /// entry per stream.
    pub files: Vec<AssociatedFile>,
    /// The Factur-X, ZUGFeRD or Order-X extension schema of the document's
    /// XMP metadata, when it has one.
    pub factur_x: Option<FacturX>,
    /// Why the list may be missing files, when it may: the file could not
    /// be read completely, or a limit was reached.
    pub incomplete: Option<Reason>,
}

impl AssociatedFiles {
    /// The structured invoice data of a Factur-X or ZUGFeRD hybrid file.
    ///
    /// The file named by the XMP `DocumentFileName`. When no file has that
    /// name, or the metadata declares none, the first of `factur-x.xml`,
    /// `xrechnung.xml`, `zugferd-invoice.xml` and `order-x.xml` that is
    /// present (names compared ignoring ASCII case). A file the
    /// Catalog's `/AF` refers to is preferred to one it does not. The
    /// returned file's [`AssociatedFile::data`] can still be `None` if it
    /// could not be read or was too large.
    pub fn factur_x_xml(&self) -> Option<&AssociatedFile> {
        let declared = self
            .factur_x
            .as_ref()
            .and_then(|fx| fx.document_file_name.as_deref());
        let names = declared.into_iter().chain([
            "factur-x.xml",
            "xrechnung.xml",
            "zugferd-invoice.xml",
            "order-x.xml",
        ]);
        for name in names {
            let mut matching = self
                .files
                .iter()
                .filter(|f| f.name().is_some_and(|n| n.eq_ignore_ascii_case(name)));
            let first = matching.next();
            if let Some(found) = first
                .filter(|f| f.associated_with_document)
                .or_else(|| matching.find(|f| f.associated_with_document))
                .or(first)
            {
                return Some(found);
            }
        }
        None
    }
}

/// One embedded file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AssociatedFile {
    /// The file specification object; `None` for a direct dictionary.
    pub file_spec: Option<ObjRef>,
    /// The embedded file stream.
    pub stream: ObjRef,
    /// The file specification's `/F`, decoded as a text string.
    pub file_name: Option<String>,
    /// The file specification's `/UF`, decoded as a text string.
    pub unicode_file_name: Option<String>,
    /// The file specification's `/Desc`, decoded as a text string.
    pub description: Option<String>,
    /// The stream's `/Subtype`, the MIME type, e.g. `text/xml`. A name in
    /// the file (`/text#2Fxml`), given here without the slash prefix.
    pub mime_type: Option<String>,
    /// The file specification's `/AFRelationship`, e.g. `Alternative`.
    pub relationship: Option<String>,
    /// Some `/AF` array refers to the file specification: it is an
    /// associated file in the sense of ISO 32000-2 §14.13. Also true,
    /// best-effort, for a direct dictionary in the Catalog's `/AF`, although
    /// a file specification with `/EF` must be indirectly referenced (ISO
    /// 32000-2 Table 43); a direct dictionary in another owner's `/AF` is
    /// not tracked.
    pub associated: bool,
    /// The Catalog's own `/AF` refers to it: it is associated with the
    /// whole document, as Factur-X requires for its XML.
    pub associated_with_document: bool,
    /// The file specification is a value of the Catalog's
    /// `/Names /EmbeddedFiles` tree.
    pub in_embedded_files: bool,
    /// The stream's `/Params`.
    pub params: FileParams,
    pub contents: FileContents,
}

impl AssociatedFile {
    /// The file's name: `/UF` when present, else `/F`.
    pub fn name(&self) -> Option<&str> {
        self.unicode_file_name
            .as_deref()
            .or(self.file_name.as_deref())
    }

    /// The decoded bytes, when they could be read.
    pub fn data(&self) -> Option<&[u8]> {
        match &self.contents {
            FileContents::Data(bytes) => Some(bytes),
            _ => None,
        }
    }
}

/// The `/Params` of an embedded file stream (ISO 32000-1 Table 46), as
/// stored. Dates are PDF date strings such as `D:20261219080000+01'00'`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct FileParams {
    /// `/Size`: the uncompressed size the file declares. Not checked
    /// against the data.
    pub size: Option<u64>,
    pub creation_date: Option<String>,
    pub mod_date: Option<String>,
    /// `/CheckSum`: 16 bytes of MD5 when well-formed. Not checked.
    pub checksum: Option<Vec<u8>>,
}

/// The contents of an embedded file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FileContents {
    /// The decoded bytes.
    Data(Vec<u8>),
    /// Returning the file would exceed
    /// [`crate::Limits::associated_file_bytes`]. `size` is the decoded size,
    /// or the stored size of an unfiltered stream, which is not decoded.
    TooLarge { size: u64 },
    /// The data could not be read.
    Unavailable(Reason),
}

impl fmt::Display for FileContents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Data(bytes) => write!(f, "{} bytes", bytes.len()),
            Self::TooLarge { size } => write!(f, "too large ({size} bytes)"),
            Self::Unavailable(reason) => write!(f, "unavailable: {reason}"),
        }
    }
}

/// The Factur-X family of XMP extension schemas: Factur-X and ZUGFeRD
/// 2.1 and later, ZUGFeRD 2.0, ZUGFeRD 1.0 and Order-X. Values as written.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub struct FacturX {
    /// The schema's namespace URI, e.g.
    /// `urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#`.
    pub namespace: String,
    /// `DocumentType`, e.g. `INVOICE`.
    pub document_type: Option<String>,
    /// `DocumentFileName`, e.g. `factur-x.xml`.
    pub document_file_name: Option<String>,
    /// `Version`, e.g. `1.0`.
    pub version: Option<String>,
    /// `ConformanceLevel`, e.g. `EN 16931`.
    pub conformance_level: Option<String>,
}

/// The namespaces of the Factur-X family: Factur-X and ZUGFeRD 2.1+,
/// Order-X, ZUGFeRD 2.0, ZUGFeRD 1.0.
const FACTUR_X_NAMESPACES: [&str; 4] = [
    "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#",
    "urn:factur-x:pdfa:CrossIndustryDocument:1p0#",
    "urn:zugferd:pdfa:CrossIndustryDocument:invoice:2p0#",
    "urn:ferd:pdfa:CrossIndustryDocument:invoice:1p0#",
];

pub(crate) fn collect(
    verifier: &mut Verifier<'_, '_>,
    max_bytes: usize,
    budget: &mut WorkBudget,
) -> AssociatedFiles {
    let facts = verifier.embedded_file_contents(max_bytes, budget);
    let mut incomplete = match &facts.completeness {
        Completeness::Incomplete(r) => Some(reason(r)),
        _ => None,
    };
    let files = facts
        .observations
        .into_iter()
        .map(|o| file(o.fact))
        .collect();
    let xmp = verifier.collect(&EvidenceRequest::of(FactKind::XmpPackets), budget);
    let mut factur_x = None;
    if let Some(packets) = xmp.xmp_packets {
        if let (Completeness::Incomplete(r), None) = (&packets.completeness, &incomplete) {
            // Only the Catalog's packet counts; a gap elsewhere may hide it.
            if !packets.observations.iter().any(|o| o.fact.catalog) {
                incomplete = Some(reason(r));
            }
        }
        factur_x = packets
            .observations
            .iter()
            .filter(|o| o.fact.catalog)
            .find_map(|o| match &o.fact.reading {
                XmpReading::Packet(packet) => facturx_of(packet),
                _ => None,
            });
    }
    AssociatedFiles {
        files,
        factur_x,
        incomplete,
    }
}

fn facturx_of(packet: &strictpdf_verification::XmpPacket) -> Option<FacturX> {
    let namespace = FACTUR_X_NAMESPACES
        .into_iter()
        .find(|ns| packet.properties.iter().any(|p| p.namespace == *ns))?;
    let text = |name: &str| {
        packet
            .property(namespace, name)
            .and_then(|p| p.text())
            .map(|t| t.trim().to_string())
    };
    Some(FacturX {
        namespace: namespace.to_string(),
        document_type: text("DocumentType"),
        document_file_name: text("DocumentFileName"),
        version: text("Version"),
        conformance_level: text("ConformanceLevel"),
    })
}

fn name(entry: &NameEntry) -> Option<String> {
    match entry {
        NameEntry::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

fn file(content: EmbeddedFileContent) -> AssociatedFile {
    let text = |bytes: &Option<Vec<u8>>| bytes.as_deref().map(text_string);
    AssociatedFile {
        file_spec: content.file_spec.map(obj),
        stream: obj(content.stream),
        file_name: text(&content.file_name),
        unicode_file_name: text(&content.unicode_file_name),
        description: text(&content.description),
        mime_type: name(&content.subtype),
        relationship: name(&content.relationship),
        associated: content.associated,
        associated_with_document: content.associated_with_document,
        in_embedded_files: content.in_embedded_files,
        params: FileParams {
            size: content.params.size,
            creation_date: text(&content.params.creation_date),
            mod_date: text(&content.params.mod_date),
            checksum: content.params.checksum,
        },
        contents: match content.data {
            ContentData::Bytes(bytes) => FileContents::Data(bytes),
            ContentData::TooLarge { size } => FileContents::TooLarge { size },
            ContentData::Unavailable(r) => FileContents::Unavailable(reason(&r)),
            other => FileContents::Unavailable(Reason::Unsupported {
                feature: format!("{other:?}"),
            }),
        },
    }
}
