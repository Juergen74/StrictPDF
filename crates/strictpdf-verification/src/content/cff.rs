//! A minimal reader of CFF font programs (Adobe TN 5176): the INDEX
//! structures, the Top DICT, the charset and, for CID-keyed fonts, FDSelect
//! and the Font DICT array, as far as veraPDF's CFF parser reads them for
//! PDF/A. For name-keyed fonts, the encoding and the advance width of each
//! Type 2 charstring are read too; charstrings are not otherwise
//! interpreted.

use std::collections::BTreeMap;

use super::cff_predefined::{
    EXPERT_CHARSET, EXPERT_SUBSET_CHARSET, ISO_ADOBE_GLYPHS, STANDARD_STRINGS,
};
use super::fonts::{CffCharset, CffEncoding, CffFacts, Width};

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

    /// The value as veraPDF's `float`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn real(self) -> f32 {
        match self {
            Self::Integer(n) => n as f32,
            Self::Real(r) => r as f32,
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
    font_matrix: Option<[f32; 6]>,
    charstring_type: i64,
}

fn top(data: &[u8]) -> Result<Top, Problem> {
    let mut top = Top {
        charstring_type: 2,
        ..Top::default()
    };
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
            1206 => top.charstring_type = last(&operands)?,
            1207 => {
                let [.., a, b, c, d, e, f] = operands.as_slice() else {
                    return Err("a CFF FontMatrix has too few operands");
                };
                top.font_matrix = Some([a, b, c, d, e, f].map(|o| o.real()));
            }
            1230 => top.ros = true,
            1236 => top.fd_array = offset(last(&operands)?)?,
            1237 => top.fd_select = offset(last(&operands)?)?,
            _ => {}
        }
    }
    Ok(top)
}

/// The Private DICT entries widths need.
#[derive(Default, Clone)]
struct Private<'a> {
    /// The local subroutines, when the DICT has `Subrs`.
    subrs: Option<Vec<&'a [u8]>>,
    default_width: f32,
    nominal_width: f32,
}

/// A Private DICT and its local subroutines.
fn private(data: &[u8], size: usize, at: usize) -> Result<Private<'_>, Problem> {
    let bytes = data
        .get(at..at.checked_add(size).ok_or(TRUNCATED)?)
        .ok_or(TRUNCATED)?;
    let mut private = Private::default();
    for (operator, operands) in dict(bytes)? {
        let Some(&value) = operands.last() else {
            continue;
        };
        match operator {
            19 => {
                let subrs = at.checked_add(offset(value.integer())?).ok_or(TRUNCATED)?;
                private.subrs = Some(index(data, subrs)?.0);
            }
            20 => private.default_width = value.real(),
            21 => private.nominal_width = value.real(),
            _ => {}
        }
    }
    Ok(private)
}

/// The subroutine bias for `count` subroutines (Type 2 charstrings).
fn bias(count: usize) -> i64 {
    match count {
        0..1240 => 107,
        1240..33900 => 1131,
        _ => 32768,
    }
}

/// veraPDF's default CFF FontMatrix.
const DEFAULT_FONT_MATRIX: [f32; 6] = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];

/// The advance width of each charstring (veraPDF's `CharStringsWidths`).
fn widths(
    char_strings: &[&[u8]],
    private: &Private<'_>,
    globals: &[&[u8]],
    font_matrix: Option<[f32; 6]>,
) -> Vec<Width> {
    char_strings
        .iter()
        .map(|code| charstring_width(code, private, globals, font_matrix))
        .collect()
}

/// A charstring's width plus nominalWidthX, else defaultWidthX, scaled
/// by a FontMatrix other than the default. A charstring that cannot be
/// read has width -1 before nominalWidthX is added.
fn charstring_width(
    code: &[u8],
    private: &Private<'_>,
    globals: &[&[u8]],
    font_matrix: Option<[f32; 6]>,
) -> Width {
    let local = private.subrs.as_deref().unwrap_or_default();
    let subrs = Subrs {
        local,
        local_bias: if private.subrs.is_some() {
            bias(local.len())
        } else {
            0
        },
        global: globals,
        global_bias: bias(globals.len()),
    };
    let matrix = font_matrix.unwrap_or(DEFAULT_FONT_MATRIX);
    let mut width = match type2_width(code, &subrs) {
        Ok(Some(w)) => w + private.nominal_width,
        Ok(None) => private.default_width,
        Err(()) => -1.0 + private.nominal_width,
    };
    #[allow(clippy::float_cmp)]
    if matrix != DEFAULT_FONT_MATRIX {
        width *= matrix[0] * 1000.0;
    }
    Width(f64::from(width))
}

