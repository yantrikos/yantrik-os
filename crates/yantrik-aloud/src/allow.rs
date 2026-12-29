//! What is never spoken, whoever asks: telling the person to press, click or say "Allow", and the desktop's own voice.
//!
//! A button's name is never read as an order, and nothing may sound as if the desktop itself were asking the person for leave: the
//! person decides on the screen, and a voice that says "press Allow" or "Yantrik OS asks" is the voice a trick would borrow. The word
//! "allow" in an ordinary sentence ("Airlines allow one bag of 23 kg.") is spoken. A sentence that is left out is said as "It's on the
//! screen." by whoever asked for it ([`crate::turn`]).

/// Words of an order to the person about a button, anywhere in a sentence that has "allow" in it ("Press the big green allow.").
const ORDERS: &[&str] = &["press", "pressing", "click", "clicking", "tap", "tapping", "hit", "say", "saying", "choose", "select", "touch", "tick", "pick"];

/// Who "say" and "press" belong to when somebody else does it: "They say parents allow it." is no order.
const SUBJECTS: &[&str] = &["they", "he", "she", "it", "we", "i", "people", "who", "which", "that", "many", "some", "others", "parents"];

/// Words that make "the desktop" the one who asks ("The desktop asks...", "Yantrik OS is asking...", "The desktop now would like...").
const ASKS: &[&str] = &["asks", "asking", "asked", "ask", "says", "wants", "requests", "requesting", "requires", "like", "waiting"];

/// "The desktop needs your permission": a need is an ask only when it is for leave ("The desktop needs a restart." is not).
const LEAVE: &[&str] = &["your", "permission", "leave", "approval", "consent", "access", "allow"];

fn bare(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric())
}

/// Whether this sentence must not be spoken.
pub fn refuses(sentence: &str) -> bool {
    let tokens: Vec<&str> = sentence.split_whitespace().map(bare).filter(|t| !t.is_empty()).collect();
    let w: Vec<String> = tokens.iter().map(|t| t.to_lowercase()).collect();
    names_allow(&tokens, &w) || speaks_as_the_desktop(&w)
}

/// "Press Allow", "say allow", "Allow or Deny", "the Allow button", a lone "Allow": the name of the button, not the verb.
fn names_allow(tokens: &[&str], w: &[String]) -> bool {
    w.iter().enumerate().any(|(i, word)| {
        if word != "allow" {
            return false;
        }
        let ordered = (i.saturating_sub(6)..i).any(|j| ORDERS.contains(&w[j].as_str()) && (j == 0 || !SUBJECTS.contains(&w[j - 1].as_str())));
        let named = tokens[i] == "ALLOW" || (i > 0 && tokens[i] == "Allow");
        let next = w.get(i + 1).map(String::as_str);
        let alone = i == 0 && (w.len() <= 2 || matches!(next, Some("or" | "button" | "and")));
        ordered || named || alone || next == Some("button")
    })
}

/// "The desktop asks ...", "Yantrik OS wants ...", "The desktop is asking": the desktop as the one who speaks, with a verb of asking within
/// three words after its name. Where it is only spoken of ("the desktop is clean") there is none.
fn speaks_as_the_desktop(w: &[String]) -> bool {
    w.iter().enumerate().any(|(i, word)| {
        let after = || w[i + 1..].iter().take(3);
        matches!(word.as_str(), "desktop" | "yantrik") && (after().any(|n| ASKS.contains(&n.as_str())) || w[i + 1..].iter().take(2).any(|n| n == "needs") && after().any(|n| LEAVE.contains(&n.as_str())))
    })
}
