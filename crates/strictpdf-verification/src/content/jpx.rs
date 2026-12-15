//! The JP2 header of JPEG 2000 image data (ISO/IEC 15444-1 Annex I), read
//! as veraPDF's `JPEG2000.fromStream` reads it: the signature box, then
//! the `ihdr`, `bpcc` and `colr` boxes of the `jp2h` super box. The
//! codestream itself is not read.

use crate::colour::icc::{IccHeader, read_header};

/// What the JP2 header says. Fields keep veraPDF's defaults when a box is
/// missing or the header ends early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JpxHeader {
    /// `NC` of `ihdr` (0 without one).
    pub colour_channels: i64,
    /// `colr` boxes read.
    pub colour_space_specs: i64,
    /// `colr` boxes with `APPROX` 1.
    pub approximate_specs: i64,
    /// `METH` of the first `colr` box with `APPROX` 1, or of the only
    /// `colr` box when none has it (0 otherwise).
    pub colr_method: i64,
    /// `EnumCS` of that box, when its method is 1.
    pub colr_enum_cs: Option<i64>,
    /// The header of the ICC profile in that box, when its method is 2
    /// or 3 (restricted or any ICC); `Err` when the profile is malformed
    /// or cut short. Not part of veraPDF's model: ISO 19005-3 §6.2.8.3
    /// wants such a profile to meet ISO 32000-1 §8.6.5.5.
    pub colr_icc: Option<Result<IccHeader, &'static str>>,
    /// `BPC` of `ihdr` read as a signed byte, plus one (0 without one).
    pub bit_depth: i64,
    /// A `bpcc` box is present.
    pub bpcc_box: bool,
}

const SIGNATURE: [u8; 12] = [
    0x00, 0x00, 0x00, 0x0C, 0x6A, 0x50, 0x20, 0x20, 0x0D, 0x0A, 0x87, 0x0A,
];

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(bytes)
    }

    fn skip(&mut self, n: u64) {
        let n = usize::try_from(n).unwrap_or(usize::MAX);
        self.at = self.at.saturating_add(n).min(self.data.len());
    }

    fn number(&mut self, n: usize) -> Option<u64> {
        Some(
            self.take(n)?
                .iter()
                .fold(0u64, |v, &b| (v << 8) | u64::from(b)),
        )
    }

    /// A box header: its length (0 = to the end) and type, and the bytes
    /// the header used.
    fn box_header(&mut self) -> Option<(u64, [u8; 4], u64)> {
        let length = self.number(4)?;
        let kind: [u8; 4] = self.take(4)?.try_into().ok()?;
        if length == 1 {
            return Some((self.number(8)?, kind, 16));
        }
        Some((length, kind, 8))
    }
}

/// Reads the header; data without the JP2 signature gives the defaults.
pub fn read(data: &[u8]) -> JpxHeader {
    let mut header = JpxHeader {
        colour_channels: 0,
        colour_space_specs: 0,
        approximate_specs: 0,
        colr_method: 0,
        colr_enum_cs: None,
        colr_icc: None,
        bit_depth: 0,
        bpcc_box: false,
    };
    let mut reader = Reader { data, at: 0 };
    if reader.take(12) != Some(SIGNATURE.as_slice()) {
        return header;
    }
    // Find the jp2h super box.
    let left = loop {
        let Some((length, kind, used)) = reader.box_header() else {
            return header;
        };
        if &kind == b"jp2h" {
            if length == 0 {
                break 0;
            }
            match length.checked_sub(used) {
                Some(left) if left > 0 => break left,
                _ => return header,
            }
        }
        match length.checked_sub(used) {
            Some(left) if length != 0 => reader.skip(left),
            _ => return header,
        }
    };
    parse_header(&mut reader, left, &mut header);
    header
}

/// One `colr` box as read.
struct Colr {
    method: i64,
    approximate: bool,
    enum_cs: Option<i64>,
    icc: Option<Result<IccHeader, &'static str>>,
}

