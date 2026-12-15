//! `DCTDecode` (ISO 32000-1 §7.4.8): JPEG data. StrictPDF does not decode
//! the image; it only needs to know where JPEG data ends when nothing else
//! says so, as for inline images (ISO 32000-1 §8.9.7).

use crate::DecodeError;

const INVALID: fn(&'static str) -> DecodeError = DecodeError::InvalidData;

/// Finds where the JPEG data at the start of `data` ends: the input bytes up
/// to and including the end-of-image marker (ITU-T T.81 Annex B). Follows the
/// marker segments by their lengths and scans entropy-coded data for the
/// next marker, so an `FF D9` inside a segment or stuffed data does not end
/// it. Also returns the bytes read, also on failure.
pub fn data_end(data: &[u8]) -> (Result<usize, DecodeError>, usize) {
    if !data.starts_with(&[0xFF, 0xD8]) {
        return (Err(INVALID("JPEG data does not start with SOI")), 0);
    }
    let mut at = 2usize;
    loop {
        // A marker, perhaps after fill bytes.
        if data.get(at) != Some(&0xFF) {
            let error = INVALID("JPEG marker expected");
            return (Err(error), at.min(data.len()));
        }
        while data.get(at) == Some(&0xFF) {
            at += 1;
        }
        let Some(&marker) = data.get(at) else {
            return (Err(INVALID("JPEG data has no EOI marker")), data.len());
        };
        at += 1;
        match marker {
            0xD9 => return (Ok(at), at),
            0x01 | 0xD0..=0xD7 => continue,
            0x00 | 0xD8 => return (Err(INVALID("JPEG marker is invalid here")), at),
            _ => {}
        }
        let Some(&[high, low]) = data.get(at..at + 2) else {
            return (Err(INVALID("JPEG segment is cut short")), data.len());
        };
        let length = usize::from(u16::from_be_bytes([high, low]));
        if length < 2 {
            return (Err(INVALID("JPEG segment length below 2")), at + 2);
        }
        at += length;
        if at > data.len() {
            return (Err(INVALID("JPEG segment is cut short")), data.len());
        }
        if marker == 0xDA {
            match entropy_coded_end(data, at) {
                Some(marker_at) => at = marker_at,
                None => return (Err(INVALID("JPEG data has no EOI marker")), data.len()),
            }
        }
    }
}

/// The offset of the `FF` that starts the next marker after entropy-coded
/// data starting at `from`: not a stuffed `FF 00`, a restart marker or a
/// fill byte.
fn entropy_coded_end(data: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        at += data.get(at..)?.iter().position(|b| *b == 0xFF)?;
        let mut next = at + 1;
        while data.get(next) == Some(&0xFF) {
            next += 1;
        }
        match *data.get(next)? {
            0x00 | 0xD0..=0xD7 => at = next + 1,
            _ => return Some(at),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SOI, a segment holding FF D9, SOS with stuffed and restart bytes, EOI.
    fn jpeg() -> Vec<u8> {
        let mut data = vec![0xFF, 0xD8];
        data.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x06, 0xFF, 0xD9, 0x00, 0x00]);
        data.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x03, 0x01]);
        data.extend_from_slice(&[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0xFF, 0x00]);
        data.extend_from_slice(&[0xFF, 0xFF, 0xD9]);
        data
    }

    #[test]
    fn finds_the_end_of_image_marker() {
        let mut data = jpeg();
        let length = data.len();
        assert_eq!(data_end(&data), (Ok(length), length));
        data.extend_from_slice(b"\nEI Q\xFF\xD9");
        assert_eq!(data_end(&data).0, Ok(length));
    }

    #[test]
    fn corpus_inline_image_prefix() {
        // A JPEG with a second scan after a DHT segment.
        let mut data = jpeg();
        data.truncate(data.len() - 3);
        data.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x03, 0x00]);
        data.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xAB, 0xFF, 0xD9]);
        assert_eq!(data_end(&data).0, Ok(data.len()));
    }

    #[test]
    fn rejects_malformed_data() {
        let data = jpeg();
        for bad in [
            &data[..data.len() - 1],
            &data[..3],
            &data[1..],
            &[0xFF, 0xD8, 0x12][..],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x01][..],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x09, 0x00][..],
            &[0xFF, 0xD8, 0xFF, 0xD8][..],
        ] {
            assert!(
                matches!(data_end(bad).0, Err(DecodeError::InvalidData(_))),
                "{bad:?}"
            );
        }
    }
}
