//! Object parser: tokens to [`Value`]s, including `n g R` references.

use strictpdf_core::{ByteSpan, ObjRef};

use crate::error::{SyntaxError, SyntaxErrorKind as Kind};
use crate::lexer::{Lexer, LexerLimits, Token, TokenKind};
use crate::object::{Dictionary, DictionaryEntry, Number, PdfString, Value, ValueKind};

/// Absolute ceiling on container nesting, whatever the configured limit, so
/// that recursion depth is always bounded.
pub const HARD_DEPTH_LIMIT: usize = 128;

/// Limits for parsing one fragment of objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ObjectLimits {
    /// Largest input [`Parser::new`] accepts: a fragment parsed as a whole,
    /// such as an object stream's member area. Not a file-size limit: the
    /// cursors that read single objects out of a whole file do not apply
    /// it, and each object is bounded by `StructureLimits::object_bytes`.
    pub input_bytes: usize,
    /// Container and literal-string nesting; capped at [`HARD_DEPTH_LIMIT`].
    pub depth: usize,
    /// Total values in the fragment, nested ones included.
    pub values: usize,
    pub dictionary_entries: usize,
    pub array_entries: usize,
    pub string_bytes: usize,
    pub token_bytes: usize,
}

impl Default for ObjectLimits {
    fn default() -> Self {
        Self {
            input_bytes: 16 * 1024 * 1024,
            depth: 64,
            values: 100_000,
            dictionary_entries: 10_000,
            array_entries: 100_000,
            string_bytes: 1024 * 1024,
            token_bytes: 4 * 1024 * 1024,
        }
    }
}

impl ObjectLimits {
    fn lexer(self) -> LexerLimits {
        LexerLimits {
            token_bytes: self.token_bytes,
            string_bytes: self.string_bytes,
            string_depth: self.depth,
        }
    }
}

/// Parses every value in `input`. Fails on the first problem; never returns
/// a partial result.
pub fn parse_values(input: &[u8], limits: ObjectLimits) -> Result<Vec<Value>, SyntaxError> {
    Parser::new(input, limits)?.parse_all()
}

/// A streaming object parser over one input.
#[derive(Debug, Clone)]
pub struct Parser<'a> {
    lexer: Lexer<'a>,
    limits: ObjectLimits,
    values: usize,
    references: bool,
}

impl<'a> Parser<'a> {
    pub fn new(input: &'a [u8], mut limits: ObjectLimits) -> Result<Self, SyntaxError> {
        if input.len() > limits.input_bytes {
            return Err(SyntaxError::new(
                Kind::ResourceLimit,
                0,
                "input length limit exceeded",
            ));
        }
        limits.depth = limits.depth.min(HARD_DEPTH_LIMIT);
        Ok(Self {
            lexer: Lexer::new(input, limits.lexer()),
            limits,
            values: 0,
            references: true,
        })
    }

    /// A cursor over a whole file, for reading one object or keyword at an
    /// offset. `limits.input_bytes` is not applied: the file's length is no
    /// parse limit, and callers bound what they read per object.
    pub(crate) fn over_file(input: &'a [u8], mut limits: ObjectLimits) -> Self {
        limits.input_bytes = usize::MAX;
        limits.depth = limits.depth.min(HARD_DEPTH_LIMIT);
        Self {
            lexer: Lexer::new(input, limits.lexer()),
            limits,
            values: 0,
            references: true,
        }
    }

    /// A parser that reads `n g R` as two numbers and a keyword, as content
    /// streams require (ISO 32000-1 §7.8.2: no indirect references there).
    pub fn without_references(mut self) -> Self {
        self.references = false;
        self
    }

    /// Starts a fresh value count, for callers that parse a long sequence
    /// of independent values (content operands) under one limit each.
    pub fn reset_value_count(&mut self) {
        self.values = 0;
    }

    pub fn position(&self) -> usize {
        self.lexer.position()
    }

    pub fn seek(&mut self, offset: usize) -> Result<(), SyntaxError> {
        self.lexer.seek(offset)
    }

    /// The next raw token, for callers that parse structure keywords
    /// (`obj`, `stream`, `xref`) themselves.
    pub fn next_token(&mut self) -> Result<Option<Token>, SyntaxError> {
        self.lexer.next()
    }

    /// Parses one value starting with an already-read token.
    pub fn parse_token(&mut self, token: Token) -> Result<Value, SyntaxError> {
        self.value(token, 0)
    }

    /// Parses the next value, or returns `None` at end of input.
    pub fn next_value(&mut self) -> Result<Option<Value>, SyntaxError> {
        match self.lexer.next()? {
            Some(token) => self.value(token, 0).map(Some),
            None => Ok(None),
        }
    }

