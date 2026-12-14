//! A minimal DER (and BER indefinite-length) reader for the PKCS #7 data of
//! a signature's `/Contents` (RFC 2315): how many signer infos and
//! certificates the SignedData holds. Nothing is verified.

/// What the PKCS #7 data holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PkcsData {
    /// A ContentInfo. For content other than SignedData both counts are 0.
    Parsed {
        signer_infos: usize,
        /// X.509 certificates in `certificates`, each a well-formed
        /// `Certificate` sequence.
        certificates: usize,
    },
    /// Not a ContentInfo, or a SignedData that does not parse (a
    /// certificate that is not a well-formed X.509 sequence included).
    Unreadable,
}

/// The DER encoding of the signedData OID 1.2.840.113549.1.7.2.
const SIGNED_DATA: [u8; 9] = [0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];
/// Nesting followed at most.
const DEPTH: usize = 64;

/// One element: its tag byte and its contents. A constructed element
/// with indefinite length has contents up to its end-of-contents octets.
#[derive(Debug, Clone, Copy)]
struct Element<'a> {
    tag: u8,
    contents: &'a [u8],
}

impl Element<'_> {
    fn constructed(&self) -> bool {
        self.tag & 0x20 != 0
    }
}

/// Reads one element at the start of `input`; returns it and the bytes
/// after it.
fn element(input: &[u8], depth: usize) -> Option<(Element<'_>, &[u8])> {
    if depth > DEPTH {
        return None;
    }
    let (&tag, rest) = input.split_first()?;
    // Multi-byte tag numbers are not used by PKCS #7.
    if tag & 0x1F == 0x1F {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    if first == 0x80 {
        // Indefinite length: constructed only, ends with 00 00.
        if tag & 0x20 == 0 {
            return None;
        }
        let mut cursor = rest;
        loop {
            if cursor.starts_with(&[0, 0]) {
                let used = rest.len() - cursor.len();
                return Some((
                    Element {
                        tag,
                        contents: &rest[..used],
                    },
                    &cursor[2..],
                ));
            }
            let (_, after) = element(cursor, depth + 1)?;
            cursor = after;
        }
    }
    let length = if first < 0x80 {
        usize::from(first)
    } else {
        let count = usize::from(first & 0x7F);
        if count > 4 || rest.len() < count {
            return None;
        }
        let (bytes, _) = rest.split_at(count);
        let length = bytes.iter().fold(0usize, |n, &b| (n << 8) | usize::from(b));
        return finish(tag, &rest[count..], length);
    };
    finish(tag, rest, length)
}

fn finish(tag: u8, rest: &[u8], length: usize) -> Option<(Element<'_>, &[u8])> {
    if rest.len() < length {
        return None;
    }
    let (contents, after) = rest.split_at(length);
    Some((Element { tag, contents }, after))
}

/// The elements of a constructed element's contents.
fn children(contents: &[u8], depth: usize) -> Option<Vec<Element<'_>>> {
    let mut out = Vec::new();
    let mut cursor = contents;
    while !cursor.is_empty() {
        let (child, after) = element(cursor, depth + 1)?;
        out.push(child);
        cursor = after;
    }
    Some(out)
}

/// Reads the PKCS #7 data. Bytes after the ContentInfo (the zero padding
/// of a `/Contents` placeholder) are ignored.
pub fn read(data: &[u8]) -> PkcsData {
    parse(data).unwrap_or(PkcsData::Unreadable)
}

fn parse(data: &[u8]) -> Option<PkcsData> {
    let (info, _) = element(data, 0)?;
    if info.tag != 0x30 {
        return None;
    }
    let parts = children(info.contents, 1)?;
    let oid = parts.first().filter(|e| e.tag == 0x06)?;
    if oid.contents != SIGNED_DATA {
        return Some(PkcsData::Parsed {
            signer_infos: 0,
            certificates: 0,
        });
    }
    let explicit = parts.get(1).filter(|e| e.tag == 0xA0)?;
    let inner = children(explicit.contents, 2)?;
    let signed = inner.first().filter(|e| e.tag == 0x30)?;
    let fields = children(signed.contents, 3)?;
    // version, digestAlgorithms, contentInfo, [0] certificates, [1] crls,
    // signerInfos.
    let mut fields = fields.into_iter();
    fields.next().filter(|e| e.tag == 0x02)?;
    fields.next().filter(|e| e.tag == 0x31)?;
    fields.next().filter(|e| e.tag == 0x30)?;
    let mut next = fields.next()?;
    let mut certificates = 0;
    if next.tag == 0xA0 {
        for certificate in children(next.contents, 4)? {
            if !is_certificate(certificate) {
                return None;
            }
            certificates += 1;
        }
        next = fields.next()?;
    }
    if next.tag == 0xA1 {
        next = fields.next()?;
    }
    if next.tag != 0x31 || fields.next().is_some() {
        return None;
    }
    let signer_infos = children(next.contents, 4)?;
    if signer_infos
        .iter()
        .any(|s| s.tag != 0x30 || !s.constructed())
    {
        return None;
    }
    Some(PkcsData::Parsed {
        signer_infos: signer_infos.len(),
        certificates,
    })
}

