//! Names found in text: whole words, any case, accents folded, any script. Towns that are also words need a capital.

/// Only this much of a text is looked at.
pub const MAX_CHARS: usize = 20_000;

/// Towns that are also words: found only as a whole word with a capital letter.
const AMBIGUOUS: [&str; 10] = ["nice", "reading", "bath", "split", "orange", "mobile", "bend", "hull", "march", "bar"];

/// Words that make a title the title of a trip.
const TRIP_WORDS: [&str; 16] = ["trip", "trips", "holiday", "holidays", "vacation", "flight", "flights", "hotel", "train", "tour", "stay", "visit", "travel", "journey", "tickets", "ticket"];

/// A letter, a digit, or a mark that belongs to the letter before it (Devanagari, accents).
pub fn word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\u{0300}'..='\u{036F}' | '\u{0900}'..='\u{0DFF}')
}

pub fn fold(c: char) -> char {
    if c.is_ascii() {
        return if c.is_ascii_whitespace() { ' ' } else { c.to_ascii_lowercase() };
    }
    let l = c.to_lowercase().next().unwrap_or(c);
    match l {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => 'i',
        'ł' => 'l',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ř' => 'r',
        'š' | 'ś' | 'ş' | 'ß' => 's',
        'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ž' | 'ź' | 'ż' => 'z',
        c if c.is_whitespace() => ' ',
        c => c,
    }
}

/// The text as it is compared: lower case, accents folded.
pub fn fold_text(s: &str) -> String {
    s.chars().map(fold).collect()
}

/// A name looked for in texts.
pub struct Needle {
    folded: Vec<char>,
    ambiguous: bool,
}

impl Needle {
    pub fn new(name: &str) -> Needle {
        let folded: Vec<char> = fold_text(name.trim()).chars().collect();
        let ambiguous = AMBIGUOUS.contains(&folded.iter().collect::<String>().as_str());
        Needle { folded, ambiguous }
    }

    /// A word that is also a town: it has to be written with a capital, and where it is looked for says more.
    pub fn ambiguous(&self) -> bool {
        self.ambiguous
    }

    /// How many times `text` has the name as a whole word (with a capital first letter when the name is also a word).
    pub fn count(&self, text: &str) -> usize {
        self.count_in(&Text::new(text))
    }

    pub fn count_in(&self, t: &Text) -> usize {
        let m = self.folded.len();
        let c = &t.chars;
        if m == 0 || c.len() < m {
            return 0;
        }
        let first = self.folded[0];
        let n = c.len();
        let mut found = 0;
        let mut i = 0;
        while i + m <= n {
            if c[i].0 == first
                && (i == 0 || !c[i - 1].1)
                && (i + m == n || !c[i + m].1)
                && (!self.ambiguous || c[i].2)
                && (1..m).all(|k| c[i + k].0 == self.folded[k])
            {
                found += 1;
                i += m;
            } else {
                i += 1;
            }
        }
        found
    }
}

/// A text prepared once for looking up several names in it.
pub struct Text {
    /// Each character folded, with what a match needs to know of it: is it part of a word, is it a capital.
    chars: Vec<(char, bool, bool)>,
}

impl Text {
    pub fn new(text: &str) -> Text {
        Text { chars: text.chars().take(MAX_CHARS).map(|c| (fold(c), word_char(c), c.is_uppercase())).collect() }
    }
}

/// Whether a text has a word that makes it about travel.
pub fn has_trip_word(text: &str) -> bool {
    fold_text(&text.chars().take(MAX_CHARS).collect::<String>()).split(|c: char| !word_char(c)).any(|w| TRIP_WORDS.contains(&w))
}

pub fn is_ambiguous(name: &str) -> bool {
    Needle::new(name).ambiguous
}

/// A name as it is shown: one line, no control characters, at most 40 characters.
pub fn tidy(s: &str) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = one.split_whitespace().collect();
    words.join(" ").chars().take(40).collect::<String>().trim().to_string()
}
