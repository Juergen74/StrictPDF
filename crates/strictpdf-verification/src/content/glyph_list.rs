//! The Adobe Glyph List, for glyph names in encodings (ISO 19005-3
//! §6.2.11.6).

use super::glyph_list_names::NAMES;

/// Whether `name` is a glyph name of the Adobe Glyph List 2.0. As in
/// veraPDF's `AdobeGlyphList`, `.notdef` counts as listed.
pub fn in_adobe_glyph_list(name: &[u8]) -> bool {
    name == b".notdef"
        || NAMES
            .binary_search_by(|listed| listed.as_bytes().cmp(name))
            .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted() {
        assert!(NAMES.windows(2).all(|w| w[0].as_bytes() < w[1].as_bytes()));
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
