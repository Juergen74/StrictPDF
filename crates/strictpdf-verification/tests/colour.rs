//! Colour space use in content: device spaces after default colour
//! spaces, and ICC-based spaces with their profile headers.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_verification::{
    ColourSource, ColourSpaceUse, ColourUseFact, DeviceFamily, FactKind, Facts,
};
use test_pdf::{E, Pdf, zero};

enum O<'a> {
    D(&'a str),
    S(&'a str, Vec<u8>),
}

/// One page (object 3) with `page` in its dictionary; objects from 4 on.
fn file(page: &str, objects: Vec<O<'_>>) -> Vec<u8> {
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
                &format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] {page} >>"),
            )),
        ),
    ];
    for (i, object) in objects.into_iter().enumerate() {
        let number = u32::try_from(i).unwrap() + 4;
        let at = match object {
            O::D(body) => pdf.obj(number, body),
            O::S(dict, data) => pdf.stream_obj(number, dict, &data),
        };
        entries.push((number, E::Used(at)));
    }
    let size = entries.len();
    pdf.classic(&entries, &format!("/Size {size} /Root 1 0 R"));
    pdf.bytes
}

fn icc(class: &[u8; 4], space: &[u8; 4]) -> Vec<u8> {
    let mut bytes = vec![0u8; 148];
    bytes[0..4].copy_from_slice(&148u32.to_be_bytes());
    bytes[8] = 2;
    bytes[12..16].copy_from_slice(class);
    bytes[16..20].copy_from_slice(space);
    bytes[36..40].copy_from_slice(b"acsp");
    bytes[128..132].copy_from_slice(&1u32.to_be_bytes());
    bytes[132..136].copy_from_slice(b"desc");
    bytes[136..140].copy_from_slice(&144u32.to_be_bytes());
    bytes[140..144].copy_from_slice(&4u32.to_be_bytes());
    bytes
}

fn uses(bytes: &[u8]) -> Vec<(ColourSpaceUse, ColourSource)> {
    let found: Facts<ColourUseFact> = collect(bytes, FactKind::ColourUse).colour_use.unwrap();
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found
        .observations
        .into_iter()
        .map(|o| (o.fact.space, o.fact.source))
        .collect()
}

fn device(family: DeviceFamily) -> ColourSpaceUse {
    ColourSpaceUse::Device(family)
}

#[test]
fn colour_operators_use_device_spaces_once_per_stream() {
    let bytes = file(
        "/Contents 4 0 R",
        vec![O::S("", b"0 g 1 0 0 rg 0 1 0 RG 0 0 0 1 k 0.5 g".to_vec())],
    );
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Gray), ColourSource::ColourOperator),
            (device(DeviceFamily::Rgb), ColourSource::ColourOperator),
            (device(DeviceFamily::Cmyk), ColourSource::ColourOperator),
        ]
    );
}

#[test]
fn default_colour_spaces_replace_device_spaces() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << /DefaultRGB [/ICCBased 5 0 R] >> >>",
        vec![
            O::S("", b"1 0 0 rg /DeviceRGB cs".to_vec()),
            O::S("/N 3", icc(b"mntr", b"RGB ")),
        ],
    );
    let found = uses(&bytes);
    assert_eq!(found.len(), 2);
    for (space, _) in found {
        let ColourSpaceUse::IccBased {
            header, components, ..
        } = space
        else {
            panic!("{space:?}");
        };
        assert_eq!(header.device_class, *b"mntr");
        assert_eq!(components, Some(3));
    }
    // A default that is itself DeviceRGB keeps the device space.
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << /DefaultRGB /DeviceRGB >> >>",
        vec![O::S("", b"1 0 0 rg".to_vec())],
    );
    assert_eq!(
        uses(&bytes),
        vec![(device(DeviceFamily::Rgb), ColourSource::ColourOperator)]
    );
}

#[test]
fn spaces_are_followed_into_bases_and_alternates() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << \
         /Ix [/Indexed /DeviceCMYK 1 <00000000ffffffff>] \
         /Sep [/Separation /Spot /DeviceRGB 5 0 R] \
         /Pat [/Pattern /DeviceGray] /Lab [/Lab << /WhitePoint [1 1 1] >>] >> >>",
        vec![
            O::S("", b"/Ix cs /Sep CS /Pat cs /Lab cs".to_vec()),
            O::D("<< /FunctionType 2 /Domain [0 1] /N 1 >>"),
        ],
    );
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Cmyk), ColourSource::SelectedSpace),
            (device(DeviceFamily::Rgb), ColourSource::SelectedSpace),
            (device(DeviceFamily::Gray), ColourSource::SelectedSpace),
        ]
    );
}

#[test]
fn images_and_shadings_are_uses() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /XObject << /Im 5 0 R /Mask 6 0 R >> \
         /Shading << /Sh << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 1 1] \
         /Function 7 0 R >> >> >>",
        vec![
            O::S(
                "",
                b"/Im Do /Mask Do /Sh sh BI /W 1 /H 1 /BPC 8 /CS /G ID x EI".to_vec(),
            ),
            O::S(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceRGB",
                vec![0, 0, 0],
            ),
            O::S(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ImageMask true \
                 /ColorSpace /DeviceRGB",
                vec![0],
            ),
            O::D("<< /FunctionType 2 /Domain [0 1] /N 1 >>"),
        ],
    );
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Rgb), ColourSource::Image),
            (device(DeviceFamily::Cmyk), ColourSource::Shading),
            (device(DeviceFamily::Gray), ColourSource::InlineImage),
        ]
    );
}

#[test]
fn unreadable_profiles_leave_colour_use_unknown() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << /C [/ICCBased 5 0 R] >> >>",
        vec![
            O::S("", b"/C cs q Q".to_vec()),
            O::S("/N 3", b"junk".to_vec()),
        ],
    );
    let set = collect(&bytes, FactKind::ColourUse);
    assert!(!set.colour_use.unwrap().completeness.is_complete());
    // The rest of the content is still scanned.
    let streams = collect(&bytes, FactKind::ContentStreams)
        .content_streams
        .unwrap();
    assert!(streams.completeness.is_complete());
    assert_eq!(streams.observations[0].fact.max_nesting, 1);
}
