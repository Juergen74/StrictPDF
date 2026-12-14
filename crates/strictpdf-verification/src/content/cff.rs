//! A minimal reader of CFF font programs (Adobe TN 5176): the INDEX
//! structures, the Top DICT, the charset and, for CID-keyed fonts, FDSelect
//! and the Font DICT array, as far as veraPDF's CFF parser reads them for
//! PDF/A. Charstrings are counted, not interpreted.

use std::collections::BTreeMap;

use super::cff_predefined::{
    EXPERT_CHARSET, EXPERT_SUBSET_CHARSET, ISO_ADOBE_GLYPHS, STANDARD_STRINGS,
};
use super::fonts::{CffCharset, CffFacts};

type Problem = &'static str;

const TRUNCATED: Problem = "the CFF data is truncated";

fn card8(data: &[u8], at: usize) -> Result<u8, Problem> {
    data.get(at).copied().ok_or(TRUNCATED)
}

fn card16(data: &[u8], at: usize) -> Result<u16, Problem> {
    let bytes = data
        .get(at..at.checked_add(2).ok_or(TRUNCATED)?)
        .ok_or(TRUNCATED)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

/// An INDEX at `at`: its items and the offset just after it.
fn index(data: &[u8], at: usize) -> Result<(Vec<&[u8]>, usize), Problem> {
    let count = usize::from(card16(data, at)?);
    if count == 0 {
        return Ok((Vec::new(), at + 2));
    }
    let size = usize::from(card8(data, at + 2)?);
    if !(1..=4).contains(&size) {
        return Err("a CFF INDEX has a bad offset size");
    }
    let mut offsets = Vec::with_capacity(count + 1);
    for i in 0..=count {
        let start = at + 3 + i * size;
        let bytes = data.get(start..start + size).ok_or(TRUNCATED)?;
        offsets.push(bytes.iter().fold(0usize, |n, &b| (n << 8) | usize::from(b)));
    }
    let last = offsets[count];
    if last < 1 {
        return Err("a CFF INDEX has a bad data offset");
    }
    // The data starts one byte before offset 1.
    let base = at + 2 + size * (count + 1);
    let end = base.checked_add(last).ok_or(TRUNCATED)?;
    if end > data.len() {
        return Err("a CFF INDEX is longer than the data");
    }
    let mut items = Vec::with_capacity(count);
    for pair in offsets.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if from < 1 || from > to {
            return Err("a CFF INDEX has a bad data offset");
        }
        items.push(&data[base + from..base + to]);
    }
    Ok((items, end))
}

/// A DICT operand.
#[derive(Clone, Copy)]
enum Operand {
    Integer(i64),
    Real(f64),
}

impl Operand {
    fn integer(self) -> i64 {
        match self {
            Self::Integer(n) => n,
            #[allow(clippy::cast_possible_truncation)]
            Self::Real(r) => r as i64,
        }
    }
}

/// The operators of a DICT with their operands; escaped operators are
/// `1200 + b`.
fn dict(data: &[u8]) -> Result<Vec<(u16, Vec<Operand>)>, Problem> {
    let mut entries = Vec::new();
    let mut operands = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let b = data[at];
        at += 1;
        match b {
            28 => {
                let bytes = data.get(at..at + 2).ok_or(TRUNCATED)?;
                operands.push(Operand::Integer(i64::from(i16::from_be_bytes([
                    bytes[0], bytes[1],
                ]))));
                at += 2;
            }
            29 => {
                let bytes = data.get(at..at + 4).ok_or(TRUNCATED)?;
                operands.push(Operand::Integer(i64::from(i32::from_be_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3],
                ]))));
                at += 4;
            }
            30 => {
                let (real, next) = real(data, at)?;
                operands.push(Operand::Real(real));
                at = next;
            }
            32..=246 => operands.push(Operand::Integer(i64::from(b) - 139)),
            247..=250 => {
                let w = card8(data, at)?;
                at += 1;
                operands.push(Operand::Integer(
                    (i64::from(b) - 247) * 256 + i64::from(w) + 108,
                ));
            }
            251..=254 => {
                let w = card8(data, at)?;
                at += 1;
                operands.push(Operand::Integer(
                    -(i64::from(b) - 251) * 256 - i64::from(w) - 108,
                ));
            }
            12 => {
                let next = card8(data, at)?;
                at += 1;
                entries.push((1200 + u16::from(next), std::mem::take(&mut operands)));
            }
            0..=21 => entries.push((u16::from(b), std::mem::take(&mut operands))),
            // Reserved bytes (22-27, 31, 255) are skipped, as veraPDF does.
            _ => {}
        }
    }
    Ok(entries)
}

