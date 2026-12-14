//! XObject, ExtGState and rendering intent facts (R-6.2.5, R-6.2.6,
//! R-6.2.8, R-6.2.9, R-6.2.10).

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_core::ObjRef;
use strictpdf_verification::{
    EvidenceSet, ExtGStateFact, FactKind, Facts, FormEntries, ImageEntries, ImageRole,
    IntentSource, JpxData, NameEntry, XObjectFact,
};
use test_pdf::{E, Pdf, zero};

/// One page (3) with `/Resources` and `/Contents 4 0 R` (`content`);
/// objects from 5; a body starting with `stream ` is a stream with the
/// rest as its dictionary entries.
fn file(resources: &str, content: &str, objects: &[&str]) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let mut entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                &format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources {resources} /Contents 4 0 R >>"
                ),
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "", content.as_bytes()))),
    ];
    for (i, body) in objects.iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 5;
        let at = match body.strip_prefix("stream ") {
            Some(dict) => pdf.stream_obj(number, dict, b"q Q"),
            None => pdf.obj(number, body),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

fn all(bytes: &[u8]) -> EvidenceSet {
    let mut set = collect(bytes, FactKind::XObjects);
    let other = collect(bytes, FactKind::ExtGStates);
    set.ext_gstates = other.ext_gstates;
    set.rendering_intents = collect(bytes, FactKind::RenderingIntents).rendering_intents;
    set
}

fn facts<T>(found: Option<Facts<T>>) -> Vec<T> {
    let found = found.unwrap();
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found.observations.into_iter().map(|o| o.fact).collect()
}

fn r(num: u32) -> ObjRef {
    ObjRef { num, generation: 0 }
}

fn name(n: &str) -> NameEntry {
    NameEntry::Name(n.as_bytes().to_vec())
}

#[test]
fn xobjects_and_their_masks() {
    let bytes = file(
        "<< /XObject << /Im 5 0 R /Fm 6 0 R /P 7 0 R >> >>",
        "/Im Do",
        &[
            "stream /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /Interpolate true /Alternates [] /Intent /Perceptual /Mask 8 0 R /SMask 9 0 R",
            "stream /Subtype /Form /BBox [0 0 1 1] /Subtype2 /PS /Ref << >> /OPI << >>",
            "stream /Subtype /PS",
            "stream /Subtype /Image /ImageMask true /Width 1 /Height 1 /BitsPerComponent 2",
            "stream /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8",
        ],
    );
    let set = all(&bytes);
    let found = facts(set.xobjects);
    let image = |role, interpolate, bpc| {
        Some(ImageEntries {
            role,
            interpolate,
            bits_per_component: Some(bpc),
            has_colour_space: false,
            jpx: None,
        })
    };
    assert_eq!(
        found,
        vec![
            XObjectFact {
                object: r(5),
                subtype: name("Image"),
                opi: false,
                alternates: true,
                image: image(ImageRole::XObject, true, 8),
                form: None,
            },
            XObjectFact {
                object: r(8),
                subtype: name("Image"),
                opi: false,
                alternates: false,
                image: image(ImageRole::Mask, false, 2),
                form: None,
            },
            XObjectFact {
                object: r(9),
                subtype: name("Image"),
                opi: false,
                alternates: false,
                image: image(ImageRole::SoftMask, false, 8),
                form: None,
            },
            XObjectFact {
                object: r(6),
                subtype: name("Form"),
                opi: true,
                alternates: false,
                image: None,
                form: Some(FormEntries {
                    subtype2: name("PS"),
                    postscript: false,
                    reference: true,
                }),
            },
            XObjectFact {
                object: r(7),
                subtype: name("PS"),
                opi: false,
                alternates: false,
                image: None,
                form: None,
            },
        ]
    );
    let intents = facts(set.rendering_intents);
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].intent, b"Perceptual");
    assert_eq!(intents[0].source, IntentSource::Image);
}

