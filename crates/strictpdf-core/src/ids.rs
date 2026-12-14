use std::fmt;

/// An indirect object reference: object number and generation.
///
/// ISO 32000-1 §7.3.10. Object numbers are positive and generations fit in
/// five decimal digits; the parser rejects anything outside these ranges, so
/// the narrow integer types here are a guarantee, not a truncation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjRef {
    pub num: u32,
    pub generation: u16,
}

impl ObjRef {
    pub const fn new(num: u32, generation: u16) -> Self {
        Self { num, generation }
    }
}

impl fmt::Display for ObjRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} R", self.num, self.generation)
    }
}

/// A physical revision of the file: 0 is the original body, `n` is the
/// `n`th incremental update, counted from the start of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RevisionId(pub u32);

/// A half-open byte range `start..end` in the original input.
///
/// Offsets are `usize` because StrictPDF always works on an in-memory slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ByteSpan {
    pub start: usize,
    pub end: usize,
}

impl ByteSpan {
    /// Returns `None` unless `start <= end`.
    pub const fn new(start: usize, end: usize) -> Option<Self> {
        if start <= end {
            Some(Self { start, end })
        } else {
            None
        }
    }

    /// Returns `None` unless the span lies within an input of `input_len` bytes.
    pub const fn within(start: usize, end: usize, input_len: usize) -> Option<Self> {
        if start <= end && end <= input_len {
            Some(Self { start, end })
        } else {
            None
        }
    }

    pub const fn len(self) -> usize {
        self.end - self.start
    }

    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }

    pub const fn contains(self, offset: usize) -> bool {
        self.start <= offset && offset < self.end
    }

    /// The bytes this span covers, or `None` if it lies outside `input`.
    pub fn slice(self, input: &[u8]) -> Option<&[u8]> {
        input.get(self.start..self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_reject_inverted_and_out_of_range_bounds() {
        assert_eq!(ByteSpan::new(3, 2), None);
        assert_eq!(ByteSpan::within(0, 5, 4), None);
        let span = ByteSpan::within(1, 3, 4).unwrap();
        assert_eq!(span.len(), 2);
        assert!(span.contains(1) && span.contains(2) && !span.contains(3));
        assert_eq!(span.slice(b"abcd"), Some(&b"bc"[..]));
        assert_eq!(ByteSpan::new(2, 9).unwrap().slice(b"abcd"), None);
        assert!(ByteSpan::new(4, 4).unwrap().is_empty());
    }

    #[test]
    fn object_references_display_in_pdf_syntax() {
        assert_eq!(ObjRef::new(12, 0).to_string(), "12 0 R");
    }
}
