//! A minimal reader of TrueType and OpenType ("sfnt") font programs
//! (Apple TrueType Reference Manual, ISO/IEC 14496-22): the table
//! directory and the `cmap` encoding records, with the requirements
//! veraPDF's TrueType parser has (an `hhea` and an `hmtx` table).

use super::fonts::SfntFacts;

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
    table(b"hmtx").ok_or("no hmtx table")?;
    let mut cmaps = Vec::new();
    if let Some((cmap, _)) = table(b"cmap") {
        let count = u16_at(data, cmap + 2).ok_or("the cmap table is truncated")?;
        for i in 0..usize::from(count) {
            let record = cmap + 4 + i * 8;
            let platform = u16_at(data, record).ok_or("the cmap table is truncated")?;
            let encoding = u16_at(data, record + 2).ok_or("the cmap table is truncated")?;
            cmaps.push((platform, encoding));
        }
    }
    let num_glyphs = table(b"maxp").and_then(|(maxp, _)| u16_at(data, maxp + 4));
    Ok(SfntFacts {
        cff,
        cmaps,
        num_glyphs,
        h_metrics,
    })
}

/// The `CFF ` table of an OpenType program with CFF outlines, located as
/// veraPDF does (only the table directory is read).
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
}
