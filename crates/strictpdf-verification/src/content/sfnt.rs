//! A minimal reader of TrueType and OpenType ("sfnt") font programs
//! (Apple TrueType Reference Manual, ISO/IEC 14496-22): the table
//! directory, `cmap` subtables, `head` unitsPerEm, `hmtx` advances and
//! `post` glyph names, with the requirements veraPDF's TrueType parser
//! has (an `hhea` and an `hmtx` table). Tables are read as far as their
//! data goes; only what veraPDF rejects makes the program unreadable.

use std::collections::BTreeMap;

use super::encodings::MAC_GLYPH_NAMES;
use super::fonts::{CmapSubtable, SfntFacts};

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// The facts of an sfnt program, or why it cannot be read.
pub(crate) fn read(data: &[u8]) -> Result<SfntFacts, &'static str> {
    let version = u32_at(data, 0).ok_or("shorter than the sfnt header")?;
    let tables = u16_at(data, 4).ok_or("shorter than the sfnt header")?;
    let mut found: Vec<([u8; 4], usize, usize)> = Vec::new();
    for i in 0..usize::from(tables) {
        let record = 12 + i * 16;
        let tag = data
            .get(record..record + 4)
            .ok_or("the table directory is truncated")?;
        let offset = u32_at(data, record + 8).ok_or("the table directory is truncated")?;
        let length = u32_at(data, record + 12).ok_or("the table directory is truncated")?;
        let tag = [tag[0], tag[1], tag[2], tag[3]];
        let offset = usize::try_from(offset).map_err(|_| "a table offset is too large")?;
        let length = usize::try_from(length).map_err(|_| "a table length is too large")?;
        found.push((tag, offset, length));
    }
    let table = |tag: &[u8; 4]| {
        found
            .iter()
            .find(|(t, _, _)| t == tag)
            .map(|&(_, o, l)| (o, l))
    };
    let cff = version == u32::from_be_bytes(*b"OTTO") || table(b"CFF ").is_some();
    // veraPDF reads TrueType and CIDFontType2 programs with its TrueType
    // parser, CFF outlines or not, and that needs hhea and hmtx.
    let (hhea, _) = table(b"hhea").ok_or("no hhea table")?;
    // numberOfHMetrics, the last field of hhea.
    let h_metrics = u16_at(data, hhea + 34).ok_or("the hhea table is truncated")?;
    let (hmtx, _) = table(b"hmtx").ok_or("no hmtx table")?;
    let advances = (0..usize::from(h_metrics))
        .map_while(|i| u16_at(data, hmtx + 4 * i))
        .collect();
    let mut cmaps = Vec::new();
    let mut subtables = Vec::new();
    if let Some((cmap, _)) = table(b"cmap") {
        let count = u16_at(data, cmap + 2).ok_or("the cmap table is truncated")?;
        for i in 0..usize::from(count) {
            let record = cmap + 4 + i * 8;
            let platform = u16_at(data, record).ok_or("the cmap table is truncated")?;
            let encoding = u16_at(data, record + 2).ok_or("the cmap table is truncated")?;
            cmaps.push((platform, encoding));
            let offset = u32_at(data, record + 4)
                .and_then(|o| usize::try_from(o).ok())
                .and_then(|o| cmap.checked_add(o));
            subtables.push(subtable(data, platform, encoding, offset));
        }
    }
    let num_glyphs = table(b"maxp").and_then(|(maxp, _)| u16_at(data, maxp + 4));
    let units_per_em = table(b"head")
        .and_then(|(head, _)| u16_at(data, head + 18))
        .unwrap_or(2048);
    let post_names = match table(b"post") {
        Some((offset, length)) => post(data, offset, length, num_glyphs.unwrap_or(h_metrics))?,
        None => None,
    };
    Ok(SfntFacts {
        cff,
        cmaps,
        num_glyphs,
        h_metrics,
        units_per_em,
        advances,
        subtables,
        post_names,
    })
}

/// Builds a subtable's mapping as veraPDF does: later entries replace
/// earlier ones, and the first code put is the sample code.
#[derive(Default)]
struct Mapping {
    mapping: BTreeMap<u32, u16>,
    sample: Option<u32>,
}

impl Mapping {
    fn put(&mut self, code: u32, gid: u16) {
        self.sample.get_or_insert(code);
        self.mapping.insert(code, gid);
    }
}

