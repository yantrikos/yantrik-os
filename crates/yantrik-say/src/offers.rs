//! The first run's three offers (#1989): sentences the desktop does itself, pressed to see it work. After one is done the other two
//! are still there to press; one that was said is not offered again.

use crate::words;

/// The offers not yet said, in their order. A sentence is the same however it was typed or pressed: lower case and spacing do not
/// make it another.
pub fn left<'a>(offers: &[&'a str], said: &[String]) -> Vec<&'a str> {
    offers.iter().copied().filter(|o| !said.iter().any(|s| words::exact(s) == words::exact(o))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OFFERS: [&str; 3] = ["Make a note called Groceries with milk, eggs and bread", "What's on my calendar this week?", "Open Files and show me what's in Documents"];

    #[test]
    fn after_one_is_done_the_other_two_are_still_there_to_press() {
        assert_eq!(left(&OFFERS, &[]), OFFERS.to_vec());
        for i in 0..3 {
            let said = vec![OFFERS[i].to_string()];
            let mut others = OFFERS.to_vec();
            others.remove(i);
            assert_eq!(left(&OFFERS, &said), others, "{}", OFFERS[i]);
        }
        let two = vec![OFFERS[2].to_string(), OFFERS[0].to_string()];
        assert_eq!(left(&OFFERS, &two), vec![OFFERS[1]]);
        let all: Vec<String> = OFFERS.iter().map(|s| s.to_string()).collect();
        assert!(left(&OFFERS, &all).is_empty());
    }

    #[test]
    fn what_else_was_said_takes_none_away_and_the_same_words_in_other_case_take_theirs() {
        assert_eq!(left(&OFFERS, &["what time is it".to_string(), "hello".to_string()]), OFFERS.to_vec());
        assert_eq!(left(&OFFERS, &["open files and show me what's in documents".to_string()]), vec![OFFERS[0], OFFERS[1]]);
        assert_eq!(left(&OFFERS, &["  What's  on my calendar this week? ".to_string()]), vec![OFFERS[0], OFFERS[2]]);
    }
}
