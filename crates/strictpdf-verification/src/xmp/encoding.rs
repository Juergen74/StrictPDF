//! Character encodings of XMP packets (XML 1.0 Appendix F).
//!
//! The packet is read twice at most, as veraPDF's XMP parser does: first
//! strictly, honouring the XML declaration; if that text is not well-formed,
//! again leniently, with stray bytes of UTF-8 text taken as Windows-1252,
//! ASCII control characters replaced by spaces and the declaration ignored.

/// Decoded text and the name of the encoding it was read in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text {
    pub text: String,
    pub encoding: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Strict {
    Text(Text),
    /// The bytes do not decode in the encoding they claim.
    Invalid,
    /// An encoding StrictPDF does not decode, by name.
    Unsupported(String),
}

/// The encoding the first bytes show (with or without a byte-order mark).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    /// UTF-8, or another encoding that keeps ASCII: the declaration decides.
    Ascii {
        bom: bool,
    },
    Utf16 {
        big_endian: bool,
        bom: bool,
    },
    Other(&'static str),
}

fn family(bytes: &[u8]) -> Family {
    match bytes {
        [0xEF, 0xBB, 0xBF, ..] => Family::Ascii { bom: true },
        [0x00, 0x00, 0xFE, 0xFF, ..] | [0xFF, 0xFE, 0x00, 0x00, ..] => Family::Other("UTF-32"),
        [0x00, 0x00, 0x00, 0x3C, ..] | [0x3C, 0x00, 0x00, 0x00, ..] => Family::Other("UTF-32"),
        [0xFE, 0xFF, ..] => Family::Utf16 {
            big_endian: true,
            bom: true,
        },
        [0xFF, 0xFE, ..] => Family::Utf16 {
            big_endian: false,
            bom: true,
        },
        [0x00, 0x3C, 0x00, 0x3F, ..] => Family::Utf16 {
            big_endian: true,
            bom: false,
        },
        [0x3C, 0x00, 0x3F, 0x00, ..] => Family::Utf16 {
            big_endian: false,
            bom: false,
        },
        [0x4C, 0x6F, 0xA7, 0x94, ..] => Family::Other("EBCDIC"),
        _ => Family::Ascii { bom: false },
    }
}

/// Reads `bytes` as an XML parser does on its first attempt.
pub(crate) fn strict(bytes: &[u8]) -> Strict {
    match family(bytes) {
        Family::Other(name) => Strict::Unsupported(name.to_owned()),
        Family::Utf16 { big_endian, bom } => {
            let body = if bom { &bytes[2..] } else { bytes };
            match utf16(body, big_endian, false) {
                Some(text) => match super::xml::declared_encoding(&text) {
                    Some(name) if !name.to_ascii_uppercase().starts_with("UTF-16") => {
                        Strict::Invalid
                    }
                    _ => Strict::Text(Text {
                        text,
                        encoding: if big_endian { "UTF-16BE" } else { "UTF-16LE" },
                    }),
                },
                None => Strict::Invalid,
            }
        }
        Family::Ascii { bom } => {
            let body = if bom { &bytes[3..] } else { bytes };
            let head: String = body.iter().take(256).map(|b| char::from(*b)).collect();
            let declared = super::xml::declared_encoding(&head);
            let name = declared.as_deref().map(str::to_ascii_uppercase);
            let decoded = match name.as_deref() {
                None | Some("UTF-8" | "UTF8") => std::str::from_utf8(body)
                    .ok()
                    .map(|t| (t.to_owned(), "UTF-8")),
                Some(_) if bom => return Strict::Invalid,
                Some(
                    "ISO-8859-1" | "ISO_8859-1" | "LATIN1" | "L1" | "ISO8859_1" | "ISO-IR-100",
                ) => Some((body.iter().map(|b| char::from(*b)).collect(), "ISO-8859-1")),
                Some("US-ASCII" | "ASCII") => body
                    .is_ascii()
                    .then(|| (body.iter().map(|b| char::from(*b)).collect(), "US-ASCII")),
                Some("WINDOWS-1252" | "CP1252") => body
                    .iter()
                    .map(|b| windows_1252(*b))
                    .collect::<Option<String>>()
                    .map(|t| (t, "windows-1252")),
                Some(name) if name.starts_with("UTF-16") => return Strict::Invalid,
                Some(_) => return Strict::Unsupported(declared.unwrap_or_default()),
            };
            match decoded {
                Some((text, encoding)) => Strict::Text(Text { text, encoding }),
                None => Strict::Invalid,
            }
        }
    }
}

