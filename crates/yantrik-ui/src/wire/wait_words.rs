//! The line the chat shows while an answer waits for an account's minute (#2066), in one place:
//! "Groq's free account takes 8,000 tokens a minute. Going on in 12 s". The words are the shell's;
//! a mind cannot set them and no mind reads them as something a person said. The seconds come from
//! the gateway's own count of what is left of the wait, so each look says one fewer.

use std::time::Duration;

use yantrik_gateway::waiting::Why;

/// `8000` as "8,000".
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "Groq's", "Mistral's": a name that ends in an s takes only the mark.
fn possessive(name: &str) -> String {
    if name.ends_with(['s', 'S']) { format!("{name}'") } else { format!("{name}'s") }
}

/// Whole seconds still to wait, rounded up so the line never says "0 s" while the gateway waits.
fn seconds(left: Duration) -> u64 {
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// What a wait is, as a sentence for the chat. `free` is whether the account is a free tier of ours.
pub fn line(provider: &str, free: bool, why: Why, left: Duration) -> String {
    let name = if provider.trim().is_empty() { "The account" } else { provider.trim() };
    let going_on = format!("Going on in {} s", seconds(left).max(1));
    match why {
        Why::Minute(tokens) => {
            let what = if tokens == 1 { "1 token".to_string() } else { format!("{} tokens", thousands(tokens)) };
            let whose = if free { format!("{} free account", possessive(name)) } else { format!("{} account", possessive(name)) };
            format!("{whose} takes {what} a minute. {going_on}")
        }
        Why::Named => format!("{name} asked us to wait. {going_on}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn thousands_get_their_separators() {
        for (n, words) in [(0, "0"), (7, "7"), (999, "999"), (1_000, "1,000"), (8_000, "8,000"), (12_345, "12,345"), (200_000, "200,000"), (1_234_567, "1,234,567")] {
            assert_eq!(thousands(n), words);
        }
    }

    #[test]
    fn a_free_account_that_takes_a_minute_says_so_in_its_own_number() {
        assert_eq!(line("Groq", true, Why::Minute(8_000), s(12)), "Groq's free account takes 8,000 tokens a minute. Going on in 12 s");
        assert_eq!(line("Groq", false, Why::Minute(8_000), s(12)), "Groq's account takes 8,000 tokens a minute. Going on in 12 s", "free only when it is a tier of ours");
    }

    #[test]
    fn a_wait_a_429_named_says_who_asked() {
        assert_eq!(line("Groq", true, Why::Named, s(12)), "Groq asked us to wait. Going on in 12 s");
        assert_eq!(line("Mistral", false, Why::Named, s(30)), "Mistral asked us to wait. Going on in 30 s");
    }

    #[test]
    fn one_is_singular_and_a_name_in_s_takes_only_the_mark() {
        assert_eq!(line("Groq", true, Why::Minute(1), s(4)), "Groq's free account takes 1 token a minute. Going on in 4 s");
        assert_eq!(line("Mistral AI", true, Why::Minute(2), s(4)), "Mistral AI's free account takes 2 tokens a minute. Going on in 4 s");
        assert_eq!(line("Kilos", true, Why::Minute(2), s(4)), "Kilos' free account takes 2 tokens a minute. Going on in 4 s");
    }

    #[test]
    fn the_seconds_count_down_and_are_never_zero_while_it_waits() {
        let at = |ms: u64| line("Groq", true, Why::Named, Duration::from_millis(ms));
        assert_eq!(at(12_000), "Groq asked us to wait. Going on in 12 s");
        assert_eq!(at(11_001), "Groq asked us to wait. Going on in 12 s");
        assert_eq!(at(10_999), "Groq asked us to wait. Going on in 11 s");
        assert_eq!(at(1), "Groq asked us to wait. Going on in 1 s");
        assert_eq!(at(0), "Groq asked us to wait. Going on in 1 s");
    }

    #[test]
    fn an_account_with_no_name_is_still_a_sentence() {
        assert_eq!(line("  ", false, Why::Named, s(5)), "The account asked us to wait. Going on in 5 s");
    }
}