fn parse_header(reader: &mut Reader<'_>, left: u64, header: &mut JpxHeader) {
    let to_end = left == 0;
    let mut left = left;
    let mut specs: Vec<Colr> = Vec::new();
    // Ends early on any short read; what was read so far stands.
    let _ = (|| -> Option<()> {
        loop {
            let (length, kind, used) = reader.box_header()?;
            if !to_end && (length == 0 || length > left) {
                return None;
            }
            let in_box = length.saturating_sub(used);
            match &kind {
                b"ihdr" => {
                    if in_box != 14 && length != 0 {
                        return None;
                    }
                    reader.skip(8);
                    header.colour_channels = i64::try_from(reader.number(2)?).ok()?;
                    let bpc = reader.take(1)?[0];
                    header.bit_depth = i64::from(i8::from_ne_bytes([bpc])) + 1;
                    reader.skip(3);
                }
                b"bpcc" => {
                    header.bpcc_box = true;
                    reader.skip(in_box);
                }
                b"colr" => {
                    if in_box < 3 {
                        return None;
                    }
                    let method = i64::try_from(reader.number(1)?).ok()?;
                    reader.skip(1);
                    let approximate = reader.number(1)? == 1;
                    // The box counts once its method and approximation
                    // are read, as in veraPDF.
                    specs.push(Colr {
                        method,
                        approximate,
                        enum_cs: None,
                        icc: None,
                    });
                    let mut read = 3;
                    if method == 1 {
                        if in_box < 7 {
                            return None;
                        }
                        let value = i64::try_from(reader.number(4)?).ok()?;
                        if let Some(last) = specs.last_mut() {
                            last.enum_cs = Some(value);
                        }
                        read += 4;
                    } else if method == 2 || method == 3 {
                        // The rest of the box is the profile.
                        let size = usize::try_from(in_box - 3).unwrap_or(usize::MAX);
                        let icc = match reader.take(size) {
                            Some(profile) => read_header(profile),
                            None => Err("the ICC profile in the colr box is cut short"),
                        };
                        if let Some(last) = specs.last_mut() {
                            last.icc = Some(icc);
                        }
                        read += in_box - 3;
                    }
                    reader.skip(in_box.saturating_sub(read));
                }
                _ => reader.skip(in_box),
            }
            left = left.saturating_sub(length);
            if (to_end && length == 0) || (!to_end && left == 0) {
                return None;
            }
        }
    })();
    header.colour_space_specs = i64::try_from(specs.len()).unwrap_or(i64::MAX);
    header.approximate_specs =
        i64::try_from(specs.iter().filter(|c| c.approximate).count()).unwrap_or(i64::MAX);
    let chosen = if header.approximate_specs > 0 {
        specs.iter().find(|c| c.approximate)
    } else if specs.len() == 1 {
        specs.first()
    } else {
        None
    };
    if let Some(colr) = chosen {
        header.colr_method = colr.method;
        header.colr_enum_cs = colr.enum_cs;
        header.colr_icc = colr.icc;
    }
}

#[cfg(test)]
mod tests {
    use super::{JpxHeader, SIGNATURE, read};

    fn boxed(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
        let length = u32::try_from(contents.len() + 8).unwrap_or(0);
        [&length.to_be_bytes()[..], kind, contents].concat()
    }

    fn ihdr(channels: u16, bpc: u8) -> Vec<u8> {
        let mut contents = vec![0; 8];
        contents.extend_from_slice(&channels.to_be_bytes());
        contents.extend_from_slice(&[bpc, 7, 0, 0]);
        boxed(b"ihdr", &contents)
    }

    fn colr(method: u8, approx: u8, enum_cs: u32) -> Vec<u8> {
        let mut contents = vec![method, 0, approx];
        if method == 1 {
            contents.extend_from_slice(&enum_cs.to_be_bytes());
        } else {
            contents.extend_from_slice(&[0; 4]);
        }
        boxed(b"colr", &contents)
    }

    fn jp2(header: &[Vec<u8>]) -> Vec<u8> {
        [
            SIGNATURE.to_vec(),
            boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
            boxed(b"jp2h", &header.concat()),
            boxed(b"jp2c", &[0xFF, 0x4F]),
        ]
        .concat()
    }

    #[test]
    fn reads_the_header_boxes() {
        let header = read(&jp2(&[ihdr(3, 7), colr(1, 0, 16)]));
        assert_eq!(
            header,
            JpxHeader {
                colour_channels: 3,
                colour_space_specs: 1,
                approximate_specs: 0,
                colr_method: 1,
                colr_enum_cs: Some(16),
                colr_icc: None,
                bit_depth: 8,
                bpcc_box: false,
            }
        );
        // Two specs: the one with APPROX 1 is chosen.
        let header = read(&jp2(&[
            ihdr(4, 0xFF),
            boxed(b"bpcc", &[7, 7, 7, 7]),
            colr(2, 0, 0),
            colr(1, 1, 19),
        ]));
        assert_eq!(header.colour_space_specs, 2);
        assert_eq!(header.approximate_specs, 1);
        assert_eq!((header.colr_method, header.colr_enum_cs), (1, Some(19)));
        assert_eq!(header.bit_depth, 0);
        assert!(header.bpcc_box);
        // Two specs without APPROX: no method is chosen.
        let header = read(&jp2(&[ihdr(1, 0), colr(1, 0, 17), colr(2, 0, 0)]));
        assert_eq!((header.colr_method, header.colr_enum_cs), (0, None));
    }

    #[test]
    fn reads_the_icc_profile_of_the_chosen_spec() {
        let profile = crate::colour::icc::tests::profile(b"scnr", b"RGB ", 4);
        let mut contents = vec![2, 0, 1];
        contents.extend_from_slice(&profile);
        let header = read(&jp2(&[ihdr(3, 7), boxed(b"colr", &contents)]));
        assert_eq!(header.colr_method, 2);
        let icc = header.colr_icc.unwrap().unwrap();
        assert_eq!((icc.device_class, icc.colour_space), (*b"scnr", *b"RGB "));
        // Four zero bytes are no profile.
        let header = read(&jp2(&[ihdr(3, 7), colr(3, 0, 0)]));
        assert!(matches!(header.colr_icc, Some(Err(_))));
        // An enumerated space has none.
        let header = read(&jp2(&[ihdr(3, 7), colr(1, 0, 16)]));
        assert_eq!(header.colr_icc, None);
    }

    #[test]
    fn data_without_the_signature_gives_defaults() {
        let header = read(&[0xFF, 0x4F, 0xFF, 0x51]);
        assert_eq!(header.colour_channels, 0);
        assert_eq!(header.bit_depth, 0);
        assert_eq!(header.colour_space_specs, 0);
    }
}
