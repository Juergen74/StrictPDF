//! Embedded files and Factur-X metadata returned with the report.

// Helpers outside #[test] functions are test code too.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::Write;

use strictpdf::{FileContents, Limits, ValidationStatus, Validator};
use test_pdf::{E, Pdf, zero};

/// A small CII invoice, standing in for the real thing.
const INVOICE_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<rsm:CrossIndustryInvoice \
xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100\">\
<rsm:ExchangedDocument><ram:ID \
xmlns:ram=\"urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100\">\
RE-2026-0042</ram:ID></rsm:ExchangedDocument></rsm:CrossIndustryInvoice>\n";

/// PDF/A-3B identification, the Factur-X properties and their extension
/// schema, as ISO 19005-3 §6.6.2.3 requires for a custom namespace.
fn xmp(file_name: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF \
xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\
<pdfaid:part>3</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance></rdf:Description>\
<rdf:Description rdf:about=\"\" \
xmlns:fx=\"urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#\">\
<fx:DocumentType>INVOICE</fx:DocumentType>\
<fx:DocumentFileName>{file_name}</fx:DocumentFileName>\
<fx:Version>1.0</fx:Version>\
<fx:ConformanceLevel>EN 16931</fx:ConformanceLevel></rdf:Description>\
<rdf:Description rdf:about=\"\" \
xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" \
xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\" \
xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\
<pdfaExtension:schemas><rdf:Bag><rdf:li rdf:parseType=\"Resource\">\
<pdfaSchema:schema>Factur-X PDFA Extension Schema</pdfaSchema:schema>\
<pdfaSchema:namespaceURI>urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#</pdfaSchema:namespaceURI>\
<pdfaSchema:prefix>fx</pdfaSchema:prefix>\
<pdfaSchema:property><rdf:Seq>{}{}{}{}</rdf:Seq></pdfaSchema:property>\
</rdf:li></rdf:Bag></pdfaExtension:schemas></rdf:Description>\
</rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>",
        property("DocumentFileName", "name of the embedded XML invoice file"),
        property("DocumentType", "INVOICE"),
        property("Version", "The actual version of the Factur-X XML schema"),
        property(
            "ConformanceLevel",
            "The conformance level of the embedded data"
        ),
    )
}