/// A real operand (nibbles) starting at `at`.
fn real(data: &[u8], mut at: usize) -> Result<(f64, usize), Problem> {
    let mut text = String::new();
    'read: loop {
        let b = card8(data, at)?;
        at += 1;
        for nibble in [b >> 4, b & 0x0f] {
            match nibble {
                0..=9 => text.push(char::from(b'0' + nibble)),
                0x0a => text.push('.'),
                0x0b => text.push('E'),
                0x0c => text.push_str("E-"),
                0x0e => text.push('-'),
                _ => break 'read,
            }
        }
    }
    let real = text
        .parse()
        .map_err(|_| "a CFF DICT has a bad real number")?;
    Ok((real, at))
}

/// The last operand of an operator, as veraPDF reads it.
fn last(operands: &[Operand]) -> Result<i64, Problem> {
    operands
        .last()
        .map(|o| o.integer())
        .ok_or("a CFF DICT operator has no operand")
}

fn offset(n: i64) -> Result<usize, Problem> {
    usize::try_from(n).map_err(|_| "a CFF offset is negative")
}

/// The Top DICT entries the reader uses.
#[derive(Default)]
struct Top {
    charset: usize,
    char_strings: usize,
    encoding: usize,
    /// (size, offset)
    private: Option<(usize, usize)>,
    ros: bool,
    fd_array: usize,
    fd_select: usize,
}

fn top(data: &[u8]) -> Result<Top, Problem> {
    let mut top = Top::default();
    for (operator, operands) in dict(data)? {
        match operator {
            15 => top.charset = offset(last(&operands)?)?,
            16 => top.encoding = offset(last(&operands)?)?,
            17 => top.char_strings = offset(last(&operands)?)?,
            18 => {
                let [.., size, at] = operands.as_slice() else {
                    return Err("a CFF Private operator has too few operands");
                };
                top.private = Some((offset(size.integer())?, offset(at.integer())?));
            }
            1230 => top.ros = true,
            1236 => top.fd_array = offset(last(&operands)?)?,
            1237 => top.fd_select = offset(last(&operands)?)?,
            _ => {}
        }
    }
    Ok(top)
}

/// A Private DICT and its local subroutines, read for their errors.
fn private(data: &[u8], size: usize, at: usize) -> Result<(), Problem> {
    let bytes = data
        .get(at..at.checked_add(size).ok_or(TRUNCATED)?)
        .ok_or(TRUNCATED)?;
    for (operator, operands) in dict(bytes)? {
        if operator == 19 {
            let subrs = at.checked_add(offset(last(&operands)?)?).ok_or(TRUNCATED)?;
            index(data, subrs)?;
        }
    }
    Ok(())
}

