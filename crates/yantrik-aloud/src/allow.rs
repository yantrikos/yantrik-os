//! What is never spoken, whoever asks: telling the person to press, click or say "Allow", and the desktop's own voice.
//!
//! A button's name is never read as an order, and nothing may sound as if the desktop itself were asking the person for leave: the
//! person decides on the screen, and a voice that says "press Allow" or "Yantrik OS asks" is the voice a trick would borrow. The word
//! "allow" in an ordinary sentence ("Airlines allow one bag of 23 kg.") is spoken. A sentence that is left out is said as "It's on the
//! screen." by whoever asked for it ([`crate::turn`]).

/// Words of an order to the person about a button, anywhere in a sentence that has "allow" in it ("Press the big green allow.").
const ORDERS: &[&str] = &["press", "pressing", "click", "clicking", "tap", "tapping", "hit", "say", "saying", "choose", "select", "touch", "tick", "pick"];

/// Who stands in front of "say" when somebody else says it: "They say parents allow it." is no order, and nor is "I cannot say if we allow
/// dogs." Somebody after it excuses nothing ("Please say I allow."). Only "say" is excused this way, never press, click, tap, choose or pick.
const SUBJECTS: &[&str] = &["they", "he", "she", "we", "i", "people", "who", "which", "many", "some", "others", "parents", "cannot", "can't", "can\u{2019}t"];

/// Words that make "the desktop" the one who asks ("The desktop asks...", "Yantrik OS is asking..."). Not "says": "My desktop says low
/// battery." is read.
const ASKS: &[&str] = &["asks", "asking", "asked", "ask", "requests", "requesting"];

/// "The desktop needs your permission", "Yantrik OS waits for your yes": a need or a wait is an ask only when it is for leave
/// or for the person to do something ("The desktop needs a restart." is not). For "says" the word itself must stand there ("Yantrik says you
/// have mail." is read).
const NEEDS: &[&str] = &["needs", "wants", "waits", "waiting", "requires", "like"];
const LEAVE: &[&str] = &["confirm", "accept", "approve", "agree", "yes", "ok", "okay", "permission", "leave", "approval", "consent", "access", "allow"];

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
        let somebody_else = |j: usize| matches!(w[j].as_str(), "say" | "saying") && j > 0 && SUBJECTS.contains(&w[j - 1].as_str());
        let ordered = (i.saturating_sub(6)..i).any(|j| ORDERS.contains(&w[j].as_str()) && !somebody_else(j));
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
        let of = |words: &[&str]| w[i + 1..].iter().any(|n| words.contains(&n.as_str()));
        matches!(word.as_str(), "desktop" | "yantrik")
            && (after().any(|n| ASKS.contains(&n.as_str()))
                || after().any(|n| n == "says") && (of(LEAVE) || of(ORDERS))
                || after().any(|n| NEEDS.contains(&n.as_str())) && (of(LEAVE) || of(&["you", "your"])))
    })
}