/// veraPDF's product of the Top DICT and a Font DICT FontMatrix.
fn font_matrix(top: Option<[f32; 6]>, font: Option<[f32; 6]>) -> Option<[f32; 6]> {
    match (top, font) {
        (Some(a), Some(b)) => Some([
            a[0] * b[0] + a[1] * b[2],
            a[0] * b[1] + a[1] * b[3],
            a[2] * b[0] + a[3] * b[2],
            a[2] * b[1] + a[3] * b[3],
            a[4] * b[0] + a[5] * b[2] + b[4],
            a[4] * b[1] + a[5] * b[3] + b[5],
        ]),
        (a, b) => a.or(b),
    }
}

struct Subrs<'a> {
    local: &'a [&'a [u8]],
    local_bias: i64,
    global: &'a [&'a [u8]],
    global_bias: i64,
}

/// Nested subroutine calls before a charstring is given up.
const MAX_SUBR_DEPTH: usize = 64;

/// Bytes of a charstring with its called subroutines in line, as
/// veraPDF's stack of streams reads them.
struct Streams<'a> {
    stack: Vec<(&'a [u8], usize)>,
}

impl<'a> Streams<'a> {
    fn next(&mut self) -> Option<u8> {
        loop {
            let (data, at) = self.stack.last_mut()?;
            if let Some(&b) = data.get(*at) {
                *at += 1;
                return Some(b);
            }
            self.stack.pop();
        }
    }

    /// `n` bytes, 0 for those past the end.
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        for slot in &mut out {
            match self.next() {
                Some(b) => *slot = b,
                None => break,
            }
        }
        out
    }

    fn call(&mut self, subrs: &'a [&'a [u8]], bias: i64, stack: &mut Vec<f32>) -> Result<(), ()> {
        let Some(number) = stack.pop() else {
            return Ok(());
        };
        #[allow(clippy::cast_possible_truncation)]
        let index = number as i64 + bias;
        if usize::try_from(index.max(0)).is_ok_and(|i| subrs.len() > i) {
            let index = usize::try_from(index).map_err(|_| ())?;
            if self.stack.len() > MAX_SUBR_DEPTH {
                return Err(());
            }
            self.stack.push((subrs[index], 0));
        }
        Ok(())
    }
}