/// `Certificate ::= SEQUENCE { tbsCertificate SEQUENCE,
/// signatureAlgorithm SEQUENCE, signatureValue BIT STRING }`.
fn is_certificate(element: Element<'_>) -> bool {
    if element.tag != 0x30 {
        return false;
    }
    let Some(parts) = children(element.contents, 5) else {
        return false;
    };
    matches!(
        parts.as_slice(),
        [tbs, algorithm, value] if tbs.tag == 0x30 && algorithm.tag == 0x30 && value.tag == 0x03
    )
}

#[cfg(test)]
mod tests {
    use super::{PkcsData, read};

    fn tlv(tag: u8, contents: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if contents.len() < 0x80 {
            out.push(u8::try_from(contents.len()).unwrap_or(0));
        } else {
            let length = u16::try_from(contents.len()).unwrap_or(0);
            out.push(0x82);
            out.extend_from_slice(&length.to_be_bytes());
        }
        out.extend_from_slice(contents);
        out
    }

    fn certificate() -> Vec<u8> {
        let parts = [tlv(0x30, &[]), tlv(0x30, &[]), tlv(0x03, &[0])].concat();
        tlv(0x30, &parts)
    }

    /// A ContentInfo with SignedData holding `certificates` and `signers`.
    pub(crate) fn signed_data(certificates: &[Vec<u8>], signers: usize) -> Vec<u8> {
        let mut fields = vec![
            tlv(0x02, &[1]),
            tlv(0x31, &[]),
            tlv(
                0x30,
                &tlv(
                    0x06,
                    &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01],
                ),
            ),
        ];
        if !certificates.is_empty() {
            fields.push(tlv(0xA0, &certificates.concat()));
        }
        let signer = tlv(0x30, &tlv(0x02, &[1]));
        fields.push(tlv(0x31, &vec![signer; signers].concat()));
        let signed = tlv(0x30, &fields.concat());
        let oid = tlv(
            0x06,
            &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02],
        );
        tlv(0x30, &[oid, tlv(0xA0, &signed)].concat())
    }

    #[test]
    fn counts_signers_and_certificates() {
        let mut data = signed_data(&[certificate(), certificate()], 1);
        data.extend_from_slice(&[0; 64]);
        assert_eq!(
            read(&data),
            PkcsData::Parsed {
                signer_infos: 1,
                certificates: 2
            }
        );
        assert_eq!(
            read(&signed_data(&[], 2)),
            PkcsData::Parsed {
                signer_infos: 2,
                certificates: 0
            }
        );
    }

    #[test]
    fn malformed_data_is_unreadable() {
        assert_eq!(read(&[]), PkcsData::Unreadable);
        assert_eq!(read(&[0; 32]), PkcsData::Unreadable);
        let mut data = signed_data(&[certificate()], 1);
        data.truncate(data.len() - 3);
        assert_eq!(read(&data), PkcsData::Unreadable);
        // A certificate that is not a Certificate sequence.
        let bad = tlv(0x30, &tlv(0x02, &[1]));
        assert_eq!(read(&signed_data(&[bad], 1)), PkcsData::Unreadable);
    }

    #[test]
    fn indefinite_lengths_are_read() {
        let definite = signed_data(&[certificate()], 1);
        // Re-encode the outer ContentInfo with indefinite length.
        let mut data = vec![0x30, 0x80];
        data.extend_from_slice(&definite[2..]);
        data.extend_from_slice(&[0, 0]);
        assert_eq!(
            read(&data),
            PkcsData::Parsed {
                signer_infos: 1,
                certificates: 1
            }
        );
    }
}
