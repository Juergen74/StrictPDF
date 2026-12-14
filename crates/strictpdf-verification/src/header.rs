//! The file header (ISO 32000-1 §7.5.2), read from the bytes alone so that
//! it is known even when the rest of the file cannot be parsed.

use strictpdf_core::{ByteSpan, IncompleteReason, Provenance};

use crate::Facts;

/// What the first bytes of the file say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum HeaderFact {
    /// `%PDF-` and a `digit.digit` version at byte 0.
    Declared {
        major: u8,
        minor: u8,
        /// The version is directly followed by CR or LF, ending the line.
        line_ends: bool,
    },
    /// The file does not start with `%PDF-digit.digit`.
    NotAtStart,
}

/// The header fact, with the span of the bytes it was read from.
pub(crate) fn collect(input: &[u8]) -> Facts<HeaderFact> {
    let at = |end: usize| Provenance::at(ByteSpan { start: 0, end });
    let Some(head) = input.get(..8) else {
        if b"%PDF-".starts_with(input.get(..5).unwrap_or(input)) {
            // A prefix of a header and then the end of the file: whether
            // a header was meant cannot be decided.
            return Facts::unknown(IncompleteReason::Malformed {
                at: at(input.len()),
                detail: "file ends inside the header",
            });
        }
        return Facts::one(HeaderFact::NotAtStart, at(input.len().min(5)));
    };
    match *head {
        [b'%', b'P', b'D', b'F', b'-', major, b'.', minor]
            if major.is_ascii_digit() && minor.is_ascii_digit() =>
        {
            let line_ends = match input.get(8) {
                Some(b'\r' | b'\n') => true,
                Some(_) => false,
                None => {
                    return Facts::unknown(IncompleteReason::Malformed {
                        at: at(8),
                        detail: "file ends after the header version",
                    });
                }
            };
            Facts::one(
                HeaderFact::Declared {
                    major: major - b'0',
                    minor: minor - b'0',
                    line_ends,
                },
                at(8),
            )
        }
        _ => Facts::one(HeaderFact::NotAtStart, at(8)),
    }
}
