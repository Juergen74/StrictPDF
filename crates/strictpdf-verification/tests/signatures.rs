//! Permissions and signature dictionaries of signature fields.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::collect;
use strictpdf_verification::{ExpectedByteRange, FactKind, PkcsData};
use test_pdf::{E, Pdf, zero};

fn tlv(tag: u8, contents: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let length = u16::try_from(contents.len()).unwrap();
    if length < 0x80 {
        out.push(u8::try_from(length).unwrap());
    } else {
        out.push(0x82);
        out.extend_from_slice(&length.to_be_bytes());
    }
    out.extend_from_slice(contents);
    out
}

/// SignedData with one certificate and `signers` signer infos.
fn pkcs(signers: usize) -> Vec<u8> {
    let certificate = tlv(
        0x30,
        &[tlv(0x30, &[]), tlv(0x30, &[]), tlv(0x03, &[0])].concat(),
    );
    let fields = [
        tlv(0x02, &[1]),
        tlv(0x31, &[]),
        tlv(
            0x30,
            &tlv(
                0x06,
                &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01],
            ),
        ),
        tlv(0xA0, &certificate),
        tlv(0x31, &vec![tlv(0x30, &tlv(0x02, &[1])); signers].concat()),
    ]
    .concat();
    let oid = tlv(
        0x06,
        &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02],
    );
    tlv(0x30, &[oid, tlv(0xA0, &tlv(0x30, &fields))].concat())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

const PLACEHOLDER: &str = "[0000000000 0000000000 0000000000 0000000000]";

/// A signed file: field 4 (type inherited from its parent) holds
/// signature 6. `/ByteRange` is patched to `range(start, end, length)`.
fn signed(
    perms: &str,
    signers: usize,
    trailing: &[u8],
    range: impl Fn(usize, usize, usize) -> [usize; 4],
) -> (Vec<u8>, [usize; 4]) {
    let mut pdf = Pdf::new();
    let contents = format!("<{}0000>", hex(&pkcs(signers)));
    let entries = vec![
        zero(),
        (
            1,
            E::Used(pdf.obj(
                1,
                &format!(
                    "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> {perms} >>"
                ),
            )),
        ),
        (
            2,
            E::Used(pdf.obj(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
        ),
        (
            3,
            E::Used(pdf.obj(3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] >>")),
        ),
        (
            4,
            E::Used(pdf.obj(4, "<< /FT /Sig /T (parent) /Kids [5 0 R] >>")),
        ),
        (
            5,
            E::Used(pdf.obj(5, "<< /T (kid) /Parent 4 0 R /V 6 0 R >>")),
        ),
        (
            6,
            E::Used(pdf.obj(
                6,
                &format!(
                    "<< /Type /Sig /ByteRange {PLACEHOLDER} /Contents {contents} \
                     /Reference [<< /TransformMethod /DocMDP /DigestMethod /MD5 >> 7 0 R] >>"
                ),
            )),
        ),
        (7, E::Used(pdf.obj(7, "<< /TransformMethod /FieldMDP >>"))),
    ];
    pdf.classic(&entries, "/Size 8 /Root 1 0 R");
    let mut bytes = pdf.bytes;
    bytes.extend_from_slice(trailing);
    let find = |needle: &[u8]| {
        bytes
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap()
    };
    let start = find(b"/Contents <") + "/Contents ".len();
    let end = start + contents.len();
    let declared = range(start, end, bytes.len());
    let spelled = format!(
        "[{:010} {:010} {:010} {:010}]",
        declared[0], declared[1], declared[2], declared[3]
    );
    let at = find(PLACEHOLDER.as_bytes());
    bytes[at..at + PLACEHOLDER.len()].copy_from_slice(spelled.as_bytes());
    let length = bytes.len();
    (bytes, [0, start, end, length - end])
}

#[test]
fn signature_fields_give_their_signatures() {
    let (bytes, expected) = signed(
        "/Perms << /DocMDP 7 0 R /UR3 7 0 R >>",
        1,
        b"",
        |s, e, l| [0, s, e, l - e],
    );
    let perms = collect(&bytes, FactKind::Permissions).permissions.unwrap();
    let set = collect(&bytes, FactKind::Signatures);
    assert!(perms.completeness.is_complete(), "{:?}", perms.completeness);
    assert_eq!(
        perms.observations[0].fact.keys,
        vec![b"DocMDP".to_vec(), b"UR3".to_vec()]
    );
    let signatures = set.signatures.unwrap();
    assert!(
        signatures.completeness.is_complete(),
        "{:?}",
        signatures.completeness
    );
    assert_eq!(signatures.observations.len(), 1);
    let fact = &signatures.observations[0].fact;
    assert_eq!(fact.object.map(|o| o.num), Some(6));
    let wide = |n: usize| i64::try_from(n).unwrap();
    assert_eq!(fact.byte_range, Some(expected.map(wide)));
    let ExpectedByteRange::Located {
        range,
        end_of_line,
        at_file_end,
    } = &fact.expected
    else {
        panic!("{:?}", fact.expected);
    };
    assert_eq!(*range, expected.map(|n| u64::try_from(n).unwrap()));
    assert_eq!((*end_of_line, *at_file_end), (1, true));
    assert_eq!(
        fact.contents,
        Some(PkcsData::Parsed {
            signer_infos: 1,
            certificates: 1,
            unsigned_revocation: false,
        })
    );
    assert_eq!(fact.references.len(), 2);
    assert!(fact.references[0].iter().any(|k| k == b"DigestMethod"));
}

#[test]
fn bytes_after_the_signed_revision_are_not_covered() {
    let (bytes, expected) = signed("", 2, b"\n  \n\n", |s, e, l| [0, s, e, l - e]);
    let set = collect(&bytes, FactKind::Signatures);
    let signatures = set.signatures.unwrap();
    let fact = &signatures.observations[0].fact;
    let ExpectedByteRange::Located {
        range, at_file_end, ..
    } = &fact.expected
    else {
        panic!("{:?}", fact.expected);
    };
    // The revision ends at its %%EOF and line feed, before the blank lines.
    assert_eq!(range[3], u64::try_from(expected[3] - 5).unwrap());
    assert!(!at_file_end);
    assert!(matches!(
        fact.contents,
        Some(PkcsData::Parsed {
            signer_infos: 2,
            ..
        })
    ));
}
