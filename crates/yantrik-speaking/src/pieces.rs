//! A sentence the model cannot take whole is cut at a comma or a space, never in the middle of a word.

/// The most signs the model takes at once.
pub const MAX_TOKENS: usize = 510;

/// What a piece came to: it fits (with whatever was made for it), or it is too long.
pub enum Measure<T> {
    Fits(T),
    TooLong,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cut<E> {
    /// One word is too long for the model: it is refused, not shortened.
    Unbreakable,
    Failed(E),
}

/// `text` as pieces that each fit, with what `measure` made of each. A piece that does not fit is cut where a comma or a space is nearest
/// its middle (commas first, and a comma stays with the words before it). Nothing is dropped: the words of the pieces are the words
/// of the text, in order.
pub fn split<T, E>(text: &str, measure: &mut impl FnMut(&str) -> Result<Measure<T>, E>) -> Result<Vec<(String, T)>, Cut<E>> {
    let text = text.trim();
    match measure(text).map_err(Cut::Failed)? {
        Measure::Fits(made) => Ok(vec![(text.to_string(), made)]),
        Measure::TooLong => {
            let at = cut_point(text).ok_or(Cut::Unbreakable)?;
            let (head, tail) = text.split_at(at);
            let mut pieces = split(head, measure)?;
            pieces.extend(split(tail, measure)?);
            Ok(pieces)
        }
    }
}

/// Where to cut: just after the comma nearest the middle, else at the space nearest the middle (the space goes to the next piece's
/// edge and is trimmed). `None` where there is neither, inside one word.
fn cut_point(text: &str) -> Option<usize> {
    let middle = text.len() / 2;
    let nearest = |candidates: Vec<usize>| candidates.into_iter().min_by_key(|at| at.abs_diff(middle));
    let commas = text.char_indices().filter(|(i, c)| *c == ',' && text[i + 1..].starts_with(char::is_whitespace)).map(|(i, _)| i + 1).collect();
    nearest(commas).or_else(|| nearest(text.char_indices().filter(|(i, c)| c.is_whitespace() && *i > 0 && *i + c.len_utf8() < text.len()).map(|(i, _)| i).collect()))
}