fn property(name: &str, description: &str) -> String {
    format!(
        "<rdf:li rdf:parseType=\"Resource\">\
<pdfaProperty:name>{name}</pdfaProperty:name>\
<pdfaProperty:valueType>Text</pdfaProperty:valueType>\
<pdfaProperty:category>external</pdfaProperty:category>\
<pdfaProperty:description>{description}</pdfaProperty:description></rdf:li>"
    )
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// How the hybrid file is put together.
struct Hybrid {
    /// The file name in `/F`, `/UF` and the name tree.
    name: &'static str,
    /// The XMP `DocumentFileName`, when not `name`.
    declared: Option<&'static str>,
    /// Flate-compress the embedded file.
    compress: bool,
    /// Extra embedded files after the invoice: (name, data).
    extra: Vec<(&'static str, Vec<u8>)>,
}

impl Default for Hybrid {
    fn default() -> Self {
        Self {
            name: "factur-x.xml",
            declared: None,
            compress: true,
            extra: Vec::new(),
        }
    }
}

/// A one-page-tree hybrid file in the shape Factur-X writers produce:
/// Catalog with `/AF`, `/Names /EmbeddedFiles`, an XMP stream with the
/// Factur-X schema, and the XML as a Flate-compressed embedded file.
fn hybrid(options: &Hybrid) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    let mut specs = vec![(options.name, INVOICE_XML.as_bytes().to_vec(), "Alternative")];
    for (name, data) in &options.extra {
        specs.push((name, data.clone(), "Data"));
    }
    // Objects: 1 Catalog, 2 Pages, 3 XMP, then a spec and a stream per file.
    let af: Vec<String> = (0..specs.len())
        .map(|i| format!("{} 0 R", 4 + 2 * i))
        .collect();
    let names: Vec<String> = specs
        .iter()
        .enumerate()
        .map(|(i, (name, _, _))| format!("({name}) {} 0 R", 4 + 2 * i))
        .collect();
    entries.push((
        1,
        E::Used(pdf.obj(
            1,
            &format!(
                "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R /AF [{}] \
                 /Names << /EmbeddedFiles << /Names [{}] >> >> >>",
                af.join(" "),
                names.join(" ")
            ),
        )),
    ));
    entries.push((
        2,
        E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
    ));
    entries.push((
        3,
        E::Used(pdf.stream_obj(
            3,
            "/Type /Metadata /Subtype /XML",
            xmp(options.declared.unwrap_or(options.name)).as_bytes(),
        )),
    ));
    for (i, (name, data, relationship)) in specs.iter().enumerate() {
        let spec = u32::try_from(4 + 2 * i).unwrap();
        let stream = spec + 1;
        entries.push((
            spec,
            E::Used(pdf.obj(
                spec,
                &format!(
                    "<< /Type /Filespec /F ({name}) /UF ({name}) /Desc (Invoice data) \
                     /AFRelationship /{relationship} /EF << /F {stream} 0 R /UF {stream} 0 R >> >>"
                ),
            )),
        ));
        let (filter, bytes) = if options.compress {
            ("/Filter /FlateDecode", deflate(data))
        } else {
            ("", data.clone())
        };
        entries.push((
            stream,
            E::Used(pdf.stream_obj(
                stream,
                &format!(
                    "/Type /EmbeddedFile /Subtype /text#2Fxml {filter} \
                     /Params << /ModDate (D:20261219080000+01'00') /Size {} >>",
                    data.len()
                ),
                &bytes,
            )),
        ));
    }
    let size = entries.len();
    pdf.classic(
        &entries,
        &format!("/Size {size} /Root 1 0 R /ID [<01> <02>]"),
    );
    pdf.bytes
}

fn with_files() -> Validator {
    Validator::pdfa3b().with_associated_files(true)
}

#[test]
fn off_by_default() {
    let report = Validator::pdfa3b().validate(&hybrid(&Hybrid::default()));
    assert_eq!(report.associated_files, None);
}

#[test]
fn a_factur_x_hybrid_returns_its_xml_and_metadata_in_one_run() {
    let bytes = hybrid(&Hybrid::default());
    let plain = Validator::pdfa3b().validate(&bytes);
    let report = with_files().validate(&bytes);
    assert_eq!(report.status, ValidationStatus::Compliant, "{report:#?}");
    // The option changes nothing but the new field.
    assert_eq!(report.status, plain.status);
    assert_eq!(report.findings, plain.findings);
    assert_eq!(report.rules, plain.rules);

    let files = report.associated_files.as_ref().unwrap();
    assert_eq!(files.incomplete, None);
    assert_eq!(files.files.len(), 1, "/F and /UF name the same stream");
    let file = &files.files[0];
    assert_eq!(file.name(), Some("factur-x.xml"));
    assert_eq!(file.description.as_deref(), Some("Invoice data"));
    assert_eq!(file.mime_type.as_deref(), Some("text/xml"));
    assert_eq!(file.relationship.as_deref(), Some("Alternative"));
    assert!(file.associated && file.associated_with_document && file.in_embedded_files);
    assert_eq!(file.file_spec, Some(strictpdf::ObjRef::new(4, 0)));
    assert_eq!(file.stream, strictpdf::ObjRef::new(5, 0));
    assert_eq!(
        file.params.mod_date.as_deref(),
        Some("D:20261219080000+01'00'")
    );
    assert_eq!(file.params.size, Some(INVOICE_XML.len() as u64));
    assert_eq!(file.data(), Some(INVOICE_XML.as_bytes()));

    let fx = files.factur_x.as_ref().unwrap();
    assert_eq!(
        fx.namespace,
        "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#"
    );
    assert_eq!(fx.document_type.as_deref(), Some("INVOICE"));
    assert_eq!(fx.document_file_name.as_deref(), Some("factur-x.xml"));
    assert_eq!(fx.version.as_deref(), Some("1.0"));
    assert_eq!(fx.conformance_level.as_deref(), Some("EN 16931"));

    assert_eq!(
        files.factur_x_xml().and_then(|f| f.data()),
        Some(INVOICE_XML.as_bytes())
    );
}

#[test]
fn the_xml_is_found_by_the_name_the_metadata_declares() {
    let bytes = hybrid(&Hybrid {
        name: "xrechnung.xml",
        declared: None,
        compress: false,
        extra: vec![("factur-x.xml", b"<not-the-invoice/>".to_vec())],
    });
    let report = with_files().validate(&bytes);
    let files = report.associated_files.unwrap();
    assert_eq!(files.files.len(), 2);
    let xml = files.factur_x_xml().unwrap();
    assert_eq!(xml.name(), Some("xrechnung.xml"));
    assert_eq!(xml.data(), Some(INVOICE_XML.as_bytes()));
    assert_eq!(files.files[1].relationship.as_deref(), Some("Data"));
}

#[test]
fn returned_bytes_are_capped() {
    let big = vec![b'x'; 4096];
    let bytes = hybrid(&Hybrid {
        extra: vec![("big.xml", big)],
        ..Hybrid::default()
    });
    let cap = INVOICE_XML.len() + 100;
    let report = with_files()
        .with_limits(Limits::default().with_associated_file_bytes(cap))
        .validate(&bytes);
    let files = report.associated_files.unwrap();
    assert_eq!(files.files[0].data(), Some(INVOICE_XML.as_bytes()));
    assert_eq!(
        files.files[1].contents,
        FileContents::TooLarge { size: 4096 },
        "listed, without its data"
    );
    // Unfiltered data over the cap is not even decoded.
    let bytes = hybrid(&Hybrid {
        compress: false,
        ..Hybrid::default()
    });
    let report = with_files()
        .with_limits(Limits::default().with_associated_file_bytes(10))
        .validate(&bytes);
    let file = &report.associated_files.unwrap().files[0];
    assert_eq!(
        file.contents,
        FileContents::TooLarge {
            size: INVOICE_XML.len() as u64
        }
    );
}

#[test]
fn a_compression_bomb_stops_at_the_decoded_bytes_budget() {
    let bomb = vec![0u8; 8 * 1024 * 1024];
    let bytes = hybrid(&Hybrid {
        extra: vec![("bomb.bin", bomb)],
        ..Hybrid::default()
    });
    let report = with_files()
        .with_limits(Limits::default().with_decoded_bytes(1024 * 1024))
        .validate(&bytes);
    let files = report.associated_files.unwrap();
    let bomb = files
        .files
        .iter()
        .find(|f| f.name() == Some("bomb.bin"))
        .unwrap();
    assert!(
        matches!(bomb.contents, FileContents::Unavailable(_)),
        "{}",
        bomb.contents
    );
    assert!(bomb.data().is_none());
}

#[test]
fn a_file_without_embedded_files_returns_an_empty_list() {
    let pdf = test_pdf::simple("", &[], "/ID [<01> <02>]");
    let files = with_files().validate(&pdf.bytes).associated_files.unwrap();
    assert!(files.files.is_empty());
    assert_eq!(files.factur_x, None);
    assert_eq!(files.incomplete, None);
    assert_eq!(files.factur_x_xml(), None);
}

#[test]
fn an_unreadable_file_says_the_list_is_incomplete() {
    let files = with_files()
        .validate(b"%PDF-1.7\ngarbage")
        .associated_files
        .unwrap();
    assert!(files.files.is_empty());
    assert!(files.incomplete.is_some());
}

#[test]
fn a_declared_name_without_its_file_falls_back_to_the_conventional_names() {
    // The XMP names a file that is not there; `factur-x.xml` is.
    let bytes = hybrid(&Hybrid {
        name: "invoice.xml",
        declared: Some("missing.xml"),
        compress: false,
        extra: vec![("factur-x.xml", b"<fallback/>".to_vec())],
    });
    let files = with_files().validate(&bytes).associated_files.unwrap();
    assert_eq!(
        files
            .factur_x
            .as_ref()
            .unwrap()
            .document_file_name
            .as_deref(),
        Some("missing.xml"),
        "the metadata is reported as written"
    );
    let xml = files.factur_x_xml().unwrap();
    assert_eq!(xml.name(), Some("factur-x.xml"));
    assert_eq!(xml.data(), Some(b"<fallback/>".as_slice()));
    // A file under neither the declared nor a conventional name is not
    // picked.
    let bytes = hybrid(&Hybrid {
        name: "invoice.xml",
        declared: Some("missing.xml"),
        ..Hybrid::default()
    });
    let files = with_files().validate(&bytes).associated_files.unwrap();
    assert_eq!(files.files.len(), 1);
    assert_eq!(files.factur_x_xml(), None);
}

/// A file whose Catalog `/AF` holds the file specification as a direct
/// dictionary; `indirect_array` puts the array itself in an object of its
/// own. NOT conforming: a file specification with `/EF` "shall be
/// indirectly referenced" (ISO 32000-1 Table 44, ISO 32000-2 Table 43).
/// Writers get this wrong, so the files are still returned, best-effort.
fn direct_af(indirect_array: bool) -> Vec<u8> {
    let spec = "<< /Type /Filespec /F (factur-x.xml) /UF (factur-x.xml) \
                /AFRelationship /Alternative /EF << /F 3 0 R >> >>";
    let mut pdf = Pdf::new();
    let mut entries = vec![zero()];
    let af = if indirect_array {
        "4 0 R".to_string()
    } else {
        format!("[{spec}]")
    };
    entries.push((
        1,
        E::Used(pdf.obj(1, &format!("<< /Type /Catalog /Pages 2 0 R /AF {af} >>"))),
    ));
    entries.push((
        2,
        E::Used(pdf.obj(2, "<< /Type /Pages /Kids [] /Count 0 >>")),
    ));
    entries.push((
        3,
        E::Used(pdf.stream_obj(
            3,
            "/Type /EmbeddedFile /Subtype /text#2Fxml",
            INVOICE_XML.as_bytes(),
        )),
    ));
    if indirect_array {
        entries.push((4, E::Used(pdf.obj(4, &format!("[{spec}]")))));
    }
    let size = entries.len();
    pdf.classic(
        &entries,
        &format!("/Size {size} /Root 1 0 R /ID [<01> <02>]"),
    );
    pdf.bytes
}

#[test]
fn a_non_conforming_direct_file_specification_in_the_catalog_af_is_still_returned() {
    for indirect_array in [false, true] {
        let bytes = direct_af(indirect_array);
        let plain = Validator::pdfa3b().validate(&bytes);
        let report = with_files().validate(&bytes);
        assert_eq!(report.rules, plain.rules, "the rules see the same file");
        let files = report.associated_files.unwrap();
        assert_eq!(files.files.len(), 1, "indirect array: {indirect_array}");
        let file = &files.files[0];
        assert_eq!(file.file_spec, None, "a direct dictionary");
        assert!(
            file.associated_with_document,
            "indirect array: {indirect_array}"
        );
        assert!(file.associated);
        assert!(!file.in_embedded_files);
        assert_eq!(file.data(), Some(INVOICE_XML.as_bytes()));
        assert_eq!(files.factur_x_xml(), Some(file));
    }
}
