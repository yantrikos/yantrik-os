//! A voice file: the style rows of one voice, chosen by how many signs the sentence has.

pub const DIM: usize = 256;

pub struct Style {
    rows: Vec<[f32; DIM]>,
}

impl Style {
    /// Raw little-endian f32, `[rows, 1, 256]`.
    pub fn parse(bytes: &[u8]) -> Result<Style, &'static str> {
        if bytes.is_empty() || bytes.len() % (DIM * 4) != 0 {
            return Err("a voice file is rows of 256 floats");
        }
        let mut rows = Vec::with_capacity(bytes.len() / (DIM * 4));
        for row in bytes.chunks_exact(DIM * 4) {
            let mut r = [0f32; DIM];
            for (x, b) in r.iter_mut().zip(row.chunks_exact(4)) {
                *x = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if !x.is_finite() {
                    return Err("a voice file holds a number that is not finite");
                }
            }
            rows.push(r);
        }
        Ok(Style { rows })
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    /// The row for a sentence of this many signs (without the padding): row `signs - 1`, as the reference has it.
    pub fn for_length(&self, signs: usize) -> &[f32; DIM] {
        &self.rows[signs.saturating_sub(1).min(self.rows.len() - 1)]
    }
}
