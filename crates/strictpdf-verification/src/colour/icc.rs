//! ICC profile headers (ICC.1:2004-10 §7.2, §7.3): the fields PDF/A
//! checks, read after the header and tag table are shown to be well
//! formed. Tag contents are not interpreted.

use std::collections::HashSet;
use std::sync::Arc;

use strictpdf_core::{IncompleteReason, WorkBudget};
use strictpdf_document::{Decoded, Document, ResolvedObject};

const HEADER: usize = 128;
const TAG_ENTRY: usize = 12;

/// The header fields of an ICC profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IccHeader {
    /// Bytes 8..12: major version, minor/bug-fix version, two reserved.
    pub version: [u8; 4],
    /// Profile/device class, e.g. `prtr`, `mntr`, `scnr`.
    pub device_class: [u8; 4],
    /// Colour space of the data, e.g. `RGB `, `CMYK`, `GRAY`.
    pub colour_space: [u8; 4],
    /// Profile connection space (`XYZ ` or `Lab `).
    pub connection_space: [u8; 4],
}

fn field(bytes: &[u8], at: usize) -> [u8; 4] {
    let mut out = [0; 4];
    if let Some(slice) = bytes.get(at..at + 4) {
        out.copy_from_slice(slice);
    }
    out
}

fn number(bytes: &[u8], at: usize) -> usize {
    usize::try_from(u32::from_be_bytes(field(bytes, at))).unwrap_or(usize::MAX)
}

/// Reads the header of a decoded ICC profile. The declared size must
/// match the data, the signature must be `acsp`, reserved header bytes
/// zero, and every tag must lie inside the profile, as in 0.8.
pub fn read_header(bytes: &[u8]) -> Result<IccHeader, &'static str> {
    if bytes.len() < HEADER + 4 {
        return Err("ICC profile is shorter than its header and tag count");
    }
    let size = number(bytes, 0);
    if size != bytes.len() {
        return Err("ICC profile size does not match the stream data");
    }
    if !size.is_multiple_of(4) {
        return Err("ICC profile size is not a multiple of four");
    }
    if field(bytes, 36) != *b"acsp" {
        return Err("ICC profile signature is not acsp");
    }
    if bytes[100..HEADER].iter().any(|b| *b != 0) {
        return Err("ICC profile reserved header bytes are not zero");
    }
    if bytes[8] == 0 {
        return Err("ICC profile major version is zero");
    }
    let count = number(bytes, HEADER);
    let table_end = count
        .checked_mul(TAG_ENTRY)
        .and_then(|n| n.checked_add(HEADER + 4))
        .filter(|end| *end <= size)
        .ok_or("ICC tag table exceeds the profile")?;
    let mut seen = HashSet::with_capacity(count);
    for index in 0..count {
        let entry = HEADER + 4 + index * TAG_ENTRY;
        if !seen.insert(field(bytes, entry)) {
            return Err("ICC tag table lists a signature twice");
        }
        let offset = number(bytes, entry + 4);
        let length = number(bytes, entry + 8);
        let inside = offset.checked_add(length).is_some_and(|end| end <= size);
        if length == 0 || offset < table_end || !offset.is_multiple_of(4) || !inside {
            return Err("ICC tag lies outside the profile data");
        }
    }
    Ok(IccHeader {
        version: field(bytes, 8),
        device_class: field(bytes, 12),
        colour_space: field(bytes, 16),
        connection_space: field(bytes, 20),
    })
}

/// What reading a profile stream gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProfileRead {
    Header(IccHeader),
    /// The data cannot be decoded, or is shorter than an ICC header: no
    /// header field can be read (veraPDF's `ICCProfile` then has none).
    Unreadable(&'static str),
}

/// Reads a profile stream. A filter StrictPDF does not decode, or a
/// header that is present but malformed, is unknown.
pub(crate) fn read_profile(
    document: &Document<'_>,
    stream: &Arc<ResolvedObject>,
    budget: &mut WorkBudget,
) -> Result<ProfileRead, IncompleteReason> {
    let access = document
        .stream(stream, budget)
        .ok_or(IncompleteReason::Unsupported {
            feature: "ICC profile that is not a stream",
        })?;
    let data = match document.decode(&access, budget) {
        Decoded::Data(data) => data,
        Decoded::Incomplete(reason) => return Err(reason),
        Decoded::Invalid { detail, .. } => return Ok(ProfileRead::Unreadable(detail)),
        _ => {
            return Err(IncompleteReason::Unsupported {
                feature: "ICC profile filter StrictPDF does not decode",
            });
        }
    };
    if data.bytes.len() < HEADER {
        return Ok(ProfileRead::Unreadable(
            "ICC profile is shorter than its 128-byte header",
        ));
    }
    read_header(&data.bytes)
        .map(ProfileRead::Header)
        .map_err(|detail| IncompleteReason::Malformed {
            at: stream.origin.provenance(),
            detail,
        })
}

/// The ICC header of a profile stream. A profile that cannot be decoded
/// or whose header is malformed is unknown.
pub(crate) fn profile_header(
    document: &Document<'_>,
    stream: &Arc<ResolvedObject>,
    budget: &mut WorkBudget,
) -> Result<IccHeader, IncompleteReason> {
    match read_profile(document, stream, budget)? {
        ProfileRead::Header(header) => Ok(header),
        ProfileRead::Unreadable(detail) => Err(IncompleteReason::Malformed {
            at: stream.origin.provenance(),
            detail,
        }),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal well-formed profile with one 4-byte tag.
    pub(crate) fn profile(class: &[u8; 4], space: &[u8; 4], major: u8) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER + 4 + TAG_ENTRY + 4];
        let size = u32::try_from(bytes.len()).unwrap_or(0);
        bytes[0..4].copy_from_slice(&size.to_be_bytes());
        bytes[8] = major;
        bytes[12..16].copy_from_slice(class);
        bytes[16..20].copy_from_slice(space);
        bytes[20..24].copy_from_slice(b"XYZ ");
        bytes[36..40].copy_from_slice(b"acsp");
        bytes[HEADER..HEADER + 4].copy_from_slice(&1u32.to_be_bytes());
        let entry = HEADER + 4;
        bytes[entry..entry + 4].copy_from_slice(b"desc");
        let offset = u32::try_from(entry + TAG_ENTRY).unwrap_or(0);
        bytes[entry + 4..entry + 8].copy_from_slice(&offset.to_be_bytes());
        bytes[entry + 8..entry + 12].copy_from_slice(&4u32.to_be_bytes());
        bytes
    }

    #[test]
    fn header_fields_are_read() {
        let header = read_header(&profile(b"prtr", b"CMYK", 2)).unwrap();
        assert_eq!(header.device_class, *b"prtr");
        assert_eq!(header.colour_space, *b"CMYK");
        assert_eq!(header.version[0], 2);
    }

    #[test]
    fn malformed_profiles_are_rejected() {
        let good = profile(b"mntr", b"RGB ", 4);
        assert!(read_header(&good[..100]).is_err());
        let mut size = good.clone();
        size.push(0);
        assert!(read_header(&size).is_err());
        let mut signature = good.clone();
        signature[36] = b'x';
        assert!(read_header(&signature).is_err());
        let mut reserved = good.clone();
        reserved[110] = 1;
        assert!(read_header(&reserved).is_err());
        let mut tag = good.clone();
        tag[HEADER + 4 + 11] = 200;
        assert!(read_header(&tag).is_err());
        let mut count = good;
        count[HEADER + 3] = 200;
        assert!(read_header(&count).is_err());
    }
}
