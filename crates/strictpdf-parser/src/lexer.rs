//! PDF tokenizer (ISO 32000-1 §7.2, §7.3).
//!
//! Byte-oriented and strict: anything outside the grammar is an error, never
//! silently repaired. Every token carries its exact source span.

use strictpdf_core::ByteSpan;

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};

/// How a string token was written. Kept because some consumers (for example
/// conformance checks on hexadecimal strings) need the source form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StringForm {
    Literal,
    /// `odd_digits` is true when the last digit was implicitly padded with 0.
    /// `non_hex` counts the characters between the delimiters that are
    /// neither whitespace nor hexadecimal digits; they are skipped, as
    /// veraPDF and common readers do, so that a conformance check can
    /// report them (ISO 32000-1 §7.3.4.3 allows only digits and
    /// whitespace).
    Hex {
        odd_digits: bool,
        non_hex: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    /// Exact source spelling, sign included.
    Integer(Vec<u8>),
    /// Exact source spelling, sign included.
    Real(Vec<u8>),
    /// Decoded name bytes, without the leading `/`.
    Name(Vec<u8>),
    /// Decoded string bytes.
    String {
        bytes: Vec<u8>,
        form: StringForm,
    },
    /// Any other run of regular characters (`true`, `obj`, `R`, operators).
    Keyword(Vec<u8>),
    ArrayOpen,
    ArrayClose,
    DictionaryOpen,
    DictionaryClose,
    /// A lone `)`, `>`, `{` or `}`.
    Delimiter(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: ByteSpan,
}

/// Size limits applied while tokenizing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LexerLimits {
    /// Maximum source length of one token.
    pub token_bytes: usize,
    /// Maximum decoded length of one string.
    pub string_bytes: usize,
    /// Maximum parenthesis nesting inside a literal string.
    pub string_depth: usize,
}

impl Default for LexerLimits {
    fn default() -> Self {
        Self {
            token_bytes: 4 * 1024 * 1024,
            string_bytes: 1024 * 1024,
            string_depth: 64,
        }
    }
}