    pub fn parse_all(mut self) -> Result<Vec<Value>, SyntaxError> {
        let mut values = Vec::new();
        while let Some(value) = self.next_value()? {
            reserve(
                &mut values,
                value.span.start,
                "parser value allocation failed",
            )?;
            values.push(value);
        }
        Ok(values)
    }

    fn span(&self, start: usize, end: usize) -> ByteSpan {
        ByteSpan::new(start, end).unwrap_or(ByteSpan { start, end: start })
    }

    fn value(&mut self, token: Token, depth: usize) -> Result<Value, SyntaxError> {
        if self.values >= self.limits.values {
            return Err(SyntaxError::new(
                Kind::ResourceLimit,
                token.span.start,
                "value count limit exceeded",
            ));
        }
        self.values += 1;
        let start = token.span.start;
        let mut end = token.span.end;
        let kind = match token.kind {
            TokenKind::Integer(spelling) => match self.reference(&spelling, token.span)? {
                Some((reference, reference_end)) => {
                    end = reference_end;
                    ValueKind::Reference(reference)
                }
                None => ValueKind::Integer(Number::new(spelling)),
            },
            TokenKind::Real(spelling) => {
                // A real followed by an integer and R is not a valid reference.
                if self.reference(&spelling, token.span)?.is_some() {
                    return Err(SyntaxError::new(
                        Kind::InvalidReference,
                        start,
                        "reference object number is not an integer",
                    ));
                }
                ValueKind::Real(Number::new(spelling))
            }
            TokenKind::Name(name) => ValueKind::Name(name),
            TokenKind::String { bytes, form } => ValueKind::String(PdfString { bytes, form }),
            TokenKind::Keyword(keyword) => match keyword.as_slice() {
                b"true" => ValueKind::Boolean(true),
                b"false" => ValueKind::Boolean(false),
                b"null" => ValueKind::Null,
                b"R" => {
                    return Err(SyntaxError::new(
                        Kind::InvalidReference,
                        start,
                        "reference marker without two integer operands",
                    ));
                }
                b"obj" | b"endobj" | b"stream" | b"endstream" | b"xref" | b"trailer"
                | b"startxref" => {
                    return Err(SyntaxError::new(
                        Kind::UnsupportedSyntax,
                        start,
                        "structural keyword belongs to a later parser stage",
                    ));
                }
                _ => {
                    return Err(SyntaxError::new(
                        Kind::InvalidToken,
                        start,
                        "unknown object keyword",
                    ));
                }
            },
            TokenKind::ArrayOpen => {
                self.check_depth(depth, start)?;
                let (items, close) = self
                    .array(depth + 1)
                    .map_err(|e| e.in_container(start, self.lexer.position()))?;
                end = close;
                ValueKind::Array(items)
            }
            TokenKind::DictionaryOpen => {
                self.check_depth(depth, start)?;
                let (entries, close) = self
                    .dictionary(depth + 1)
                    .map_err(|e| e.in_container(start, self.lexer.position()))?;
                end = close;
                ValueKind::Dictionary(Dictionary { entries })
            }
            TokenKind::ArrayClose | TokenKind::DictionaryClose | TokenKind::Delimiter(_) => {
                return Err(SyntaxError::new(
                    Kind::InvalidToken,
                    start,
                    "unexpected delimiter",
                ));
            }
        };
        Ok(Value {
            span: self.span(start, end),
            kind,
        })
    }

    fn check_depth(&self, depth: usize, offset: usize) -> Result<(), SyntaxError> {
        if depth >= self.limits.depth {
            Err(SyntaxError::new(
                Kind::NestingLimit,
                offset,
                "container nesting limit exceeded",
            ))
        } else {
            Ok(())
        }
    }

    fn array(&mut self, depth: usize) -> Result<(Vec<Value>, usize), SyntaxError> {
        let mut items = Vec::new();
        loop {
            let token = self.lexer.next()?.ok_or_else(|| {
                SyntaxError::new(
                    Kind::UnterminatedArray,
                    self.lexer.position(),
                    "unterminated array",
                )
            })?;
            if token.kind == TokenKind::ArrayClose {
                return Ok((items, token.span.end));
            }
            if items.len() >= self.limits.array_entries {
                return Err(SyntaxError::new(
                    Kind::ResourceLimit,
                    token.span.start,
                    "array entry limit exceeded",
                ));
            }
            let offset = token.span.start;
            let value = self.value(token, depth)?;
            reserve(&mut items, offset, "parser array allocation failed")?;
            items.push(value);
        }
    }

