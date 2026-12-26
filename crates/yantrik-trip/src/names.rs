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
        let (mut found, mut at) = (0, 0);
        while let Some(i) = self.find_from(t, at) {
            found += 1;
            at = i + self.folded.len();
        }
        found
    }

    /// The name as `text` writes it: the first place it is found, with the letters it has there ("bangalore" is "Bangalore" in
    /// "Bangalore trip").
    pub fn written(&self, text: &str) -> Option<String> {
        let i = self.find_from(&Text::new(text), 0)?;
        Some(text.chars().skip(i).take(self.folded.len()).collect())
    }

    /// Where, from `from` on, the name is a whole word of the text (a capital when the name is also a word, and not the end of a
    /// longer name that is another place: "York" is not "New York").
    fn find_from(&self, t: &Text, from: usize) -> Option<usize> {
        let m = self.folded.len();
        let c = &t.chars;
        if m == 0 || c.len() < m {
            return None;
        }
        let first = self.folded[0] as u32;
        let n = c.len();
        let mut i = from;
        let (word, cap, mask) = (1u32 << 21, 1u32 << 22, 0x1F_FFFFu32);
        while i + m <= n {
            if c[i] & mask == first
                && (i == 0 || c[i - 1] & word == 0)
                && (i + m == n || c[i + m] & word == 0)
                && (!self.ambiguous || c[i] & cap != 0)
                && (1..m).all(|k| c[i + k] & mask == self.folded[k] as u32)
                && !self.ends_another_place(c, i)
            {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    /// Whether the word before the match makes it the end of another place's name ("New" before "York").
    fn ends_another_place(&self, c: &[u32], i: usize) -> bool {
        let (word, mask) = (1u32 << 21, 0x1F_FFFFu32);
        if i < 2 || self.folded.contains(&' ') || c[i - 1] & word != 0 {
            return false;
        }
        let end = i - 1;
        let mut start = end;
        while start > 0 && c[start - 1] & word != 0 {
            start -= 1;
        }
        let before: String = c[start..end].iter().map(|p| char::from_u32(p & mask).unwrap_or(' ')).collect();
        let this: String = self.folded.iter().collect();
        end > start && DIFFERENT_FROM.iter().any(|(a, b)| *a == before && *b == this)
    }
}

/// A word that is a place of its own and also the end of the name of another: "York" and "New York" are two places, and so are
/// Orleans and New Orleans, Mexico and New Mexico. (New Delhi is Delhi's own name for the same place, and is not here.)
const DIFFERENT_FROM: &[(&str, &str)] = &[("new", "york"), ("new", "orleans"), ("new", "mexico"), ("new", "jersey"), ("new", "hampshire"), ("new", "zealand"), ("new", "england")];

/// A text prepared once for looking up several names in it.
pub struct Text {
    /// Each character folded, with what a match needs to know of it: is it part of a word (bit 21), is it a capital (bit 22).
    /// One number each: a long text is half the size, and a note of twenty thousand characters stays out of the allocator's
    /// large blocks.
    chars: Vec<u32>,
}

impl Text {
    pub fn new(text: &str) -> Text {
        let mut chars = Vec::with_capacity(text.len().min(MAX_CHARS));
        chars.extend(text.chars().take(MAX_CHARS).map(|c| fold(c) as u32 | (u32::from(word_char(c)) << 21) | (u32::from(c.is_uppercase()) << 22)));
        Text { chars }
    }

    /// The words of the text as a small filter (one pass, nothing allocated): a word that is not in it is not in the text; one that
    /// is, may be. To know that a text has all the words of a title before it is looked through for the title.
    pub fn words(&self) -> Words {
        let mut bits = [0u64; WORD_BITS / 64];
        let mut h: Option<u64> = None;
        for &packed in &self.chars {
            let (c, is_word) = (unpack(packed), packed >> 21 & 1 == 1);
            match (is_word, h) {
                (true, cur) => h = Some(mix(cur.unwrap_or(FNV), c)),
                (false, Some(done)) => {
                    Words::set(&mut bits, done);
                    h = None;
                }
                (false, None) => {}
            }
        }
        if let Some(done) = h {
            Words::set(&mut bits, done);
        }
        Words { bits }
    }
}

const FNV: u64 = 0xcbf2_9ce4_8422_2325;
const WORD_BITS: usize = 8192;

/// See [`Text::words`].
pub struct Words {
    bits: [u64; WORD_BITS / 64],
}

impl Words {
    fn set(bits: &mut [u64; WORD_BITS / 64], word: u64) {
        let at = (word >> 20) as usize % WORD_BITS;
        bits[at / 64] |= 1 << (at % 64);
    }

    pub fn may_have(&self, word: u64) -> bool {
        let at = (word >> 20) as usize % WORD_BITS;
        self.bits[at / 64] >> (at % 64) & 1 == 1
    }

    /// The words of both.
    pub fn with(mut self, other: &Words) -> Words {
        for (a, b) in self.bits.iter_mut().zip(&other.bits) {
            *a |= b;
        }
        self
    }
}

fn unpack(packed: u32) -> char {
    char::from_u32(packed & 0x1F_FFFF).unwrap_or(' ')
}

fn mix(h: u64, c: char) -> u64 {
    (h ^ u64::from(c as u32)).wrapping_mul(0x0100_0000_01b3)
}

/// The number [`Text::word_set`] gives a word (written in any case; accents are folded here).
pub fn word_number(word: &str) -> u64 {
    fold_text(word).chars().fold(FNV, mix)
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

/// The names that are said without "City", and only these: "New York City" is "New York", while "Oklahoma City" is not "Oklahoma"
/// and "Salt Lake City" is not "Salt Lake". Folded.
pub const SHORT_WITHOUT_CITY: &[&str] = &["new york"];

/// Cities that have an old name and a new one, each group one place, the first of each its key.
const SAME_CITY: &[&[&str]] = &[&["bangalore", "bengaluru"], &["mumbai", "bombay"], &["chennai", "madras"], &["kolkata", "calcutta"], &["mysore", "mysuru"]];

/// What a place is called to tell places apart: whole words, any case, accents folded; "New York City" is "New York"; the old and
/// the new name of a city are one (Bangalore and Bengaluru). Only for comparing: a place is shown as the person's own event writes it.
pub fn place_key(name: &str) -> String {
    let one = fold_text(name).split_whitespace().collect::<Vec<_>>().join(" ");
    let one = match one.strip_suffix(" city") {
        Some(rest) if SHORT_WITHOUT_CITY.contains(&rest) => rest.to_string(),
        _ => one,
    };
    SAME_CITY.iter().find(|group| group.contains(&one.as_str())).map_or(one, |group| group[0].to_string())
}

/// Whether two names are one place.
pub fn same_place(a: &str, b: &str) -> bool {
    place_key(a) == place_key(b)
}

/// Every way a place is written: its own name, and the other name of a city that has two (Bangalore and Bengaluru). To look for a
/// place in events, where "Oklahoma City" is looked for before "Oklahoma".
pub fn variants(name: &str) -> Vec<String> {
    let own = name.trim().to_string();
    let mut out = vec![own];
    if let Some(group) = SAME_CITY.iter().find(|g| g.contains(&place_key(name).as_str())) {
        for other in group.iter() {
            if !out.iter().any(|o| fold_text(o) == *other) {
                out.push((*other).to_string());
            }
        }
    }
    out
}

/// [`variants`], each also without its "City": what a paper calls a place ("New York food" for New York City). The short name is in
/// every text the full one is in, so it is the one looked for; nothing is counted twice.
pub fn paper_variants(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in variants(name) {
        let short = match fold_text(&v).strip_suffix(" city") {
            Some(rest) if SHORT_WITHOUT_CITY.contains(&rest) => v.trim().chars().take(rest.chars().count()).collect::<String>(),
            _ => v,
        };
        if !out.iter().any(|o| fold_text(o) == fold_text(&short)) {
            out.push(short);
        }
    }
    out
}

/// A needle for each spelling of a place.
pub fn needles_for(name: &str, paper: bool) -> Vec<Needle> {
    let spellings = if paper { paper_variants(name) } else { variants(name) };
    spellings.iter().map(|s| Needle::new(s)).collect()
}
