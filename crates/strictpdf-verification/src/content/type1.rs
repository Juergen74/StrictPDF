//! A minimal reader of Type 1 font programs (Adobe Type 1 Font Format):
//! the eexec-encrypted private part, its `/Subrs` and `/CharStrings`, and
//! the advance width of each charstring, as veraPDF's Type 1 parser reads
//! them. Of the clear-text part only `/FontMatrix` and `/Encoding` are
//! read, by their common literal forms rather than by executing it.

use std::collections::BTreeMap;

use super::encodings::STANDARD;
use super::fonts::Type1Facts;

type Problem = &'static str;

const EEXEC_KEY: u16 = 55665;
const CHARSTRING_KEY: u16 = 4330;
/// Subroutine calls followed before a width is given up.
const MAX_SUBR_DEPTH: usize = 10;

/// Decrypts `data` (Type 1 encryption, chapter 7), dropping the first
/// `discard` plain bytes.
fn decrypt(data: &[u8], key: u16, discard: usize) -> Vec<u8> {
    let mut r = key;
    let mut out = Vec::with_capacity(data.len().saturating_sub(discard));
    for (i, &cipher) in data.iter().enumerate() {
        let plain = cipher ^ (r >> 8) as u8;
        r = (u16::from(cipher).wrapping_add(r))
            .wrapping_mul(52845)
            .wrapping_add(22719);
        if i >= discard {
            out.push(plain);
        }
    }
    out
}

/// PostScript white space (the NUL byte included).
fn is_space(b: u8) -> bool {
    matches!(b, 0 | b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

fn is_delimiter(b: u8) -> bool {
    is_space(b) || b"()<>[]{}/%".contains(&b)
}

fn find(data: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    data.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|at| at + from)
}

/// The offset after the `eexec` keyword.
fn eexec(data: &[u8]) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = find(data, b"eexec", from) {
        let end = at + 5;
        let before = at == 0 || is_delimiter(data[at - 1]);
        let after = data.get(end).is_none_or(|&b| is_delimiter(b));
        if before && after && data.get(at.wrapping_sub(1)) != Some(&b'/') {
            return Some(end);
        }
        from = end;
    }
    None
}

/// Reads a Type 1 program.
pub(crate) fn read(data: &[u8]) -> Result<Type1Facts, Problem> {
    let mut at = eexec(data).ok_or("no eexec section")?;
    // veraPDF skips white space, except NUL bytes, after eexec.
    while data.get(at).is_some_and(|&b| b != 0 && is_space(b)) {
        at += 1;
    }
    let end = find(data, b"cleartomark", at).unwrap_or(data.len());
    let private = decrypt(&data[at..end], EEXEC_KEY, 4);
    let clear = Clear::read(&data[..at]);
    let mut facts = Private::new(&private).parse(clear.font_matrix)?;
    facts.encoding = clear.encoding;
    Ok(facts)
}

/// veraPDF's default Type 1 FontMatrix.
const DEFAULT_FONT_MATRIX: [f64; 6] = [0.001, 0.0, 0.0, 0.001, 0.0, 0.0];