    fn dictionary(&mut self, depth: usize) -> Result<(Vec<DictionaryEntry>, usize), SyntaxError> {
        let mut entries = Vec::new();
        loop {
            let token = self.lexer.next()?.ok_or_else(|| {
                SyntaxError::new(
                    Kind::UnterminatedDictionary,
                    self.lexer.position(),
                    "unterminated dictionary",
                )
            })?;
            if token.kind == TokenKind::DictionaryClose {
                return Ok((entries, token.span.end));
            }
            let TokenKind::Name(key) = token.kind else {
                return Err(SyntaxError::new(
                    Kind::InvalidDictionaryKey,
                    token.span.start,
                    "dictionary key must be a name",
                ));
            };
            if entries.len() >= self.limits.dictionary_entries {
                return Err(SyntaxError::new(
                    Kind::ResourceLimit,
                    token.span.start,
                    "dictionary entry limit exceeded",
                ));
            }
            let value_token = self.lexer.next()?.ok_or_else(|| {
                SyntaxError::new(
                    Kind::MissingDictionaryValue,
                    self.lexer.position(),
                    "missing dictionary value",
                )
            })?;
            if value_token.kind == TokenKind::DictionaryClose {
                return Err(SyntaxError::new(
                    Kind::MissingDictionaryValue,
                    value_token.span.start,
                    "missing dictionary value",
                ));
            }
            let value = self.value(value_token, depth)?;
            reserve(
                &mut entries,
                token.span.start,
                "parser dictionary allocation failed",
            )?;
            entries.push(DictionaryEntry {
                key,
                key_span: token.span,
                value,
            });
        }
    }

    /// Looks ahead for `<integer> R` after a number. Returns the reference and
    /// the end of `R`, consuming the lookahead only on success.
    fn reference(
        &mut self,
        first: &[u8],
        first_span: ByteSpan,
    ) -> Result<Option<(ObjRef, usize)>, SyntaxError> {
        if !self.references {
            return Ok(None);
        }
        let mut look = self.lexer.clone();
        let Some(second) = lookahead(&mut look)? else {
            return Ok(None);
        };
        let second_spelling = match &second.kind {
            TokenKind::Integer(bytes) | TokenKind::Real(bytes) => bytes,
            _ => return Ok(None),
        };
        let Some(third) = lookahead(&mut look)? else {
            return Ok(None);
        };
        if !matches!(&third.kind, TokenKind::Keyword(k) if k == b"R") {
            return Ok(None);
        }
        if second.span.start == first_span.end || third.span.start == second.span.end {
            return Err(SyntaxError::new(
                Kind::InvalidReference,
                first_span.start,
                "reference components require separation",
            ));
        }
        if !matches!(second.kind, TokenKind::Integer(_)) || first.contains(&b'.') {
            return Err(SyntaxError::new(
                Kind::InvalidReference,
                first_span.start,
                "reference components must be integers",
            ));
        }
        let object = reference_number(first, first_span.start)?;
        let generation = reference_number(second_spelling, second.span.start)?;
        if object == 0 {
            return Err(SyntaxError::new(
                Kind::InvalidReference,
                first_span.start,
                "reference object number must be positive",
            ));
        }
        let (Ok(object), Ok(generation)) = (u32::try_from(object), u16::try_from(generation))
        else {
            return Err(SyntaxError::new(
                Kind::UnsupportedSyntax,
                first_span.start,
                "reference number exceeds supported range",
            ));
        };
        self.lexer = look;
        Ok(Some((ObjRef::new(object, generation), third.span.end)))
    }
}

/// Lookahead treats lexical errors as "not a reference" (the error will be
/// reported when the token is parsed for real), except allocation failures.
fn lookahead(look: &mut Lexer<'_>) -> Result<Option<Token>, SyntaxError> {
    match look.next() {
        Ok(token) => Ok(token),
        Err(error) if error.is_allocation_failure() => Err(error),
        Err(_) => Ok(None),
    }
}

fn reference_number(spelling: &[u8], offset: usize) -> Result<u64, SyntaxError> {
    let negative = spelling.first() == Some(&b'-');
    let digits = spelling
        .strip_prefix(b"+")
        .or_else(|| spelling.strip_prefix(b"-"))
        .unwrap_or(spelling);
    let mut value = 0u64;
    for &digit in digits {
        value = value
            .checked_mul(10)
            .and_then(|n| n.checked_add(u64::from(digit.wrapping_sub(b'0'))))
            .ok_or_else(|| {
                SyntaxError::new(
                    Kind::UnsupportedSyntax,
                    offset,
                    "reference number exceeds supported range",
                )
            })?;
    }
    if negative && value != 0 {
        return Err(SyntaxError::new(
            Kind::InvalidReference,
            offset,
            "reference number must not be negative",
        ));
    }
    Ok(value)
}

fn reserve<T>(values: &mut Vec<T>, offset: usize, detail: &'static str) -> Result<(), SyntaxError> {
    values
        .try_reserve(1)
        .map_err(|_| SyntaxError::allocation(offset, detail))
}
