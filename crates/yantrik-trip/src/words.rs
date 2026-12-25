//! The sentences, exact and short. They say only what was counted.

const WORDS: [&str; 21] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen", "twenty"];

/// A count as a word up to twenty, as digits after.
pub fn number(n: usize) -> String {
    WORDS.get(n).map_or_else(|| n.to_string(), |w| (*w).to_string())
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", number(n), if n == 1 { one } else { many })
}

/// "Ten days, three places."; "Nine days, seven places and 2 more."
pub fn counted(days: usize, places: usize, more: usize) -> String {
    let drawn = places;
    let tail = if more > 0 { format!("{} and {more} more", plural(drawn, "place", "places")) } else { plural(drawn, "place", "places") };
    format!("{}, {tail}.", capital(&plural(days, "day", "days")))
}

/// "A, B and C"; more than three: "A, B, C and 2 more".
fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, c, rest @ ..] => format!("{a}, {b}, {c} and {} more", rest.len()),
    }
}

/// "No notes or files for Coorg yet." for the places nothing hangs on.
pub fn lacking(names: &[String]) -> String {
    format!("No notes or files for {} yet.", list(names))
}

/// "Two notes and one file." (everything found, drawn or not)
pub fn things(notes: usize, files: usize) -> String {
    match (notes, files) {
        (0, 0) => String::new(),
        (n, 0) => format!("{}.", capital(&plural(n, "note", "notes"))),
        (0, f) => format!("{}.", capital(&plural(f, "file", "files"))),
        (n, f) => format!("{} and {}.", capital(&plural(n, "note", "notes")), plural(f, "file", "files")),
    }
}

pub fn unread(n: usize) -> String {
    match n {
        0 => String::new(),
        1 => "One calendar entry could not be read.".into(),
        n => format!("{} calendar entries could not be read.", capital(&number(n))),
    }
}

/// "I found no dates for Bangalore. Two notes and one file name it."
pub fn no_dates(name: &str, notes: usize, files: usize, unread_n: usize) -> String {
    let found = match (notes, files) {
        (0, 0) => "No notes or files name it.".to_string(),
        (n, 0) => format!("{} {} it.", capital(&plural(n, "note", "notes")), if n == 1 { "names" } else { "name" }),
        (0, f) => format!("{} {} it.", capital(&plural(f, "file", "files")), if f == 1 { "names" } else { "name" }),
        (n, f) => format!("{} and {} name it.", capital(&plural(n, "note", "notes")), plural(f, "file", "files")),
    };
    let mut line = format!("I found no dates for {name}. {found}");
    if unread_n > 0 {
        line.push(' ');
        line.push_str(&unread(unread_n));
    }
    line
}