#[test]
fn graphics_states_and_intents() {
    let bytes = file(
        "<< /ExtGState << /A << /TR /Identity /TR2 /Default /RI /Saturation >> /B 5 0 R /C << /BM [5 /Multiply /Screen] >> >> >>",
        "/A gs /Foo ri BI /W 1 /H 1 /BPC 8 /CS /G /Intent /Bar ID \x00 EI",
        &[
            "<< /HTP [1 1] /TR2 6 0 R /BM /Weird >>",
            "<< /FunctionType 2 >>",
        ],
    );
    let set = all(&bytes);
    let states = facts(set.ext_gstates);
    assert_eq!(
        states,
        vec![
            ExtGStateFact {
                object: None,
                transfer: true,
                transfer2: Some(name("Default")),
                halftone_phase: false,
                blend_mode: None,
                halftones: Vec::new(),
            },
            ExtGStateFact {
                object: Some(r(5)),
                transfer: false,
                transfer2: Some(NameEntry::Malformed),
                halftone_phase: true,
                blend_mode: Some(b"Weird".to_vec()),
                halftones: Vec::new(),
            },
            ExtGStateFact {
                object: None,
                transfer: false,
                transfer2: None,
                halftone_phase: false,
                blend_mode: Some(b"Multiply".to_vec()),
                halftones: Vec::new(),
            },
        ]
    );
    let mut intents: Vec<_> = facts(set.rendering_intents)
        .into_iter()
        .map(|i| (i.source, String::from_utf8(i.intent).unwrap()))
        .collect();
    intents.sort_by_key(|(_, n)| n.clone());
    assert_eq!(
        intents,
        vec![
            (IntentSource::InlineImage, "Bar".to_owned()),
            (IntentSource::Operator, "Foo".to_owned()),
            (IntentSource::ExtGState, "Saturation".to_owned()),
        ]
    );
}

#[test]
fn resources_of_an_unreadable_stream_are_still_found() {
    // The page content uses a filter the scan does not support.
    let mut pdf = Pdf::new();
    let entries = vec![
        zero(),
        (1, E::Used(pdf.obj(1, "<< /Type /Catalog /Pages 2 0 R >>"))),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /ExtGState << /A << /TR /Identity >> >> >> /Contents 4 0 R >>",
            )),
        ),
        (4, E::Used(pdf.stream_obj(4, "/Filter /LZWDecode", b"x"))),
    ];
    pdf.classic(&entries, "/Size 5 /Root 1 0 R");
    let states = facts(collect(&pdf.bytes, FactKind::ExtGStates).ext_gstates);
    assert!(states[0].transfer);
    let content = collect(&pdf.bytes, FactKind::ContentStreams)
        .content_streams
        .unwrap();
    assert!(!content.completeness.is_complete());
}

/// A halftone's colorant, type, name and transfer function presence.
type Summary = (Option<String>, Option<i64>, Option<String>, bool);

#[test]
fn halftones_and_their_components() {
    let bytes = file(
        "<< /ExtGState << /A << /HT /Default >> /B << /HT /Round >> /C << /HT 5 0 R >> /D << /HT 7 >> >> >>",
        "",
        &[
            "stream /HalftoneType 5 /Default << /HalftoneType 1 >> /Cyan 6 0 R /Spot << /HalftoneType 6 /HalftoneName (S) /TransferFunction /Identity >>",
            "<< /HalftoneType 1 /TransferFunction null >>",
        ],
    );
    let states = facts(all(&bytes).ext_gstates);
    let summary: Vec<Vec<Summary>> = states
        .iter()
        .map(|s| {
            s.halftones
                .iter()
                .map(|h| {
                    let text = |b: &Option<Vec<u8>>| {
                        b.as_ref().map(|b| String::from_utf8_lossy(b).into_owned())
                    };
                    (
                        text(&h.colorant),
                        h.halftone_type,
                        text(&h.name),
                        h.transfer_function,
                    )
                })
                .collect()
        })
        .collect();
    let s = |x: &str| Some(x.to_owned());
    assert_eq!(
        summary,
        vec![
            vec![(None, Some(1), None, false)],
            vec![(None, None, s("Round"), false)],
            vec![
                (None, Some(5), None, false),
                (s("Default"), Some(1), None, false),
                (s("Cyan"), Some(1), None, false),
                (s("Spot"), Some(6), s("S"), true),
            ],
            vec![],
        ]
    );
}

#[test]
fn jpeg2000_images_carry_their_header() {
    let bytes = file(
        "<< /XObject << /A 5 0 R /B 6 0 R /C 7 0 R >> >>",
        "/A Do",
        &[
            "stream /Subtype /Image /Width 1 /Height 1 /Filter /JPXDecode /ColorSpace /DeviceRGB",
            "stream /Subtype /Image /Width 1 /Height 1 /Filter [/FlateDecode /JPXDecode]",
            "stream /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace null",
        ],
    );
    let found = facts(all(&bytes).xobjects);
    let images: Vec<_> = found.iter().map(|x| x.image.clone().unwrap()).collect();
    // Data without the JP2 signature reads as veraPDF's defaults.
    let Some(JpxData::Read(header)) = &images[0].jpx else {
        panic!("{:?}", images[0].jpx);
    };
    assert_eq!((header.colour_channels, header.bit_depth), (0, 0));
    assert!(images[0].has_colour_space);
    assert_eq!(images[1].jpx, Some(JpxData::Unread));
    assert_eq!(images[2].jpx, None);
    assert!(!images[2].has_colour_space);
}
