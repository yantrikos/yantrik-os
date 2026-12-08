//! One person across Calendar, Notes and Email (Hold Y S5).
//!
//! A small local table of the people the machine has seen: built from the attendees of calendar
//! events and the correspondents the mail cache lists, each with the names and addresses they
//! were seen under and when they were last seen. It is the one matcher: a first name written in a
//! note names a person only when exactly one person seen in the last [`RECENT_DAYS`] days has it.
//! Two Priyas is no match, and then nothing is drafted for either; the caller says "to Priya" and
//! asks who. The meeting brief reads its search terms from here too, so there is one rule.
//!
//! Plain code: no clock (the caller passes `now`), no I/O, nothing kept after the pass.

/// A first name matches only someone seen this recently.
pub const RECENT_DAYS: f64 = 90.0;
/// A first name shorter than this is not a name to search a note for.
pub const MIN_FIRST: usize = 3;

const DAY: f64 = 86_400.0;

/// One person: the names and addresses they were seen under.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// Stable within one table: the first address, else the lower-case name.
    pub id: String,
    /// The names seen, the longest first.
    pub names: Vec<String>,
    /// Lower case.
    pub addresses: Vec<String>,
    /// Unix seconds of the last time any source saw them.
    pub last_seen: f64,
}

impl Person {
    /// The name to show: the longest one seen.
    pub fn name(&self) -> &str {
        self.names.first().map_or("", String::as_str)
    }

    /// The address to write to, when one is known.
    pub fn address(&self) -> Option<&str> {
        self.addresses.first().map(String::as_str)
    }

    fn has_first(&self, first: &str) -> bool {
        self.names.iter().any(|n| first_word(n).eq_ignore_ascii_case(first))
    }
}

/// What a first name in a note comes to.
#[derive(Debug, Clone, PartialEq)]
pub enum Match<'a> {
    /// Exactly one person seen lately has that first name.
    One(&'a Person),
    /// More than one person has it: this many. No draft is made; the person is asked who.
    Many(usize),
    /// Nobody seen lately.
    Nobody,
}

/// The table.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct People {
    rows: Vec<Person>,
}

impl People {
    pub fn new() -> People {
        People::default()
    }

    /// Everyone on `invitation` (name, address) as seen at `at`: how the meeting brief builds its table.
    pub fn of_invitation<'a>(invitation: impl IntoIterator<Item = (&'a str, &'a str)>, at: f64) -> People {
        let mut t = People::new();
        for (name, address) in invitation {
            t.see(name, address, at);
        }
        t
    }

    /// Someone was seen as `name` (may be empty) at `address` (may be empty) at `at`. The same
    /// address is the same person; with no address, the same whole name of two or more words is.
    /// A bare first name with no address never joins anyone: it may be either of two.
    pub fn see(&mut self, name: &str, address: &str, at: f64) {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let address = address.trim().to_lowercase();
        if name.is_empty() && address.is_empty() {
            return;
        }
        let whole = name.split_whitespace().count() > 1;
        let found = self.rows.iter().position(|p| {
            (!address.is_empty() && p.addresses.contains(&address))
                || (whole && p.names.iter().any(|n| n.eq_ignore_ascii_case(&name)))
        });
        match found {
            Some(i) => {
                let p = &mut self.rows[i];
                if !address.is_empty() && !p.addresses.contains(&address) {
                    p.addresses.push(address);
                }
                if !name.is_empty() && !p.names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    p.names.push(name);
                    p.names.sort_by_key(|n| std::cmp::Reverse(n.chars().count()));
                }
                p.last_seen = p.last_seen.max(at);
            }
            None => self.rows.push(Person {
                id: if address.is_empty() { name.to_lowercase() } else { address.clone() },
                names: if name.is_empty() { Vec::new() } else { vec![name] },
                addresses: if address.is_empty() { Vec::new() } else { vec![address] },
                last_seen: at,
            }),
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Who a first name written in a note is, at `now`.
    pub fn first_name(&self, first: &str, now: f64) -> Match<'_> {
        let first = first.trim();
        if first.chars().count() < MIN_FIRST {
            return Match::Nobody;
        }
        let lately: Vec<&Person> = self.rows.iter().filter(|p| p.last_seen >= now - RECENT_DAYS * DAY && p.has_first(first)).collect();
        match lately.as_slice() {
            [] => Match::Nobody,
            [one] => Match::One(one),
            many => Match::Many(many.len()),
        }
    }

    /// The ways `name` is written in a note or a promise, for searching: the whole name when it has more
    /// than one word, and the first word when it is long enough and nobody else in the table has it.
    pub fn terms(&self, name: &str) -> Vec<String> {
        let name = name.trim();
        let mut out = Vec::new();
        if name.split_whitespace().count() > 1 {
            out.push(name.to_string());
        }
        let first = first_word(name);
        let theirs = self.rows.iter().filter(|p| p.names.iter().any(|n| n.eq_ignore_ascii_case(name))).count();
        let others = self.rows.iter().filter(|p| p.has_first(first)).count().saturating_sub(theirs.min(1));
        if first.chars().count() >= MIN_FIRST && others == 0 && !out.iter().any(|t| t.eq_ignore_ascii_case(first)) {
            out.push(first.to_string());
        }
        out
    }
}