/// A subtable in format 0, 4 or 6, read as far as its data goes.
fn subtable(data: &[u8], platform: u16, encoding: u16, offset: Option<usize>) -> CmapSubtable {
    let mut out = Mapping::default();
    if let Some(at) = offset {
        match u16_at(data, at) {
            Some(0) => {
                for code in 0..256u32 {
                    let Some(&gid) = data.get(at + 6 + code as usize) else {
                        break;
                    };
                    out.put(code, u16::from(gid));
                }
            }
            Some(4) => segment_mapping(data, at, &mut out),
            Some(6) => {
                if let (Some(first), Some(count)) = (u16_at(data, at + 6), u16_at(data, at + 8)) {
                    for i in 0..usize::from(count) {
                        let Some(gid) = u16_at(data, at + 10 + 2 * i) else {
                            break;
                        };
                        out.put(u32::from(first) + i as u32, gid);
                    }
                }
            }
            _ => {}
        }
    }
    CmapSubtable {
        platform,
        encoding,
        mapping: out.mapping,
        sample: out.sample,
    }
}

/// Format 4. A segment with an idRangeOffset reads its GIDs from the
/// glyph array, unless it starts or ends at 0xFFFF; one without adds
/// idDelta, 0xFFFF included.
fn segment_mapping(data: &[u8], at: usize, out: &mut Mapping) {
    let Some(seg_count) = u16_at(data, at + 6).map(|n| usize::from(n / 2)) else {
        return;
    };
    let ends = at + 14;
    let starts = ends + 2 * seg_count + 2;
    let deltas = starts + 2 * seg_count;
    let range_offsets = deltas + 2 * seg_count;
    for i in 0..seg_count {
        let (Some(end), Some(start), Some(delta), Some(range_offset)) = (
            u16_at(data, ends + 2 * i),
            u16_at(data, starts + 2 * i),
            u16_at(data, deltas + 2 * i),
            u16_at(data, range_offsets + 2 * i),
        ) else {
            return;
        };
        let (start, end) = (u32::from(start), u32::from(end));
        if range_offset == 0 {
            for code in start..=end {
                // (idDelta + code) mod 65536.
                let gid = (u32::from(delta) + code) % 65536;
                out.put(code, u16::try_from(gid).unwrap_or(0));
            }
        } else if start != 0xFFFF && end != 0xFFFF {
            let address = range_offsets + 2 * i + usize::from(range_offset);
            for code in start..=end {
                let Some(gid) = u16_at(data, address + 2 * (code - start) as usize) else {
                    break;
                };
                let gid = if gid == 0 {
                    0
                } else {
                    (u32::from(gid) + u32::from(delta)) % 65536
                };
                out.put(code, u16::try_from(gid).unwrap_or(0));
            }
        }
    }
}