/// A token of the clear-text part.
#[derive(Debug, Clone, PartialEq)]
enum Word<'a> {
    Name(&'a [u8]),
    Number(f64),
    Integer(i64),
    Open,
    Close,
    ProcOpen,
    ProcClose,
    Other(&'a [u8]),
}

/// The tokens of PostScript text, without comments and strings.
fn words(data: &[u8]) -> Vec<Word<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&b) = data.get(at) {
        at += 1;
        match b {
            _ if is_space(b) => {}
            b'%' => {
                while data.get(at).is_some_and(|&c| c != b'\n' && c != b'\r') {
                    at += 1;
                }
            }
            b'(' => {
                let mut depth = 1;
                while let Some(&c) = data.get(at) {
                    at += 1;
                    match c {
                        b'\\' => at += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                out.push(Word::Other(b"()"));
            }
            b'[' => out.push(Word::Open),
            b']' => out.push(Word::Close),
            b'{' => out.push(Word::ProcOpen),
            b'}' => out.push(Word::ProcClose),
            b'<' | b'>' | b')' => out.push(Word::Other(&data[at - 1..at])),
            _ => {
                let start = at - 1;
                while data.get(at).is_some_and(|&c| !is_delimiter(c)) {
                    at += 1;
                }
                let text = &data[start..at];
                out.push(if b == b'/' {
                    Word::Name(&text[1..])
                } else if let Some(n) = std::str::from_utf8(text).ok().and_then(|t| t.parse().ok())
                {
                    Word::Integer(n)
                } else if let Some(r) = std::str::from_utf8(text)
                    .ok()
                    .filter(|t| t.bytes().any(|c| c.is_ascii_digit()))
                    .and_then(|t| t.parse().ok())
                {
                    Word::Number(r)
                } else {
                    Word::Other(text)
                });
            }
        }
    }
    out
}

/// What the clear-text part defines.
struct Clear {
    font_matrix: [f64; 6],
    encoding: BTreeMap<u8, Vec<u8>>,
}

impl Clear {
    fn read(data: &[u8]) -> Self {
        let words = words(data);
        let mut clear = Self {
            font_matrix: DEFAULT_FONT_MATRIX,
            encoding: BTreeMap::new(),
        };
        // The last definition wins, as in veraPDF's user dictionary.
        for (i, word) in words.iter().enumerate() {
            match word {
                Word::Name(b"FontMatrix") => {
                    if let Some(matrix) = font_matrix(&words[i + 1..]) {
                        clear.font_matrix = matrix;
                    }
                }
                Word::Name(b"Encoding") => {
                    if let Some(encoding) = encoding(&words[i + 1..]) {
                        clear.encoding = encoding;
                    }
                }
                _ => {}
            }
        }
        clear
    }
}

/// `[a b c d e f]` (or `{...}`): the numbers, 0 for those missing.
fn font_matrix(words: &[Word<'_>]) -> Option<[f64; 6]> {
    if !matches!(words.first(), Some(Word::Open | Word::ProcOpen)) {
        return None;
    }
    let mut matrix = [0.0; 6];
    let mut numbers = 0;
    for word in &words[1..] {
        #[allow(clippy::cast_precision_loss)]
        let value = match word {
            Word::Close | Word::ProcClose => break,
            Word::Integer(n) => *n as f64,
            Word::Number(r) => *r,
            _ => continue,
        };
        if let Some(slot) = matrix.get_mut(numbers) {
            *slot = value;
        }
        numbers += 1;
    }
    Some(matrix)
}

/// The built-in encoding after `/Encoding`: `StandardEncoding`, a literal
/// array of names, or `n array` filled by `dup code /name put` and by
/// `first step last {1 index exch /name put} for`. Array entries that are
/// not names are "" (veraPDF's null entries).
fn encoding(words: &[Word<'_>]) -> Option<BTreeMap<u8, Vec<u8>>> {
    let mut encoding = BTreeMap::new();
    let set = |encoding: &mut BTreeMap<u8, Vec<u8>>, code: i64, name: &[u8]| {
        if let Ok(code) = u8::try_from(code) {
            encoding.insert(code, name.to_vec());
        }
    };
    match words {
        [Word::Other(b"StandardEncoding"), ..] => {
            for (code, name) in (0..=255u8).zip(STANDARD.iter()) {
                encoding.insert(code, name.as_bytes().to_vec());
            }
        }
        [Word::Open, rest @ ..] => {
            let items = rest.iter().take_while(|w| **w != Word::Close);
            for (code, word) in (0..=255u8).zip(items) {
                let name: &[u8] = match word {
                    Word::Name(name) => name,
                    _ => b"",
                };
                encoding.insert(code, name.to_vec());
            }
        }
        [Word::Integer(n), Word::Other(b"array"), rest @ ..] => {
            for code in 0..(*n).min(256) {
                set(&mut encoding, code, b"");
            }
            let mut stack: Vec<&Word<'_>> = Vec::new();
            let mut i = 0;
            while let Some(word) = rest.get(i) {
                i += 1;
                match word {
                    Word::Other(b"def" | b"readonly") => break,
                    Word::Other(b"dup") => {}
                    Word::Other(b"put") => {
                        if let [.., Word::Integer(code), Word::Name(name)] = stack.as_slice() {
                            set(&mut encoding, *code, name);
                        }
                        stack.clear();
                    }
                    Word::ProcOpen => {
                        let end = rest[i..].iter().position(|w| *w == Word::ProcClose)?;
                        let body = &rest[i..i + end];
                        i += end + 1;
                        let for_loop = rest.get(i) == Some(&Word::Other(b"for"));
                        if let (
                            true,
                            [
                                Word::Integer(1),
                                Word::Other(b"index"),
                                Word::Other(b"exch"),
                                Word::Name(name),
                                Word::Other(b"put"),
                            ],
                            [
                                ..,
                                Word::Integer(first),
                                Word::Integer(step),
                                Word::Integer(last),
                            ],
                        ) = (for_loop, body, stack.as_slice())
                            && *step > 0
                        {
                            let mut code = *first;
                            while code <= *last {
                                set(&mut encoding, code, name);
                                code += step;
                            }
                        }
                        i += 1;
                        stack.clear();
                    }
                    _ => stack.push(word),
                }
            }
        }
        _ => return None,
    }
    Some(encoding)
}

/// veraPDF's integer width: truncated, scaled to 1000 units per em by a
/// FontMatrix other than the default.
#[allow(clippy::cast_possible_truncation)]
fn scale(width: f64, font_matrix: [f64; 6]) -> i64 {
    #[allow(clippy::float_cmp)]
    if font_matrix == DEFAULT_FONT_MATRIX {
        width as i64
    } else {
        (width * (font_matrix[0] * 1000.0)) as i64
    }
}

/// A token of the decrypted private part.
#[derive(Debug, PartialEq)]
enum Token<'a> {
    Name(&'a [u8]),
    Integer(i64),
    Other(&'a [u8]),
}

struct Private<'a> {
    data: &'a [u8],
    at: usize,
    len_iv: usize,
    subrs: Vec<Option<Vec<u8>>>,
}

impl<'a> Private<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            at: 0,
            len_iv: 4,
            subrs: Vec::new(),
        }
    }

    fn skip_spaces(&mut self) {
        while self.data.get(self.at).is_some_and(|&b| is_space(b)) {
            self.at += 1;
        }
    }

    fn token(&mut self) -> Option<Token<'a>> {
        self.skip_spaces();
        let start = self.at;
        let first = *self.data.get(start)?;
        self.at += 1;
        if first == b'/' {
            while self.data.get(self.at).is_some_and(|&b| !is_delimiter(b)) {
                self.at += 1;
            }
            return Some(Token::Name(&self.data[start + 1..self.at]));
        }
        if !is_delimiter(first) {
            while self.data.get(self.at).is_some_and(|&b| !is_delimiter(b)) {
                self.at += 1;
            }
        }
        let text = &self.data[start..self.at];
        Some(
            match std::str::from_utf8(text).ok().and_then(|t| t.parse().ok()) {
                Some(n) => Token::Integer(n),
                None => Token::Other(text),
            },
        )
    }

    fn integer(&mut self) -> Result<i64, Problem> {
        match self.token() {
            Some(Token::Integer(n)) => Ok(n),
            _ => Err("the Type 1 private part lacks an expected number"),
        }
    }

    /// Skips `RD` (or `-|`) and the single space before binary data, and
    /// returns the `length` bytes after it.
    fn binary(&mut self, length: i64) -> Result<&'a [u8], Problem> {
        self.token(); // RD or -|
        self.at += 1;
        let length = usize::try_from(length).map_err(|_| "a negative charstring length")?;
        let bytes = self
            .data
            .get(self.at..self.at + length)
            .ok_or("a Type 1 charstring is truncated")?;
        self.at += length;
        Ok(bytes)
    }

    fn parse(mut self, font_matrix: [f64; 6]) -> Result<Type1Facts, Problem> {
        let mut glyphs: Option<Vec<Vec<u8>>> = None;
        let mut widths = BTreeMap::new();
        let mut found = false;
        while let Some(token) = self.token() {
            match token {
                Token::Other(t) if found && t.starts_with(b"closefile") => break,
                Token::Name(b"lenIV") => {
                    if let Some(Token::Integer(n)) = self.token() {
                        self.len_iv = usize::try_from(n).unwrap_or(0);
                    }
                }
                Token::Name(b"Subrs") => self.read_subrs()?,
                Token::Name(b"CharStrings") => {
                    found = true;
                    let Some(Token::Integer(count)) = self.token() else {
                        continue;
                    };
                    for _ in 0..3 {
                        self.token(); // dict dup begin
                    }
                    for _ in 0..count {
                        let names = glyphs.get_or_insert_with(Vec::new);
                        let name = match self.token() {
                            Some(Token::Name(name)) => name,
                            Some(Token::Other(b"end")) => break,
                            _ => return Err("a Type 1 charstring has no glyph name"),
                        };
                        let length = self.integer()?;
                        let charstring = self.binary(length)?;
                        if let Some(width) = self.width(charstring) {
                            names.push(name.to_vec());
                            widths.insert(name.to_vec(), scale(width, font_matrix));
                        }
                        self.token(); // ND
                    }
                }
                _ => {}
            }
        }
        let glyphs = glyphs.ok_or("the Type 1 program has no charstrings")?;
        Ok(Type1Facts {
            glyphs,
            widths,
            encoding: BTreeMap::new(),
        })
    }

    fn read_subrs(&mut self) -> Result<(), Problem> {
        let count = self.integer()?;
        self.token(); // array
        for _ in 0..count {
            if self.token() != Some(Token::Other(b"dup")) {
                break;
            }
            let number = self.integer()?;
            let length = self.integer()?;
            let bytes = self.binary(length)?;
            let plain = decrypt(bytes, CHARSTRING_KEY, self.len_iv);
            if let Ok(number) = usize::try_from(number)
                && number < 65536
            {
                if self.subrs.len() <= number {
                    self.subrs.resize(number + 1, None);
                }
                self.subrs[number] = Some(plain);
            }
            // NP, or noaccess put.
            if self.token() == Some(Token::Other(b"noaccess")) {
                self.token();
            }
        }
        Ok(())
    }

    /// The advance width a charstring sets with `hsbw` or `sbw`.
    fn width(&self, charstring: &[u8]) -> Option<f64> {
        let plain = decrypt(charstring, CHARSTRING_KEY, self.len_iv);
        let mut stack = Vec::new();
        self.run(&plain, &mut stack, 0)
    }

    fn run(&self, code: &[u8], stack: &mut Vec<f64>, depth: usize) -> Option<f64> {
        let mut at = 0;
        while let Some(&v) = code.get(at) {
            at += 1;
            match v {
                32..=246 => stack.push(f64::from(v) - 139.0),
                247..=250 => {
                    let w = *code.get(at)?;
                    at += 1;
                    stack.push((f64::from(v) - 247.0) * 256.0 + f64::from(w) + 108.0);
                }
                251..=254 => {
                    let w = *code.get(at)?;
                    at += 1;
                    stack.push(-(f64::from(v) - 251.0) * 256.0 - f64::from(w) - 108.0);
                }
                255 => {
                    let bytes = code.get(at..at + 4)?;
                    at += 4;
                    stack.push(f64::from(i32::from_be_bytes([
                        bytes[0], bytes[1], bytes[2], bytes[3],
                    ])));
                }
                13 => {
                    // hsbw: sbx wx
                    return stack.get(stack.len().checked_sub(1)?).copied();
                }
                10 => {
                    // callsubr
                    if depth >= MAX_SUBR_DEPTH {
                        return None;
                    }
                    let number = stack.pop()?;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let subr = self.subrs.get(number as usize)?.as_ref()?;
                    if let Some(width) = self.run(subr, stack, depth + 1) {
                        return Some(width);
                    }
                }
                11 => return None, // return: no width in this subroutine
                12 => {
                    let escaped = *code.get(at)?;
                    at += 1;
                    match escaped {
                        // sbw: sbx sby wx wy
                        7 => return stack.get(stack.len().checked_sub(2)?).copied(),
                        // div
                        12 => {
                            let b = stack.pop()?;
                            let a = stack.pop()?;
                            stack.push(a / b);
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Type 1 encryption, the inverse of `decrypt`.
    pub(crate) fn encrypt(plain: &[u8], key: u16, random: usize) -> Vec<u8> {
        let mut r = key;
        let mut out = Vec::new();
        for &p in std::iter::repeat_n(&0u8, random).chain(plain) {
            let c = p ^ (r >> 8) as u8;
            r = (u16::from(c).wrapping_add(r))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            out.push(c);
        }
        out
    }

    fn charstring(code: &[u8]) -> Vec<u8> {
        encrypt(code, CHARSTRING_KEY, 4)
    }

    /// A Type 1 program whose CharStrings are `glyphs` (name, code).
    pub(crate) fn program(glyphs: &[(&str, &[u8])]) -> Vec<u8> {
        program_with("/FontName /Test def\n", glyphs)
    }

    /// A Type 1 program with `clear` in its clear-text part.
    pub(crate) fn program_with(clear: &str, glyphs: &[(&str, &[u8])]) -> Vec<u8> {
        let mut private =
            b"dup /Private 8 dict dup begin /lenIV 4 def /Subrs 1 array\ndup 0 ".to_vec();
        let subr = charstring(&[139 + 50, 13]); // 0 50 hsbw is not run; width 50
        private.extend(format!("{} RD ", subr.len()).as_bytes());
        private.extend(&subr);
        private.extend(b" NP\nnoaccess def\n");
        private
            .extend(format!("2 index /CharStrings {} dict dup begin\n", glyphs.len()).as_bytes());
        for (name, code) in glyphs {
            let encrypted = charstring(code);
            private.extend(format!("/{name} {} RD ", encrypted.len()).as_bytes());
            private.extend(&encrypted);
            private.extend(b" ND\n");
        }
        private.extend(b"end\nend\nmark currentfile closefile\n");
        let mut out = format!("%!FontType1-1.0: Test\n{clear}currentfile eexec\n").into_bytes();
        out.extend(encrypt(&private, EEXEC_KEY, 4));
        out.extend(b"\n0000000000\ncleartomark\n");
        out
    }

    #[test]
    fn charstrings_with_widths_are_glyphs() {
        let data = program(&[
            (".notdef", &[139, 139 + 100, 13, 14]),
            ("A", &[139, 247, 0, 13, 14]),
            // sbw: sbx sby wx wy
            ("B", &[139, 139, 139 + 20, 139, 12, 7, 14]),
            // The width is set in subroutine 0.
            ("C", &[139, 10, 14]),
            // No hsbw or sbw.
            ("D", &[139, 14]),
        ]);
        let facts = read(&data).unwrap();
        assert_eq!(
            facts.glyphs,
            vec![
                b".notdef".to_vec(),
                b"A".to_vec(),
                b"B".to_vec(),
                b"C".to_vec()
            ]
        );
    }

    #[test]
    fn widths_follow_the_font_matrix() {
        let glyphs: &[(&str, &[u8])] = &[("A", &[139, 247, 0, 13, 14])];
        let facts = read(&program(glyphs)).unwrap();
        assert_eq!(facts.widths, BTreeMap::from([(b"A".to_vec(), 108)]));
        // Glyph space of 2000 units per em; a real width truncates.
        let clear = "/FontMatrix [0.0005 0 0 0.0005 0 0] readonly def\n";
        let facts = read(&program_with(clear, glyphs)).unwrap();
        assert_eq!(facts.widths, BTreeMap::from([(b"A".to_vec(), 54)]));
    }

    #[test]
    fn built_in_encodings() {
        let glyphs: &[(&str, &[u8])] = &[("A", &[139, 139, 13, 14])];
        let encoding = |clear: &str| read(&program_with(clear, glyphs)).unwrap().encoding;
        assert!(encoding("").is_empty());
        let standard = encoding("/Encoding StandardEncoding def\n");
        assert_eq!(standard.len(), 256);
        assert_eq!(standard[&65], b"A".to_vec());
        assert_eq!(standard[&1], b".notdef".to_vec());
        // `n array`, filled by a for loop and by puts; entries left null
        // are "".
        let filled = encoding(
            "/Encoding 256 array\n0 1 254 {1 index exch /.notdef put} for\n\
             dup 65 /A put\ndup 66 /B put\nreadonly def\n",
        );
        assert_eq!(filled.len(), 256);
        assert_eq!(filled[&65], b"A".to_vec());
        assert_eq!(filled[&66], b"B".to_vec());
        assert_eq!(filled[&67], b".notdef".to_vec());
        assert_eq!(filled[&255], b"".to_vec());
        // A literal array; a comment and a string do not disturb it.
        let literal = encoding("% /Encoding StandardEncoding\n(x\\)) /Encoding [/A 1 /B] def\n");
        assert_eq!(
            literal,
            BTreeMap::from([(0, b"A".to_vec()), (1, b"".to_vec()), (2, b"B".to_vec())])
        );
    }

    #[test]
    fn programs_without_charstrings_do_not_read() {
        assert_eq!(read(b"%!PS no encryption"), Err("no eexec section"));
        let mut data = b"currentfile eexec ".to_vec();
        data.extend(encrypt(
            b"/Private 1 dict begin end closefile",
            EEXEC_KEY,
            4,
        ));
        assert_eq!(read(&data), Err("the Type 1 program has no charstrings"));
    }
}