/// White-space characters (ISO 32000-1 Table 1).
pub fn is_whitespace(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

/// Delimiter characters (ISO 32000-1 Table 2).
pub fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// Regular characters: neither white space nor delimiters.
pub fn is_regular(byte: u8) -> bool {
    !is_whitespace(byte) && !is_delimiter(byte)
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    input: &'a [u8],
    pos: usize,
    limits: LexerLimits,
}

impl<'a> Lexer<'a> {
    pub fn new(input: &'a [u8], limits: LexerLimits) -> Self {
        Self {
            input,
            pos: 0,
            limits,
        }
    }

    pub fn input(&self) -> &'a [u8] {
        self.input
    }

    /// Current offset: the byte after the last token.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Moves to `offset`, which must lie within the input.
    pub fn seek(&mut self, offset: usize) -> Result<(), SyntaxError> {
        if offset > self.input.len() {
            return Err(SyntaxError::new(
                Kind::InvalidOffset,
                self.input.len(),
                "offset outside input",
            ));
        }
        self.pos = offset;
        Ok(())
    }

    /// Skips white space and comments.
    pub fn skip_whitespace_and_comments(&mut self) {
        while let Some(&byte) = self.input.get(self.pos) {
            if is_whitespace(byte) {
                self.pos += 1;
            } else if byte == b'%' {
                self.pos += 1;
                while let Some(&c) = self.input.get(self.pos) {
                    if c == b'\r' || c == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn span(&self, start: usize) -> ByteSpan {
        ByteSpan::new(start, self.pos).unwrap_or(ByteSpan {
            start: self.pos,
            end: self.pos,
        })
    }

    /// Consumes one byte of the current token, enforcing the token length limit.
    fn advance(&mut self, start: usize) -> Result<Option<u8>, SyntaxError> {
        let Some(&byte) = self.input.get(self.pos) else {
            return Ok(None);
        };
        if self.pos - start >= self.limits.token_bytes {
            return Err(SyntaxError::new(
                Kind::ResourceLimit,
                self.pos,
                "token length limit exceeded",
            ));
        }
        self.pos += 1;
        Ok(Some(byte))
    }

    fn peek(&self) -> Option<u8> {
        self.input.get(self.pos).copied()
    }

    fn push(&self, out: &mut Vec<u8>, byte: u8) -> Result<(), SyntaxError> {
        out.try_reserve(1)
            .map_err(|_| SyntaxError::allocation(self.pos, "token allocation failed"))?;
        out.push(byte);
        Ok(())
    }

    fn push_string(&self, out: &mut Vec<u8>, byte: u8) -> Result<(), SyntaxError> {
        if out.len() >= self.limits.string_bytes {
            return Err(SyntaxError::new(
                Kind::ResourceLimit,
                self.pos,
                "decoded string length limit exceeded",
            ));
        }
        self.push(out, byte)
    }

    fn copy(&self, bytes: &[u8]) -> Result<Vec<u8>, SyntaxError> {
        let mut out = Vec::new();
        out.try_reserve_exact(bytes.len())
            .map_err(|_| SyntaxError::allocation(self.pos, "token allocation failed"))?;
        out.extend_from_slice(bytes);
        Ok(out)
    }

    /// Returns the next token, or `None` at end of input.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Token>, SyntaxError> {
        self.skip_whitespace_and_comments();
        let start = self.pos;
        let Some(first) = self.advance(start)? else {
            return Ok(None);
        };
        let kind = match first {
            b'[' => TokenKind::ArrayOpen,
            b']' => TokenKind::ArrayClose,
            b'<' if self.peek() == Some(b'<') => {
                self.advance(start)?;
                TokenKind::DictionaryOpen
            }
            b'>' if self.peek() == Some(b'>') => {
                self.advance(start)?;
                TokenKind::DictionaryClose
            }
            b'<' => self.hex_string(start)?,
            b'(' => TokenKind::String {
                bytes: self.literal_string(start)?,
                form: StringForm::Literal,
            },
            b'/' => TokenKind::Name(self.name(start)?),
            b')' | b'>' | b'{' | b'}' => TokenKind::Delimiter(first),
            _ => self.regular_run(start, first)?,
        };
        Ok(Some(Token {
            kind,
            span: self.span(start),
        }))
    }

    fn regular_run(&mut self, start: usize, first: u8) -> Result<TokenKind, SyntaxError> {
        while self.peek().is_some_and(is_regular) {
            self.advance(start)?;
        }
        let bytes = self.input.get(start..self.pos).unwrap_or_default();
        if !matches!(first, b'0'..=b'9' | b'+' | b'-' | b'.') {
            return Ok(TokenKind::Keyword(self.copy(bytes)?));
        }
        // ISO 32000-1 §7.3.3: optional sign, digits, at most one period, no exponent.
        let body = match first {
            b'+' | b'-' => bytes.get(1..).unwrap_or_default(),
            _ => bytes,
        };
        let digits = body.iter().filter(|b| b.is_ascii_digit()).count();
        let dots = body.iter().filter(|b| **b == b'.').count();
        if digits == 0 || dots > 1 || !body.iter().all(|b| b.is_ascii_digit() || *b == b'.') {
            return Err(SyntaxError::new(
                Kind::InvalidNumber,
                start,
                "invalid PDF number",
            ));
        }
        let spelling = self.copy(bytes)?;
        Ok(if dots == 0 {
            TokenKind::Integer(spelling)
        } else {
            TokenKind::Real(spelling)
        })
    }

    fn name(&mut self, start: usize) -> Result<Vec<u8>, SyntaxError> {
        let mut out = Vec::new();
        while self.peek().is_some_and(is_regular) {
            let Some(byte) = self.advance(start)? else {
                break;
            };
            if byte != b'#' {
                self.push(&mut out, byte)?;
                continue;
            }
            let escape = self.pos - 1;
            let pair = self.peek().zip(self.input.get(self.pos + 1).copied());
            let Some((high, low)) = pair else {
                return Err(SyntaxError::new(
                    Kind::InvalidNameEscape,
                    escape,
                    "incomplete name escape",
                ));
            };
            let Some(value) = hex_value(high).zip(hex_value(low)).map(|(h, l)| h * 16 + l) else {
                return Err(SyntaxError::new(
                    Kind::InvalidNameEscape,
                    escape,
                    "invalid name escape",
                ));
            };
            self.advance(start)?;
            self.advance(start)?;
            if value == 0 {
                return Err(SyntaxError::new(
                    Kind::InvalidNameEscape,
                    escape,
                    "null byte in name",
                ));
            }
            self.push(&mut out, value)?;
        }
        Ok(out)
    }

    fn literal_string(&mut self, start: usize) -> Result<Vec<u8>, SyntaxError> {
        let mut out = Vec::new();
        let mut depth = 1usize;
        if depth > self.limits.string_depth {
            return Err(SyntaxError::new(
                Kind::NestingLimit,
                start,
                "string nesting limit exceeded",
            ));
        }
        while let Some(byte) = self.advance(start)? {
            match byte {
                b'(' => {
                    depth += 1;
                    if depth > self.limits.string_depth {
                        return Err(SyntaxError::new(
                            Kind::NestingLimit,
                            self.pos - 1,
                            "string nesting limit exceeded",
                        ));
                    }
                    self.push_string(&mut out, byte)?;
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(out);
                    }
                    self.push_string(&mut out, byte)?;
                }
                b'\\' => {
                    let Some(escaped) = self.advance(start)? else {
                        return Err(SyntaxError::new(
                            Kind::UnterminatedString,
                            start,
                            "string ends after backslash",
                        ));
                    };
                    let value = match escaped {
                        b'n' => Some(b'\n'),
                        b'r' => Some(b'\r'),
                        b't' => Some(b'\t'),
                        b'b' => Some(8),
                        b'f' => Some(12),
                        // Line continuation: backslash + EOL produces nothing.
                        b'\n' => None,
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.advance(start)?;
                            }
                            None
                        }
                        b'0'..=b'7' => {
                            let mut n = u16::from(escaped - b'0');
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(c @ b'0'..=b'7') => {
                                        self.advance(start)?;
                                        n = n * 8 + u16::from(c - b'0');
                                    }
                                    _ => break,
                                }
                            }
                            // High-order overflow is ignored (§7.3.4.2).
                            Some((n & 0xff) as u8)
                        }
                        // An unknown escape keeps the character, drops the backslash.
                        other => Some(other),
                    };
                    if let Some(value) = value {
                        self.push_string(&mut out, value)?;
                    }
                }
                b'\r' => {
                    // Any unescaped EOL is read as a single line feed.
                    if self.peek() == Some(b'\n') {
                        self.advance(start)?;
                    }
                    self.push_string(&mut out, b'\n')?;
                }
                other => self.push_string(&mut out, other)?,
            }
        }
        Err(SyntaxError::new(
            Kind::UnterminatedString,
            start,
            "unterminated literal string",
        ))
    }

    fn hex_string(&mut self, start: usize) -> Result<TokenKind, SyntaxError> {
        let mut out = Vec::new();
        let mut high = None;
        let mut non_hex = 0;
        while let Some(byte) = self.advance(start)? {
            if byte == b'>' {
                let odd_digits = high.is_some();
                if let Some(h) = high {
                    self.push_string(&mut out, h * 16)?;
                }
                return Ok(TokenKind::String {
                    bytes: out,
                    form: StringForm::Hex {
                        odd_digits,
                        non_hex,
                    },
                });
            }
            if is_whitespace(byte) {
                continue;
            }
            let Some(n) = hex_value(byte) else {
                non_hex += 1;
                continue;
            };
            match high.take() {
                Some(h) => self.push_string(&mut out, h * 16 + n)?,
                None => high = Some(n),
            }
        }
        Err(SyntaxError::new(
            Kind::UnterminatedString,
            start,
            "unterminated hexadecimal string",
        ))
    }
}
