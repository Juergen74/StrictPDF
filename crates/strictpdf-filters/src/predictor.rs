//! TIFF and PNG predictors (ISO 32000-1 §7.4.4.4, Table 8).

use crate::DecodeError;

/// Predictor parameters from a stream's `DecodeParms`.
///
/// `mode` is the raw `/Predictor` value: 1 = none, 2 = TIFF, 10..=15 = PNG
/// (the PNG row tag then selects the actual algorithm per row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Predictor {
    pub mode: u64,
    pub colors: usize,
    pub bits: usize,
    pub columns: usize,
}

impl Predictor {
    /// `/Predictor 1` with the ISO 32000-1 default parameters.
    pub const NONE: Self = Self {
        mode: 1,
        colors: 1,
        bits: 8,
        columns: 1,
    };

    pub const fn is_png(self) -> bool {
        self.mode >= 10
    }
}

impl Default for Predictor {
    fn default() -> Self {
        Self::NONE
    }
}

fn paeth(left: u8, up: u8, upper_left: u8) -> u8 {
    let (a, b, c) = (i32::from(left), i32::from(up), i32::from(upper_left));
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        upper_left
    }
}

const TOO_LARGE: DecodeError =
    DecodeError::ResourceLimit("predictor dimensions exceed implementation");

/// Undoes a predictor. Output never exceeds `limit` bytes.
///
/// TIFF (mode 2) is applied byte-wise per component, matching the 0.8
/// reference; sub-byte TIFF samples are not reconstructed bit-wise.
pub fn reverse_predictor(
    data: Vec<u8>,
    predictor: Predictor,
    limit: usize,
) -> Result<Vec<u8>, DecodeError> {
    reverse_predictor_counted(data, predictor, limit).0
}

/// As [`reverse_predictor`], and the bytes it wrote, also on failure.
/// Without a predictor the data is passed through and nothing is written.
pub(crate) fn reverse_predictor_counted(
    data: Vec<u8>,
    predictor: Predictor,
    limit: usize,
) -> (Result<Vec<u8>, DecodeError>, usize) {
    if predictor.mode == 1 {
        if data.len() > limit {
            let error = DecodeError::ResourceLimit("predictor decoded output limit exceeded");
            return (Err(error), 0);
        }
        return (Ok(data), 0);
    }
    let mut output = Vec::new();
    match unpredict(&data, predictor, limit, &mut output) {
        Ok(()) => {
            let written = output.len();
            (Ok(output), written)
        }
        Err(error) => {
            let written = output.len();
            (Err(error), written)
        }
    }
}

fn unpredict(
    data: &[u8],
    predictor: Predictor,
    limit: usize,
    output: &mut Vec<u8>,
) -> Result<(), DecodeError> {
    let pixel_bits = predictor
        .colors
        .checked_mul(predictor.bits)
        .ok_or(TOO_LARGE)?;
    let row_bits = pixel_bits.checked_mul(predictor.columns).ok_or(TOO_LARGE)?;
    let row = row_bits
        .checked_add(7)
        .ok_or(DecodeError::ResourceLimit("predictor row size overflow"))?
        / 8;
    let bpp = pixel_bits
        .checked_add(7)
        .ok_or(DecodeError::ResourceLimit("predictor pixel size overflow"))?
        / 8;
    if row > limit || bpp > limit {
        return Err(DecodeError::ResourceLimit("predictor row exceeds limit"));
    }
    let png = predictor.is_png();
    let stride = row
        .checked_add(usize::from(png))
        .ok_or(DecodeError::ResourceLimit("predictor row size overflow"))?;
    if stride == 0 || !data.len().is_multiple_of(stride) {
        return Err(DecodeError::InvalidPredictor("truncated predictor row"));
    }
    let count = data.len() / stride;
    let size = count
        .checked_mul(row)
        .filter(|n| *n <= limit)
        .ok_or(DecodeError::ResourceLimit(
            "predictor decoded output limit exceeded",
        ))?;
    output
        .try_reserve_exact(size)
        .map_err(|_| DecodeError::ResourceLimit("predictor output allocation failed"))?;
    unpredict_rows(data, png, row, bpp, stride, output)
}

