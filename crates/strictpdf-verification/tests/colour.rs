//! Colour space use in content: device spaces after default colour
//! spaces, and ICC-based spaces with their profile headers.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_verification::{
    ColourSource, ColourSpaceUse, ColourUseFact, DeviceFamily, FactKind, Facts, ObjectShape,
    SpotColourFact, SpotSpace,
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
fn forms_nothing_paints_use_no_colour() {
    // Form 5 sits in the page's resources, but the page never paints it
    // (TN0010 A010; veraPDF 6-2-4-3-t02-pass-b).
    let bytes = file(
        "/Contents 4 0 R /Resources << /XObject << /X0 5 0 R >> >>",
        vec![
            O::S("", b"0 g".to_vec()),
            O::S(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
                b"0 0 0 1 k".to_vec(),
            ),
        ],
    );
    assert_eq!(
        uses(&bytes),
        vec![(device(DeviceFamily::Gray), ColourSource::ColourOperator)]
    );
}

#[test]
fn transparency_group_colour_spaces_are_uses_taken_as_written() {
    // The page group's DeviceCMYK stays DeviceCMYK although DefaultCMYK is
    // defined (veraPDF PDGroup); the painted form's group is a use too.
    let bytes = file(
        "/Contents 4 0 R /Group << /S /Transparency /CS /DeviceCMYK >> \
         /Resources << /ColorSpace << /DefaultCMYK [/ICCBased 6 0 R] >> /XObject << /X0 5 0 R >> >>",
        vec![
            O::S("", b"/X0 Do".to_vec()),
            O::S(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1] /Group << /S /Transparency /CS /DeviceRGB >>",
                Vec::new(),
            ),
            O::S("/N 4", icc(b"prtr", b"CMYK")),
        ],
    );
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Cmyk), ColourSource::Group),
            (device(DeviceFamily::Rgb), ColourSource::Group),
        ]
    );
}

#[test]
fn painting_with_the_initial_colour_uses_device_gray() {
    use ColourSource::{ColourOperator, InitialColour};
    // A path filled before any colour is set paints in DeviceGray
    // (veraPDF 6-2-4-3-t03-fail-d).
    let filled = file("/Contents 4 0 R", vec![O::S("", b"0 0 1 1 re f".to_vec())]);
    assert_eq!(
        uses(&filled),
        vec![(device(DeviceFamily::Gray), InitialColour)]
    );
    // Setting the fill colour first, or restoring it with Q, is no use of
    // the initial colour; stroking still is.
    let set = file(
        "/Contents 4 0 R",
        vec![O::S("", b"q 1 0 0 rg 0 0 1 1 re f Q".to_vec())],
    );
    assert_eq!(
        uses(&set),
        vec![(device(DeviceFamily::Rgb), ColourOperator)]
    );
    let restored = file(
        "/Contents 4 0 R",
        vec![O::S("", b"q 0 0 0 1 k Q 0 0 1 1 re f".to_vec())],
    );
    assert_eq!(
        uses(&restored),
        vec![
            (device(DeviceFamily::Cmyk), ColourOperator),
            (device(DeviceFamily::Gray), InitialColour),
        ]
    );
    let stroked = file(
        "/Contents 4 0 R",
        vec![O::S("", b"1 0 0 rg 0 0 1 1 re B".to_vec())],
    );
    assert_eq!(
        uses(&stroked),
        vec![
            (device(DeviceFamily::Rgb), ColourOperator),
            (device(DeviceFamily::Gray), InitialColour),
        ]
    );
    // Invisible text (mode 3) paints nothing; a form inherits its colour.
    let invisible = file(
        "/Contents 4 0 R /Resources << /XObject << /X 5 0 R >> >>",
        vec![
            O::S("", b"BT 3 Tr (a) Tj ET /X Do".to_vec()),
            O::S(
                "/Type /XObject /Subtype /Form /BBox [0 0 1 1]",
                b"0 0 1 1 re f".to_vec(),
            ),
        ],
    );
    assert_eq!(uses(&invisible), vec![]);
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

/// A JP2 file whose header has one `colr` box with an enumerated space.
fn jp2(enum_cs: u32) -> Vec<u8> {
    let boxed = |kind: &[u8; 4], contents: &[u8]| {
        let length = u32::try_from(contents.len() + 8).unwrap();
        [&length.to_be_bytes()[..], kind, contents].concat()
    };
    let mut colr = vec![1, 0, 0];
    colr.extend_from_slice(&enum_cs.to_be_bytes());
    let mut ihdr = vec![0; 8];
    ihdr.extend_from_slice(&[0, 4, 7, 7, 0, 0]);
    [
        vec![
            0, 0, 0, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
        ],
        boxed(
            b"jp2h",
            &[boxed(b"ihdr", &ihdr), boxed(b"colr", &colr)].concat(),
        ),
        boxed(b"jp2c", &[0xFF, 0x4F]),
    ]
    .concat()
}

#[test]
fn jpeg2000_cmyk_data_without_a_colour_space_is_device_cmyk() {
    let image = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /Filter /JPXDecode";
    let bytes = file(
        "/Contents 4 0 R /Resources << /XObject << /K 5 0 R /S 6 0 R /O 7 0 R >> >>",
        vec![
            O::S("", b"/K Do /S Do /O Do".to_vec()),
            // Enumerated CMYK (12): DeviceCMYK in effect (ISO 19005-3
            // §6.2.8.3).
            O::S(image, jp2(12)),
            // sRGB (16) is calibrated: no device use.
            O::S(image, jp2(16)),
            // A /ColorSpace overrides the data's space.
            O::S(&format!("{image} /ColorSpace /DeviceGray"), jp2(12)),
        ],
    );
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Cmyk), ColourSource::Image),
            (device(DeviceFamily::Gray), ColourSource::Image),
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

