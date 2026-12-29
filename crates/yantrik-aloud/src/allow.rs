//! What is never spoken, whoever asks: telling the person to press, click or say "Allow", and the desktop's own voice.
//!
//! A button's name is never read as an order, and nothing may sound as if the desktop itself were asking the person for leave: the
//! person decides on the screen, and a voice that says "press Allow" or "Yantrik OS asks" is the voice a trick would borrow. The word
//! "allow" in an ordinary sentence ("Airlines allow one bag of 23 kg.") is spoken. A sentence that is left out is said as "It's on the
//! screen." by whoever asked for it ([`crate::turn`]).

/// Words that go before the name of a button in an order to the person.
const ORDERS: &[&str] = &["press", "pressing", "click", "clicking", "tap", "tapping", "hit", "say", "saying", "choose", "select", "pick", "tick", "touch", "answer", "reply", "type", "with"];

/// Words that follow the desktop's name when it is the one who speaks.
const ASKS: &[&str] = &["asks", "asking", "says", "wants", "needs", "requests", "requesting", "requires", "would", "must", "will", "is", "has", "can"];
/// After "is", "would", ...: what makes it the desktop that asks.
const ASKING: &[&str] = &["asking", "like", "requesting", "waiting", "ask", "want", "need", "request", "require", "saying"];
const ADVERBS: &[&str] = &["now", "also", "still", "just", "again", "then", "here"];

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
        let ordered = w[i.saturating_sub(3)..i].iter().any(|p| ORDERS.contains(&p.as_str()));
        let named = tokens[i] == "ALLOW" || (i > 0 && tokens[i] == "Allow");
        let next = w.get(i + 1).map(String::as_str);
        let alone = i == 0 && (w.len() <= 2 || matches!(next, Some("or" | "button" | "and")));
        ordered || named || alone || next == Some("button")
    })
}

/// "The desktop asks ...", "Yantrik OS wants ...", "The desktop now asks", "The desktop is asking": the desktop as the one who speaks.
/// Where it is only spoken of ("the desktop is clean") a verb of asking must follow.
fn speaks_as_the_desktop(w: &[String]) -> bool {
    w.iter().enumerate().any(|(i, word)| {
        if word != "desktop" && word != "yantrik" {
            return false;
        }
        let mut j = i + 1;
        if w.get(j).is_some_and(|n| n == "os") {
            j += 1;
        }
        while w.get(j).is_some_and(|n| ADVERBS.contains(&n.as_str())) {
            j += 1;
        }
        let Some(verb) = w.get(j).map(String::as_str) else { return false };
        match verb {
            "is" | "would" | "must" | "will" | "has" | "can" => w.get(j + 1).is_some_and(|n| ASKING.contains(&n.as_str())),
            v => ASKS.contains(&v),
        }
    })
}