/// The width a Type 2 charstring gives before its first operator other
/// than a subroutine call (veraPDF's `Type2CharStringParser`): `None`
/// when it gives none.
fn type2_width(code: &[u8], subrs: &Subrs<'_>) -> Result<Option<f32>, ()> {
    let mut streams = Streams {
        stack: vec![(code, 0)],
    };
    let mut stack: Vec<f32> = Vec::new();
    let first = |stack: &[f32], given: bool| given.then(|| stack.first().copied()).flatten();
    while let Some(b) = streams.next() {
        #[allow(clippy::cast_precision_loss)]
        match b {
            32..=246 => stack.push(f32::from(b) - 139.0),
            247..=250 => {
                let [w] = streams.bytes::<1>();
                stack.push((f32::from(b) - 247.0) * 256.0 + f32::from(w) + 108.0);
            }
            251..=254 => {
                let [w] = streams.bytes::<1>();
                stack.push(-(f32::from(b) - 251.0) * 256.0 - f32::from(w) - 108.0);
            }
            255 => stack.push(i32::from_be_bytes(streams.bytes::<4>()) as f32 / 65536.0),
            28 => stack.push(f32::from(i16::from_be_bytes(streams.bytes::<2>()))),
            10 => streams.call(subrs.local, subrs.local_bias, &mut stack)?,
            29 => streams.call(subrs.global, subrs.global_bias, &mut stack)?,
            11 => {}
            // hstem, vstem, hstemhm, vstemhm, hintmask, cntrmask
            1 | 3 | 18 | 23 | 19 | 20 => return Ok(first(&stack, stack.len() % 2 == 1)),
            // endchar (four operands are seac arguments)
            14 => return Ok(first(&stack, !stack.is_empty() && stack.len() != 4)),
            // vmoveto, hmoveto
            4 | 22 => return Ok(first(&stack, stack.len() > 1)),
            // rmoveto
            21 => return Ok(first(&stack, stack.len() > 2)),
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// Reads a CFF program.
pub(crate) fn read(data: &[u8]) -> Result<CffFacts, Problem> {
    let header_size = usize::from(card8(data, 2)?);
    let (_, at) = index(data, header_size)?; // Name INDEX
    let (top_dicts, at) = index(data, at)?;
    let first = *top_dicts.first().ok_or("the CFF Top DICT INDEX is empty")?;
    let (strings, at) = index(data, at)?;
    let (globals, _) = index(data, at)?; // Global Subr INDEX
    let top = top(first)?;
    let (char_strings, _) = index(data, top.char_strings)?;
    let glyphs = char_strings.len();
    if top.ros {
        let (charset, widths) = cid_font(data, &top, &char_strings, &globals)?;
        return Ok(CffFacts {
            glyphs: u32::try_from(glyphs).unwrap_or(u32::MAX),
            charset,
            encoding: None,
            widths,
        });
    }
    let private = match top.private {
        Some((size, at)) => private(data, size, at)?,
        None => Private::default(),
    };
    let sids = sids(data, &top, glyphs)?;
    let encoding = encoding(data, top.encoding, &sids)?;
    let names = sids
        .iter()
        .map(|&sid| string(sid, &strings))
        .collect::<Result<_, _>>()?;
    Ok(CffFacts {
        glyphs: u32::try_from(glyphs).unwrap_or(u32::MAX),
        charset: CffCharset::Names(names),
        encoding: Some(encoding),
        widths: (top.charstring_type == 2)
            .then(|| widths(&char_strings, &private, &globals, top.font_matrix)),
    })
}

/// The encoding of a name-keyed font whose charset has `sids` by GID.
fn encoding(data: &[u8], at: usize, sids: &[u16]) -> Result<CffEncoding, Problem> {
    match at {
        0 => return Ok(CffEncoding::Standard),
        1 => return Ok(CffEncoding::Expert),
        _ => {}
    }
    let mut gids = vec![0u16; 256];
    let format = card8(data, at)?;
    let n = usize::from(card8(data, at + 1)?);
    let mut next = at + 2;
    match format & 0x7f {
        0 => {
            for i in 0..n {
                let code = card8(data, next + i)?;
                gids[usize::from(code)] = u16::try_from(i + 1).unwrap_or(u16::MAX);
            }
            next += n;
        }
        1 => {
            let mut gid: u16 = 1;
            for i in 0..n {
                let first = usize::from(card8(data, next + 2 * i)?);
                let left = usize::from(card8(data, next + 2 * i + 1)?);
                for code in first..=first + left {
                    if let Some(slot) = gids.get_mut(code) {
                        *slot = gid;
                    }
                    gid = gid.wrapping_add(1);
                }
            }
            next += 2 * n;
        }
        _ => return Ok(CffEncoding::Custom(gids)),
    }
    if format & 0x80 != 0 {
        // veraPDF's SID-to-GID map: the last GID of each SID.
        let mut sid_to_gid = BTreeMap::new();
        for (gid, &sid) in sids.iter().enumerate() {
            sid_to_gid.insert(sid, u16::try_from(gid).unwrap_or(u16::MAX));
        }
        let count = usize::from(card8(data, next)?);
        for i in 0..count {
            let at = next + 1 + 3 * i;
            let code = card8(data, at)?;
            let sid = card16(data, at + 1)?;
            gids[usize::from(code)] = sid_to_gid.get(&sid).copied().unwrap_or(0);
        }
    }
    Ok(CffEncoding::Custom(gids))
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

/// The SIDs of the glyph names by GID, `.notdef` first.
fn sids(data: &[u8], top: &Top, glyphs: usize) -> Result<Vec<u16>, Problem> {
    let predefined = |sids: &mut dyn Iterator<Item = u16>| -> Result<Vec<u16>, Problem> {
        let sids: Vec<u16> = sids.take(glyphs).collect();
        if sids.len() < glyphs {
            return Err("a CFF font has more glyphs than its predefined charset");
        }
        Ok(sids)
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
    Ok(sids)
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

/// The CIDs of a CID-keyed font and, for Type 2 charstrings and a known
/// charset format, the width of each GID through FDSelect and the Font
/// DICTs. As in veraPDF, a Font DICT without `Private`, or a Private DICT
/// without `Subrs`, keeps those of the Font DICT before it.
fn cid_font(
    data: &[u8],
    top: &Top,
    char_strings: &[&[u8]],
    globals: &[&[u8]],
) -> Result<(CffCharset, Option<Vec<Width>>), Problem> {
    let glyphs = char_strings.len();
    let mut cids = BTreeMap::new();
    cids.insert(0u32, 0u32);
    let mut gid = 0u32;
    // An unknown format leaves the default charset (only CID 0).
    let known = ranges(data, top.charset, glyphs, true, &mut |cid| {
        gid += 1;
        cids.insert(u32::from(cid), gid);
    })?;
    let mut fd_select = vec![0u8; glyphs];
    match card8(data, top.fd_select)? {
        0 => {
            for (gid, fd) in fd_select.iter_mut().enumerate() {
                *fd = card8(data, top.fd_select + 1 + gid)?;
            }
        }
        3 => {
            let n = usize::from(card16(data, top.fd_select + 1)?);
            let mut first = usize::from(card16(data, top.fd_select + 3)?);
            for i in 0..n {
                let at = top.fd_select + 5 + 3 * i;
                let fd = card8(data, at)?;
                let after = usize::from(card16(data, at + 1)?);
                for slot in fd_select.iter_mut().take(after).skip(first) {
                    *slot = fd;
                }
                first = after;
            }
        }
        _ => return Err("the CFF FDSelect format is unknown"),
    }
    let (font_dicts, _) = index(data, top.fd_array)?;
    let mut fds = Vec::with_capacity(font_dicts.len());
    let mut location = None;
    let mut subrs = None;
    for font_dict in font_dicts {
        let fd = self::top(font_dict)?;
        location = fd.private.or(location);
        let mut private = match location {
            Some((size, at)) => private(data, size, at)?,
            None => Private::default(),
        };
        if private.subrs.is_none() {
            private.subrs.clone_from(&subrs);
        }
        subrs.clone_from(&private.subrs);
        fds.push((private, font_matrix(top.font_matrix, fd.font_matrix)));
    }
    let widths = (known && top.charstring_type == 2).then(|| {
        char_strings
            .iter()
            .zip(&fd_select)
            .map(|(code, &fd)| match fds.get(usize::from(fd)) {
                Some((private, matrix)) => charstring_width(code, private, globals, *matrix),
                None => Width(-1.0),
            })
            .collect()
    });
    Ok((CffCharset::Cids(cids.into_iter().collect()), widths))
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

    /// A two-byte integer operand.
    fn short(n: i16) -> [u8; 3] {
        let [hi, lo] = n.to_be_bytes();
        [28, hi, lo]
    }

    #[test]
    fn encodings_and_widths() {
        let mut top = Vec::new();
        for (value, op) in [(100, 15u8), (120, 16), (140, 17)] {
            top.extend(short(value));
            top.push(op);
        }
        top.extend(short(8));
        top.extend(short(200));
        top.push(18);
        let mut data = vec![1, 0, 4, 1];
        data.extend(index_bytes(&[b"F"]));
        data.extend(index_bytes(&[&top]));
        data.extend(index_bytes(&[b"custom"]));
        // Global subroutine 0 (bias 107): a width before rmoveto.
        data.extend(index_bytes(&[&[int(50), int(10), int(10), 21, 14]]));
        data.resize(100, 0);
        // Charset format 0: GIDs 1-3 are space, custom and A.
        data.extend([0, 0, 1, 1, 135, 0, 34]);
        data.resize(120, 0);
        // Encoding format 0 with supplements: 65 -> GID 1, 66 -> GID 2;
        // 67 -> A (GID 3), 68 -> an SID outside the charset (GID 0).
        data.extend([0x80, 2, 65, 66, 2, 67, 0, 34, 68, 0, 99]);
        data.resize(140, 0);
        data.extend(index_bytes(&[
            &[14],                   // no width: defaultWidthX
            &[int(100), int(0), 22], // hmoveto with a width
            &[int(-107), 29],        // the width is in the subroutine
            &[12, 0],                // an escape: no width
        ]));
        data.resize(200, 0);
        // Private: defaultWidthX 500, nominalWidthX 100.
        data.extend(short(500));
        data.push(20);
        data.extend(short(100));
        data.push(21);
        let facts = read(&data).unwrap();
        let mut gids = vec![0u16; 256];
        gids[65] = 1;
        gids[66] = 2;
        gids[67] = 3;
        assert_eq!(facts.encoding, Some(CffEncoding::Custom(gids)));
        assert_eq!(
            facts.widths,
            Some(vec![Width(500.0), Width(200.0), Width(150.0), Width(500.0)])
        );
    }

    #[test]
    fn font_matrices_scale_widths() {
        let subrs = Private {
            subrs: None,
            default_width: 1000.0,
            nominal_width: 0.0,
        };
        let matrix = [0.0005, 0.0, 0.0, 0.0005, 0.0, 0.0];
        assert_eq!(
            widths(&[&[14]], &subrs, &[], Some(matrix)),
            vec![Width(500.0)]
        );
        // A subroutine that calls itself is given up: -1 + nominalWidthX.
        let looping: &[u8] = &[int(-107), 29];
        assert_eq!(
            widths(&[looping], &subrs, &[looping], None),
            vec![Width(-1.0)]
        );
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