/// Reads a CFF program.
pub(crate) fn read(data: &[u8]) -> Result<CffFacts, Problem> {
    let header_size = usize::from(card8(data, 2)?);
    let (_, at) = index(data, header_size)?; // Name INDEX
    let (top_dicts, at) = index(data, at)?;
    let first = *top_dicts.first().ok_or("the CFF Top DICT INDEX is empty")?;
    let (strings, at) = index(data, at)?;
    index(data, at)?; // Global Subr INDEX
    let top = top(first)?;
    let (char_strings, _) = index(data, top.char_strings)?;
    let glyphs = char_strings.len();
    let charset = if top.ros {
        cid_font(data, &top, glyphs)?
    } else {
        if let Some((size, at)) = top.private {
            private(data, size, at)?;
        }
        encoding(data, top.encoding)?;
        CffCharset::Names(names(data, &top, glyphs, &strings)?)
    };
    Ok(CffFacts {
        glyphs: u32::try_from(glyphs).unwrap_or(u32::MAX),
        charset,
    })
}

/// The encoding of a name-keyed font, read for its errors.
fn encoding(data: &[u8], at: usize) -> Result<(), Problem> {
    if at <= 1 {
        return Ok(()); // Standard or Expert
    }
    let format = card8(data, at)?;
    let n = usize::from(card8(data, at + 1)?);
    let codes = match format & 0x7f {
        0 => n,
        1 => 2 * n,
        _ => return Ok(()),
    };
    let mut next = at + 2 + codes;
    if next > data.len() {
        return Err(TRUNCATED);
    }
    if format & 0x80 != 0 {
        let supplements = usize::from(card8(data, next)?);
        next += 1;
        if next + 3 * supplements > data.len() {
            return Err(TRUNCATED);
        }
    }
    Ok(())
}

fn string(sid: u16, strings: &[&[u8]]) -> Result<Vec<u8>, Problem> {
    let sid = usize::from(sid);
    match STANDARD_STRINGS.get(sid) {
        Some(name) => Ok(name.as_bytes().to_vec()),
        None => strings
            .get(sid - STANDARD_STRINGS.len())
            .map(|s| s.to_vec())
            .ok_or("a CFF charset names a string the font lacks"),
    }
}

/// Glyph names by GID, `.notdef` first.
fn names(
    data: &[u8],
    top: &Top,
    glyphs: usize,
    strings: &[&[u8]],
) -> Result<Vec<Vec<u8>>, Problem> {
    let predefined = |sids: &mut dyn Iterator<Item = u16>| -> Result<Vec<Vec<u8>>, Problem> {
        let sids: Vec<u16> = sids.take(glyphs).collect();
        if sids.len() < glyphs {
            return Err("a CFF font has more glyphs than its predefined charset");
        }
        sids.into_iter().map(|sid| string(sid, strings)).collect()
    };
    match top.charset {
        0 => return predefined(&mut (0..ISO_ADOBE_GLYPHS)),
        1 => return predefined(&mut EXPERT_CHARSET.iter().copied()),
        2 => return predefined(&mut EXPERT_SUBSET_CHARSET.iter().copied()),
        _ => {}
    }
    let mut sids = vec![0u16];
    ranges(data, top.charset, glyphs, false, &mut |sid| sids.push(sid))?
        .then_some(())
        .ok_or("the CFF charset format is unknown")?;
    sids.into_iter().map(|sid| string(sid, strings)).collect()
}