/// The first word of a name, for a line that says "You told Ravi".
pub fn first_word(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or("")
}

/// The first word of a name, or the name when it has none.
pub fn short_name(name: &str) -> String {
    let w = first_word(name);
    if w.is_empty() { name.to_string() } else { w.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_800_000_000.0;

    fn table(seen: &[(&str, &str, f64)]) -> People {
        let mut t = People::new();
        for (n, a, days_ago) in seen {
            t.see(n, a, NOW - days_ago * DAY);
        }
        t
    }

    fn who(t: &People, first: &str) -> String {
        match t.first_name(first, NOW) {
            Match::One(p) => format!("one:{}", p.address().unwrap_or("-")),
            Match::Many(n) => format!("many:{n}"),
            Match::Nobody => "nobody".into(),
        }
    }

    #[test]
    fn a_first_name_matches_only_when_exactly_one_person_seen_lately_has_it() {
        let rows: &[(&str, &[(&str, &str, f64)], &str, &str)] = &[
            ("one Priya", &[("Priya Rao", "priya@example.test", 2.0)], "Priya", "one:priya@example.test"),
            ("case does not matter", &[("Priya Rao", "priya@example.test", 2.0)], "priya", "one:priya@example.test"),
            ("two Priyas", &[("Priya Rao", "priya@example.test", 2.0), ("Priya Nair", "pn@example.test", 5.0)], "Priya", "many:2"),
            ("one Priya, an Anil beside her", &[("Priya Rao", "priya@example.test", 2.0), ("Anil Das", "anil@example.test", 1.0)], "Priya", "one:priya@example.test"),
            ("seen 91 days ago", &[("Priya Rao", "priya@example.test", 91.0)], "Priya", "nobody"),
            ("seen 89 days ago", &[("Priya Rao", "priya@example.test", 89.0)], "Priya", "one:priya@example.test"),
            ("the second Priya is old", &[("Priya Rao", "priya@example.test", 2.0), ("Priya Nair", "pn@example.test", 200.0)], "Priya", "one:priya@example.test"),
            ("the same address twice is one person", &[("Priya Rao", "priya@example.test", 2.0), ("P. Rao", "PRIYA@example.test", 3.0)], "Priya", "one:priya@example.test"),
            ("two addresses, one whole name, is one person", &[("Priya Rao", "priya@example.test", 2.0), ("Priya Rao", "pr@work.test", 3.0)], "Priya", "one:priya@example.test"),
            ("a bare name beside a full one may be either", &[("Priya Rao", "priya@example.test", 2.0), ("Priya", "", 1.0)], "Priya", "many:2"),
            ("nobody called that", &[("Priya Rao", "priya@example.test", 2.0)], "Meera", "nobody"),
            ("too short to be a name", &[("Al Gray", "al@example.test", 1.0)], "Al", "nobody"),
            ("a second name is not a first name", &[("Priya Rao", "priya@example.test", 2.0)], "Rao", "nobody"),
        ];
        for (what, seen, first, want) in rows {
            assert_eq!(who(&table(seen), first), *want, "{what}");
        }
    }

    #[test]
    fn the_brief_searches_a_first_name_only_when_it_is_nobody_elses() {
        let t = table(&[("Maya Chen", "maya@example.test", 0.0), ("Ravi", "ravi@example.test", 0.0)]);
        assert_eq!(t.terms("Maya Chen"), ["Maya Chen", "Maya"]);
        assert_eq!(t.terms("Ravi"), ["Ravi"]);
        assert!(t.terms("Al").is_empty());
        let two = table(&[("Maya Chen", "maya@example.test", 0.0), ("Maya Ortiz", "mo@example.test", 0.0)]);
        assert_eq!(two.terms("Maya Chen"), ["Maya Chen"], "two Mayas: only the whole name");
    }

    #[test]
    fn names_and_addresses_fold_into_one_row() {
        let t = table(&[("Priya Rao", "Priya@Example.test", 3.0), ("Priya Rao", "pr@work.test", 1.0)]);
        assert_eq!(t.len(), 1);
        let p = &t.rows[0];
        assert_eq!(p.addresses, ["priya@example.test", "pr@work.test"]);
        assert_eq!(p.last_seen, NOW - DAY);
        assert!(People::new().is_empty());
    }
}