/// Writes the rows of `data` into `output`, which keeps the rows written
/// before a failure.
fn unpredict_rows(
    data: &[u8],
    png: bool,
    row: usize,
    bpp: usize,
    stride: usize,
    output: &mut Vec<u8>,
) -> Result<(), DecodeError> {
    for encoded_row in data.chunks_exact(stride) {
        let (tag, bytes) = match (png, encoded_row.split_first()) {
            (true, Some((tag, rest))) => (*tag, rest),
            _ => (1, encoded_row),
        };
        if tag > 4 {
            return Err(DecodeError::InvalidPredictor(
                "invalid PNG predictor row tag",
            ));
        }
        let start = output.len();
        for (i, &value) in bytes.iter().enumerate() {
            let at =
                |offset: Option<usize>| offset.and_then(|o| output.get(o)).copied().unwrap_or(0);
            let here = start + i;
            let left = at(if i >= bpp { Some(here - bpp) } else { None });
            let up = at(here.checked_sub(row).filter(|_| start >= row));
            let upper_left = at(if start >= row && i >= bpp {
                Some(here - row - bpp)
            } else {
                None
            });
            let prediction = match tag {
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => paeth(left, up, upper_left),
                _ => 0,
            };
            output.push(value.wrapping_add(prediction));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn predictor(mode: u64, colors: usize, bits: usize, columns: usize) -> Predictor {
        Predictor {
            mode,
            colors,
            bits,
            columns,
        }
    }

    #[test]
    fn png_all_tags_and_different_rows() {
        // Two rows: first is None; second reconstructs [15,25,35] from [10,20,30].
        for (tag, row) in [
            (0, [15, 25, 35]),
            (1, [15, 10, 10]),
            (2, [5, 5, 5]),
            (3, [10, 8, 8]),
            (4, [5, 5, 5]),
        ] {
            let mut data = vec![0, 10, 20, 30, tag];
            data.extend(row);
            for mode in 10..=15 {
                assert_eq!(
                    reverse_predictor(data.clone(), predictor(mode, 1, 8, 3), 100).unwrap(),
                    vec![10, 20, 30, 15, 25, 35],
                    "tag {tag}, mode {mode}"
                );
            }
        }
    }

    #[test]
    fn tiff_components_and_png_packed_samples() {
        assert_eq!(
            reverse_predictor(vec![10, 20, 2, 3, 5, 6], predictor(2, 2, 8, 3), 20).unwrap(),
            vec![10, 20, 12, 23, 17, 29]
        );
        assert_eq!(
            reverse_predictor(vec![1, 10, 2], predictor(15, 1, 4, 4), 20).unwrap(),
            vec![10, 12]
        );
        assert_eq!(
            reverse_predictor(vec![1, 1, 2, 3, 4], predictor(11, 1, 16, 2), 20).unwrap(),
            vec![1, 2, 4, 6]
        );
    }

    #[test]
    fn supported_depths_with_zero_rows() {
        for (bits, columns, row_bytes) in [(1, 8, 1), (2, 4, 1), (4, 2, 1), (8, 2, 2), (16, 1, 2)] {
            for mode in 10..=15 {
                let encoded_row = vec![0; row_bytes + 1];
                assert_eq!(
                    reverse_predictor(encoded_row, predictor(mode, 1, bits, columns), row_bytes)
                        .unwrap(),
                    vec![0; row_bytes],
                    "mode {mode}, bit depth {bits}"
                );
            }
        }
    }

    #[test]
    fn rejects_truncated_rows_and_invalid_png_tags() {
        for data in [vec![0], vec![0, 1], vec![5, 1, 2, 3]] {
            assert!(matches!(
                reverse_predictor(data, predictor(15, 1, 8, 3), 20),
                Err(DecodeError::InvalidPredictor(_))
            ));
        }
    }

    #[test]
    fn zero_sized_rows_are_rejected_not_divided_by() {
        for data in [vec![], vec![1, 2]] {
            assert!(matches!(
                reverse_predictor(data, predictor(2, 1, 8, 0), 20),
                Err(DecodeError::InvalidPredictor(_))
            ));
        }
    }

    #[test]
    fn output_and_arithmetic_limits() {
        assert!(matches!(
            reverse_predictor(vec![], predictor(2, usize::MAX, 8, 2), 20),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            reverse_predictor(vec![], predictor(2, 1, 8, usize::MAX), 20),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            reverse_predictor(vec![0; 6], predictor(1, 1, 8, 1), 5),
            Err(DecodeError::ResourceLimit(_))
        ));
        assert!(matches!(
            reverse_predictor(vec![0; 8], predictor(12, 1, 8, 3), 5),
            Err(DecodeError::ResourceLimit(_))
        ));
    }
}
