//! The Adobe Glyph List, for glyph names in encodings (ISO 19005-3
//! §6.2.11.6).

use super::glyph_list_names::NAMES;

/// Whether `name` is a glyph name of the Adobe Glyph List 2.0. As in
/// veraPDF's `AdobeGlyphList`, `.notdef` counts as listed.
pub fn in_adobe_glyph_list(name: &[u8]) -> bool {
    unicode(name).is_some()
}

/// The (first) Unicode code point the list gives `name`; `.notdef` has
/// U+0000, as in veraPDF's copy.
pub(crate) fn unicode(name: &[u8]) -> Option<u32> {
    if name == b".notdef" {
        return Some(0);
    }
    NAMES
        .binary_search_by(|(listed, _)| listed.as_bytes().cmp(name))
        .ok()
        .map(|i| NAMES[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted() {
        assert!(
            NAMES
                .windows(2)
                .all(|w| w[0].0.as_bytes() < w[1].0.as_bytes())
        );
    }

    #[test]
    fn code_points() {
        assert_eq!(unicode(b"A"), Some(0x41));
        assert_eq!(unicode(b"Euro"), Some(0x20AC));
        assert_eq!(unicode(b".notdef"), Some(0));
        assert_eq!(unicode(b"g12"), None);
    }

    #[test]
    fn listed_names() {
        for name in ["A", "zukatakana", "Euro", "afii10017", ".notdef", "space"] {
            assert!(in_adobe_glyph_list(name.as_bytes()), "{name}");
        }
        for name in ["uni0041", "g12", "", "a.sc", "Space"] {
            assert!(!in_adobe_glyph_list(name.as_bytes()), "{name}");
        }
    }
}