/// Reads `bytes` as veraPDF's XMP parser does after a failed first attempt.
/// `None` for encodings StrictPDF does not decode.
pub(crate) fn lenient(bytes: &[u8]) -> Option<Text> {
    let (text, encoding) = match bytes {
        [0x00, 0x00, ..] | [0xFF, 0xFE, 0x00, 0x00, ..] | [_, 0x00, 0x00, 0x00, ..] => return None,
        [0x00, ..] => (utf16(bytes, true, true)?, "UTF-16BE"),
        [0xFE, 0xFF, rest @ ..] => (utf16(rest, true, true)?, "UTF-16BE"),
        [0xFF, 0xFE, rest @ ..] => (utf16(rest, false, true)?, "UTF-16LE"),
        [b, 0x00, ..] if *b < 0x80 => (utf16(bytes, false, true)?, "UTF-16LE"),
        _ => {
            let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            (latin1_repair(body), "UTF-8")
        }
    };
    Some(Text {
        text: fix_controls(&text),
        encoding,
    })
}

fn utf16(bytes: &[u8], big_endian: bool, lossy: bool) -> Option<String> {
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() && !lossy {
        return None;
    }
    let units = units.iter().map(|pair| {
        if big_endian {
            u16::from_be_bytes(*pair)
        } else {
            u16::from_le_bytes(*pair)
        }
    });
    if lossy {
        Some(
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{FFFD}'))
                .collect(),
        )
    } else {
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .ok()
    }
}

/// Valid UTF-8 sequences are kept; every other byte is read as
/// Windows-1252 (undefined positions become spaces).
fn latin1_repair(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(valid) => {
                out.push_str(valid);
                break;
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                // Only the first byte of a broken sequence is reread; the
                // rest start over, as in veraPDF's converter.
                let first = after.first().copied().unwrap_or(b' ');
                out.push(windows_1252(first).unwrap_or(' '));
                rest = after.get(1..).unwrap_or_default();
            }
        }
    }
    out
}

fn windows_1252(byte: u8) -> Option<char> {
    const HIGH: [Option<char>; 32] = [
        Some('€'),
        None,
        Some('‚'),
        Some('ƒ'),
        Some('„'),
        Some('…'),
        Some('†'),
        Some('‡'),
        Some('ˆ'),
        Some('‰'),
        Some('Š'),
        Some('‹'),
        Some('Œ'),
        None,
        Some('Ž'),
        None,
        None,
        Some('‘'),
        Some('’'),
        Some('“'),
        Some('”'),
        Some('•'),
        Some('–'),
        Some('—'),
        Some('˜'),
        Some('™'),
        Some('š'),
        Some('›'),
        Some('œ'),
        None,
        Some('ž'),
        Some('Ÿ'),
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => Some(char::from(byte)),
    }
}

fn is_control(c: u32) -> bool {
    (c <= 0x1F || c == 0x7F) && !matches!(c, 0x09 | 0x0A | 0x0D)
}

/// Replaces ASCII control characters, and character references to them,
/// by spaces.
fn fix_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '&'
            && let Some(len) = control_reference(rest)
        {
            out.push(' ');
            rest = &rest[len..];
            continue;
        }
        out.push(if is_control(u32::from(c)) { ' ' } else { c });
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The length of a `&#N;` or `&#xH;` reference to a control character.
fn control_reference(text: &str) -> Option<usize> {
    let body = text.strip_prefix("&#")?;
    let (digits, radix, max, skip) = match body.strip_prefix('x') {
        Some(hex) => (hex, 16, 4, 3),
        None => (body, 10, 5, 2),
    };
    let end = digits.find(';')?;
    let number = &digits[..end];
    if number.is_empty() || number.len() > max || !number.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let value = u32::from_str_radix(number, radix).ok()?;
    is_control(value).then_some(skip + end + 1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn strict_reading_follows_the_declaration() {
        let text = |bytes: &[u8]| match strict(bytes) {
            Strict::Text(t) => (t.text, t.encoding),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(b"<a/>"), ("<a/>".to_owned(), "UTF-8"));
        assert_eq!(text(b"\xEF\xBB\xBF<a/>").1, "UTF-8");
        assert_eq!(
            text(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>\xE9</a>").1,
            "ISO-8859-1"
        );
        assert_eq!(
            text(b"\xFF\xFE<\0a\0/\0>\0"),
            ("<a/>".to_owned(), "UTF-16LE")
        );
        assert_eq!(strict(b"<a>\xE9</a>"), Strict::Invalid);
        assert_eq!(
            strict(b"<?xml version='1.0' encoding='Shift_JIS'?><a/>"),
            Strict::Unsupported("Shift_JIS".to_owned())
        );
    }

    #[test]
    fn lenient_reading_repairs_bytes_and_controls() {
        let t = lenient(b"<a>\xE9\x01&#x1F;&#65;</a>").unwrap();
        assert_eq!(t.text, "<a>\u{e9}  &#65;</a>");
        assert_eq!(t.encoding, "UTF-8");
        assert_eq!(lenient(b"<a>\xC3\xA9</a>").unwrap().text, "<a>\u{e9}</a>");
    }
}