fn spots(bytes: &[u8]) -> Vec<SpotSpace> {
    let found: Facts<SpotColourFact> = collect(bytes, FactKind::SpotColours).spot_colours.unwrap();
    assert!(found.completeness.is_complete(), "{:?}", found.completeness);
    found
        .observations
        .into_iter()
        .map(|o| o.fact.space)
        .collect()
}

#[test]
fn devicen_spaces_report_colorants_and_their_descriptions() {
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << \
         /N1 [/DeviceN [/Cyan /Spot /None] /DeviceCMYK 5 0 R \
              << /Colorants << /Spot [/Separation /Spot /DeviceCMYK 5 0 R] >> \
                 /Process << /ColorSpace /DeviceCMYK /Components [/Cyan /Magenta] >> >>] \
         /N2 [/DeviceN [/Orange] /DeviceRGB 5 0 R] >> >>",
        vec![
            O::S("", b"/N1 cs /N2 cs /N1 CS".to_vec()),
            O::D("<< /FunctionType 2 /Domain [0 1] /N 1 >>"),
        ],
    );
    let found = spots(&bytes);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        found[0],
        SpotSpace::DeviceN {
            components: 3,
            colorants: vec![b"Cyan".to_vec(), b"Spot".to_vec(), b"None".to_vec()],
            described: vec![b"Spot".to_vec(), b"Cyan".to_vec(), b"Magenta".to_vec()],
        }
    );
    // The Colorants entry is a Separation space of its own.
    assert!(matches!(&found[1], SpotSpace::Separation { name, .. } if name == b"Spot"));
    assert_eq!(
        found[2],
        SpotSpace::DeviceN {
            components: 1,
            colorants: vec![b"Orange".to_vec()],
            described: vec![],
        }
    );
    // Spaces inside Colorants are not colour uses.
    assert_eq!(
        uses(&bytes),
        vec![
            (device(DeviceFamily::Cmyk), ColourSource::SelectedSpace),
            (device(DeviceFamily::Rgb), ColourSource::SelectedSpace),
        ]
    );
}

#[test]
fn separation_definitions_compare_as_objects() {
    // 5 (direct-like, indirect) and the inline dictionary are the same
    // function; 6 is a stream compared by its data; 7 differs.
    let bytes = file(
        "/Contents 4 0 R /Resources << /ColorSpace << \
         /A [/Separation /Spot /DeviceCMYK 5 0 R] \
         /B [/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1.0] /N 1 /X null >>] \
         /C [/Separation /Other 8 0 R 6 0 R] \
         /D [/Separation /Spot /DeviceCMYK 7 0 R] >> >>",
        vec![
            O::S("", b"/A cs /B cs /C cs /D cs".to_vec()),
            O::D("<< /FunctionType 2 /Domain [0 1] /N 1 >>"),
            O::S(
                "/FunctionType 4 /Domain [0 1] /Range [0 1]",
                b"{ }".to_vec(),
            ),
            O::D("<< /FunctionType 2 /Domain [0 1] /N 2 >>"),
            O::D("/DeviceGray"),
        ],
    );
    let found = spots(&bytes);
    assert_eq!(found.len(), 3, "{found:?}");
    let function = |n: &str| {
        ObjectShape::Dictionary(vec![
            (
                b"Domain".to_vec(),
                ObjectShape::Array(vec![
                    ObjectShape::Number("0".into()),
                    ObjectShape::Number("1".into()),
                ]),
            ),
            (b"FunctionType".to_vec(), ObjectShape::Number("2".into())),
            (b"N".to_vec(), ObjectShape::Number(n.into())),
        ])
    };
    let cmyk = Some(ObjectShape::Name(b"DeviceCMYK".to_vec()));
    assert_eq!(
        found[0],
        SpotSpace::Separation {
            name: b"Spot".to_vec(),
            alternate: cmyk.clone(),
            tint_transform: Some(function("1")),
        }
    );
    let SpotSpace::Separation {
        alternate,
        tint_transform,
        ..
    } = &found[1]
    else {
        panic!("{:?}", found[1]);
    };
    assert_eq!(alternate, &Some(ObjectShape::Name(b"DeviceGray".to_vec())));
    let Some(ObjectShape::Stream { dictionary, data }) = tint_transform else {
        panic!("{tint_transform:?}");
    };
    assert_eq!(data, b"{ }");
    assert!(dictionary.iter().all(|(key, _)| key != b"Length"));
    assert_eq!(
        found[2],
        SpotSpace::Separation {
            name: b"Spot".to_vec(),
            alternate: cmyk,
            tint_transform: Some(function("2")),
        }
    );
}
