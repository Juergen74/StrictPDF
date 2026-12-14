//! XMP packet facts (R-6.6.2.1, R-6.6.4): which streams are read, and what
//! they hold.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::Completeness;
use strictpdf_verification::{FactKind, XmpPacketFact, XmpReading};
use test_pdf::{E, Pdf, zero};

const PACKET: &str = "<?xpacket begin='' id='W5M0MpCehiHzreSzNTczkc9d' bytes='1'?>\
<x:xmpmeta xmlns:x='adobe:ns:meta/'><rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'>\
<rdf:Description rdf:about='' xmlns:pdfaid='http://www.aiim.org/pdfa/ns/id/' pdfaid:part='3' pdfaid:conformance='B'/>\
</rdf:RDF></x:xmpmeta><?xpacket end='w'?>";

/// The Catalog's `/Metadata 3 0 R`; a page metadata stream 5; an untyped
/// stream 6 and a broken typed stream 7.
fn file() -> Vec<u8> {
    let typed = "/Type /Metadata /Subtype /XML";
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R /Metadata 3 0 R >>")),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [4 0 R] /Count 1 >>")),
        ),
        (3, E::Used(pdf.stream_obj(3, typed, PACKET.as_bytes()))),
        (
            4,
            E::Used(pdf.obj(
                4,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Metadata 5 0 R >>",
            )),
        ),
        (5, E::Used(pdf.stream_obj(5, typed, b"<a/>"))),
        (6, E::Used(pdf.stream_obj(6, "", b"<a>"))),
        (7, E::Used(pdf.stream_obj(7, typed, b"<a>"))),
    ];
    pdf.classic(&entries, "/Size 8 /Root 1 0 R");
    pdf.bytes
}

#[test]
fn every_metadata_stream_is_read() {
    let facts = collect(&file(), FactKind::XmpPackets).xmp_packets.unwrap();
    assert_eq!(facts.completeness, Completeness::Complete);
    let found: Vec<&XmpPacketFact> = facts.observations.iter().map(|o| &o.fact).collect();
    assert_eq!(
        found
            .iter()
            .map(|f| (f.stream.num, f.catalog))
            .collect::<Vec<_>>(),
        [(3, true), (5, false), (7, false)]
    );
    let XmpReading::Packet(main) = &found[0].reading else {
        panic!("{:?}", found[0].reading)
    };
    assert_eq!(main.header_attribute("bytes"), Some("1"));
    assert_eq!(
        main.property("http://www.aiim.org/pdfa/ns/id/", "part")
            .and_then(|p| p.text()),
        Some("3")
    );
    let XmpReading::Packet(page) = &found[1].reading else {
        panic!()
    };
    assert!(!page.has_rdf);
    assert!(matches!(
        found[2].reading,
        XmpReading::Problem {
            detail: "unclosed element",
            ..
        }
    ));
}
