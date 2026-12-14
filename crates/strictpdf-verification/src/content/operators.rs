//! The content stream operators of ISO 32000-1 Annex A (Table A.1).

/// Every operator ISO 32000-1 defines, sorted for binary search.
const DEFINED: [&[u8]; 73] = [
    b"\"", b"'", b"B", b"B*", b"BDC", b"BI", b"BMC", b"BT", b"BX", b"CS", b"DP", b"Do", b"EI",
    b"EMC", b"ET", b"EX", b"F", b"G", b"ID", b"J", b"K", b"M", b"MP", b"Q", b"RG", b"S", b"SC",
    b"SCN", b"T*", b"TD", b"TJ", b"TL", b"Tc", b"Td", b"Tf", b"Tj", b"Tm", b"Tr", b"Ts", b"Tw",
    b"Tz", b"W", b"W*", b"b", b"b*", b"c", b"cm", b"cs", b"d", b"d0", b"d1", b"f", b"f*", b"g",
    b"gs", b"h", b"i", b"j", b"k", b"l", b"m", b"n", b"q", b"re", b"rg", b"ri", b"s", b"sc",
    b"scn", b"sh", b"v", b"w", b"y",
];

/// True for an operator ISO 32000-1 defines.
pub(crate) fn is_defined(operator: &[u8]) -> bool {
    DEFINED.binary_search(&operator).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_complete() {
        assert!(DEFINED.windows(2).all(|w| w[0] < w[1]));
        for op in [
            &b"q"[..],
            b"Q",
            b"cm",
            b"BDC",
            b"\"",
            b"'",
            b"d0",
            b"sh",
            b"Tz",
        ] {
            assert!(is_defined(op), "{op:?}");
        }
        for op in [&b"mystery"[..], b"R", b"PS", b"Q2", b""] {
            assert!(!is_defined(op), "{op:?}");
        }
    }
}