/// The glyph names of a `post` table in format 2 or 2.5, as veraPDF reads
/// them. A format 2.5 offset that leaves the standard names is an error,
/// as in veraPDF.
#[allow(clippy::type_complexity)]
fn post(
    data: &[u8],
    at: usize,
    length: usize,
    num_glyphs: u16,
) -> Result<Option<BTreeMap<Vec<u8>, u16>>, &'static str> {
    let Some(format) = u32_at(data, at) else {
        return Ok(None);
    };
    let mut names = BTreeMap::new();
    let header = at + 32;
    match format {
        0x0002_0000 => {
            let count = u16_at(data, header).unwrap_or(num_glyphs);
            let indices: Vec<u16> = (0..usize::from(count))
                .map_while(|i| u16_at(data, header + 2 + 2 * i))
                .collect();
            let mut strings: Vec<&[u8]> = Vec::new();
            let mut cursor = header + 2 + 2 * usize::from(count);
            let end = at.saturating_add(length).min(data.len());
            while cursor < end {
                let len = usize::from(data[cursor]);
                let Some(string) = data.get(cursor + 1..cursor + 1 + len) else {
                    break;
                };
                strings.push(string);
                cursor += 1 + len;
            }
            for (gid, &index) in indices.iter().enumerate() {
                let index = usize::from(index);
                let name = match MAC_GLYPH_NAMES.get(index) {
                    Some(name) => name.as_bytes(),
                    None => match strings.get(index - MAC_GLYPH_NAMES.len()) {
                        Some(string) => string,
                        None => continue,
                    },
                };
                names.insert(name.to_vec(), u16::try_from(gid).unwrap_or(u16::MAX));
            }
        }
        0x0002_8000 => {
            for gid in 0..usize::from(num_glyphs) {
                let Some(&offset) = data.get(header + gid) else {
                    break;
                };
                #[allow(clippy::cast_possible_wrap)]
                let index = gid as i64 + i64::from(offset as i8);
                let name = usize::try_from(index)
                    .ok()
                    .and_then(|i| MAC_GLYPH_NAMES.get(i))
                    .ok_or("a post table offset is out of range")?;
                names.insert(
                    name.as_bytes().to_vec(),
                    u16::try_from(gid).unwrap_or(u16::MAX),
                );
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(names))
}

/// The `CFF ` table of an OpenType program with CFF outlines, located as
/// veraPDF does (only the table directory is read).
/// The `OS/2` table's fsType (embedding licensing rights) of an sfnt
/// program, when the table directory lists an `OS/2` table that holds it.
pub(crate) fn fs_type(data: &[u8]) -> Option<u16> {
    let tables = u16_at(data, 4)?;
    (0..usize::from(tables)).find_map(|i| {
        let record = 12 + i * 16;
        if data.get(record..record + 4)? != b"OS/2" {
            return None;
        }
        let offset = usize::try_from(u32_at(data, record + 8)?).ok()?;
        // version (2 bytes), xAvgCharWidth, usWeightClass, usWidthClass,
        // then fsType.
        u16_at(data, offset.checked_add(8)?)
    })
}

pub(crate) fn cff_table(data: &[u8]) -> Result<&[u8], &'static str> {
    let tables = u16_at(data, 4).ok_or("shorter than the sfnt header")?;
    for i in 0..usize::from(tables) {
        let record = 12 + i * 16;
        let tag = data
            .get(record..record + 4)
            .ok_or("the table directory is truncated")?;
        if tag != b"CFF " {
            continue;
        }
        let offset = u32_at(data, record + 8).ok_or("the table directory is truncated")?;
        let length = u32_at(data, record + 12).ok_or("the table directory is truncated")?;
        let offset = usize::try_from(offset).map_err(|_| "a table offset is too large")?;
        let length = usize::try_from(length).map_err(|_| "a table length is too large")?;
        return data
            .get(offset..offset.saturating_add(length))
            .ok_or("the CFF table is truncated");
    }
    Err("no CFF table")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An sfnt with the given tables (tag, data), offsets in order.
    pub(crate) fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let count = u16::try_from(tables.len()).unwrap_or(0);
        let mut out = vec![0, 1, 0, 0];
        out.extend_from_slice(&count.to_be_bytes());
        out.extend_from_slice(&[0; 6]);
        let mut offset = 12 + tables.len() * 16;
        let mut body = Vec::new();
        for (tag, data) in tables {
            out.extend_from_slice(*tag);
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&u32::try_from(offset).unwrap_or(0).to_be_bytes());
            out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
            offset += data.len();
            body.extend_from_slice(data);
        }
        out.extend(body);
        out
    }

    fn cmap(records: &[(u16, u16)]) -> Vec<u8> {
        let mut out = vec![0, 0];
        out.extend_from_slice(&u16::try_from(records.len()).unwrap_or(0).to_be_bytes());
        for (p, e) in records {
            out.extend_from_slice(&p.to_be_bytes());
            out.extend_from_slice(&e.to_be_bytes());
            out.extend_from_slice(&[0; 4]);
        }
        out
    }

    #[test]
    fn reads_cmap_records_and_requires_metrics() {
        let font = sfnt(&[
            (b"cmap", cmap(&[(3, 0), (1, 0)])),
            (b"hhea", vec![0; 36]),
            (b"hmtx", vec![0; 4]),
            (b"maxp", vec![0, 0, 0x50, 0, 0, 7]),
        ]);
        let facts = read(&font).unwrap();
        assert_eq!(facts.cmaps, vec![(3, 0), (1, 0)]);
        assert_eq!(facts.num_glyphs, Some(7));
        assert!(!facts.cff);
        assert_eq!(read(&sfnt(&[(b"hmtx", vec![0; 4])])), Err("no hhea table"));
        assert_eq!(read(&font[..20]), Err("the table directory is truncated"));
        let truncated = sfnt(&[
            (b"hhea", vec![0; 36]),
            (b"hmtx", vec![]),
            (b"cmap", vec![0, 0, 0, 2]),
        ]);
        assert_eq!(read(&truncated), Err("the cmap table is truncated"));
    }

    /// A cmap table with one subtable record per (platform, encoding,
    /// subtable data).
    fn cmap_with(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0, 0];
        out.extend_from_slice(&u16::try_from(subtables.len()).unwrap_or(0).to_be_bytes());
        let mut offset = 4 + 8 * subtables.len();
        let mut body = Vec::new();
        for (p, e, data) in subtables {
            out.extend_from_slice(&p.to_be_bytes());
            out.extend_from_slice(&e.to_be_bytes());
            out.extend_from_slice(&u32::try_from(offset).unwrap_or(0).to_be_bytes());
            offset += data.len();
            body.extend_from_slice(data);
        }
        out.extend(body);
        out
    }

    fn words(values: &[u16]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    #[test]
    fn reads_subtables_metrics_and_post_names() {
        // Format 4: 0x41..0x42 by delta, 0x61..0x62 through the glyph
        // array, and the final 0xFFFF segment.
        let format4 = words(&[
            4, 0, 0, 6, 0, 0, 0, // format, length, language, segCountX2, search
            0x42, 0x62, 0xFFFF, // endCode
            0,      // reservedPad
            0x41, 0x61, 0xFFFF, // startCode
            0xFFC3, 0, 1, // idDelta: 0x41 -> 4
            0, 4, 0, // idRangeOffset
            7, 0, // glyphIdArray
        ]);
        let format6 = words(&[6, 0, 0, 0x20, 2, 9, 10]);
        let mut format0 = words(&[0, 262, 0]);
        format0.extend((0..=255u8).map(|c| if c == 0x41 { 3 } else { 0 }));
        let mut post = vec![0, 2, 0, 0];
        post.extend([0; 28]);
        post.extend(words(&[3, 0, 36, 258]));
        post.extend(b"\x05alpha");
        let mut head = vec![0; 18];
        head.extend(words(&[1000]));
        let font = sfnt(&[
            (
                b"cmap",
                cmap_with(&[(3, 1, format4), (1, 0, format6), (3, 0, format0)]),
            ),
            (b"head", head),
            (b"hhea", [vec![0; 34], words(&[2])].concat()),
            (b"hmtx", words(&[500, 0, 600, 0])),
            (b"post", post),
        ]);
        let facts = read(&font).unwrap();
        assert_eq!(facts.units_per_em, 1000);
        assert_eq!(facts.advances, vec![500, 600]);
        let gid = |p, e, c| facts.subtable(p, e).unwrap().mapping.get(&c).copied();
        assert_eq!((gid(3, 1, 0x41), gid(3, 1, 0x42)), (Some(4), Some(5)));
        assert_eq!((gid(3, 1, 0x61), gid(3, 1, 0x62)), (Some(7), Some(0)));
        assert_eq!(gid(3, 1, 0xFFFF), Some(0));
        assert_eq!(facts.subtable(3, 1).unwrap().sample, Some(0x41));
        assert_eq!((gid(1, 0, 0x20), gid(1, 0, 0x21)), (Some(9), Some(10)));
        assert_eq!((gid(3, 0, 0x41), gid(3, 0, 0x42)), (Some(3), Some(0)));
        let post = facts.post_names.unwrap();
        // Standard name 0 is Apple's ".notdef" (veraPDF lists "notdef").
        assert_eq!(post.get(b".notdef".as_slice()), Some(&0));
        assert_eq!(post.get(b"notdef".as_slice()), None);
        assert_eq!(post.get(b"A".as_slice()), Some(&1));
        assert_eq!(post.get(b"alpha".as_slice()), Some(&2));
    }

    #[test]
    fn reads_the_embedding_permissions() {
        let os2 = [0, 4, 0, 0, 1, 0x90, 0, 5, 0, 2, 0, 0];
        let data = sfnt(&[(b"hmtx", vec![0; 4]), (b"OS/2", os2.to_vec())]);
        assert_eq!(fs_type(&data), Some(2));
        assert_eq!(fs_type(&sfnt(&[(b"hmtx", vec![0; 4])])), None);
        assert_eq!(fs_type(&sfnt(&[(b"OS/2", vec![0; 9])])), None);
    }
}