/// Reads a charset at `at` for GIDs from 1, calling `found` with each
/// SID (or CID). `false` for an unknown format.
fn ranges(
    data: &[u8],
    at: usize,
    glyphs: usize,
    clamp: bool,
    found: &mut dyn FnMut(u16),
) -> Result<bool, Problem> {
    let format = card8(data, at)?;
    let mut next = at + 1;
    match format {
        0 => {
            for _ in 1..glyphs {
                found(card16(data, next)?);
                next += 2;
            }
        }
        1 | 2 => {
            let mut gid = 1;
            while gid < glyphs {
                let first = card16(data, next)?;
                let mut left = if format == 1 {
                    next += 3;
                    usize::from(card8(data, next - 1)?)
                } else {
                    next += 4;
                    usize::from(card16(data, next - 2)?)
                };
                if clamp && gid + left >= glyphs {
                    left = glyphs - gid - 1;
                }
                for i in 0..=left {
                    // SIDs past 65535 do not name strings.
                    found(first.wrapping_add(u16::try_from(i).unwrap_or(u16::MAX)));
                }
                gid += left + 1;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The CIDs of a CID-keyed font, after reading FDSelect and the Font
/// DICTs for their errors.
fn cid_font(data: &[u8], top: &Top, glyphs: usize) -> Result<CffCharset, Problem> {
    let mut cids = BTreeMap::new();
    cids.insert(0u32, 0u32);
    let mut gid = 0u32;
    // An unknown format leaves the default charset (only CID 0).
    ranges(data, top.charset, glyphs, true, &mut |cid| {
        gid += 1;
        cids.insert(u32::from(cid), gid);
    })?;
    match card8(data, top.fd_select)? {
        0 => {
            if glyphs > 0 {
                card8(data, top.fd_select + glyphs)?;
            }
        }
        3 => {
            let n = usize::from(card16(data, top.fd_select + 1)?);
            card16(data, top.fd_select + 3 + 3 * n)?;
        }
        _ => return Err("the CFF FDSelect format is unknown"),
    }
    let (font_dicts, _) = index(data, top.fd_array)?;
    for font_dict in font_dicts {
        let fd = self::top(font_dict)?;
        if let Some((size, at)) = fd.private {
            private(data, size, at)?;
        }
    }
    Ok(CffCharset::Cids(cids.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An INDEX with offset size 1.
    pub(crate) fn index_bytes(items: &[&[u8]]) -> Vec<u8> {
        let mut out = u16::try_from(items.len())
            .unwrap_or(0)
            .to_be_bytes()
            .to_vec();
        if items.is_empty() {
            return out;
        }
        out.push(1);
        let mut offset = 1u8;
        out.push(offset);
        for item in items {
            offset += u8::try_from(item.len()).unwrap_or(0);
            out.push(offset);
        }
        for item in items {
            out.extend_from_slice(item);
        }
        out
    }

    /// A one-byte-encoded integer operand.
    fn int(n: i64) -> u8 {
        u8::try_from(n + 139).unwrap_or(0)
    }

    #[test]
    fn name_keyed_charsets() {
        // Header, Name, Top (charset at 60, CharStrings at 70), Strings
        // ("custom"), Global Subrs.
        let top = [int(60), 15, int(70), 17];
        let mut data = vec![1, 0, 4, 1];
        data.extend(index_bytes(&[b"F"]));
        data.extend(index_bytes(&[&top]));
        data.extend(index_bytes(&[b"custom"]));
        data.extend(index_bytes(&[]));
        data.resize(60, 0);
        // Format 0: GID 1 = "space" (SID 1), GID 2 = "custom" (SID 391).
        data.extend([0, 0, 1, 1, 135]);
        data.resize(70, 0);
        data.extend(index_bytes(&[b"a", b"b", b"c"]));
        let facts = read(&data).unwrap();
        assert_eq!(facts.glyphs, 3);
        assert_eq!(
            facts.charset,
            CffCharset::Names(vec![
                b".notdef".to_vec(),
                b"space".to_vec(),
                b"custom".to_vec()
            ])
        );
        // An unknown string fails.
        data[64] = 136;
        assert!(read(&data).is_err());
    }

    #[test]
    fn broken_programs() {
        assert_eq!(read(&[1, 0]), Err(TRUNCATED));
        let mut data = vec![1, 0, 4, 1];
        data.extend(index_bytes(&[b"F"]));
        data.extend(index_bytes(&[]));
        assert_eq!(read(&data), Err("the CFF Top DICT INDEX is empty"));
    }

    #[test]
    fn real_operands() {
        assert_eq!(real(&[0xe2, 0xa2, 0x5f], 0).unwrap(), (-2.25, 3));
    }
}
