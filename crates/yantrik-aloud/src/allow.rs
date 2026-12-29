//! What is never spoken, whoever asks: "Allow", and the desktop's own voice.
//!
//! A button's name is never read, and nothing may sound as if the desktop itself were asking the person for leave: the person
//! decides on the screen, and a voice that says "press Allow" or "the desktop asks" is the voice a trick would borrow.

fn words(sentence: &str) -> Vec<String> {
    sentence.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether this sentence must not be spoken.
pub fn refuses(sentence: &str) -> bool {
    let w = words(sentence);
    if w.iter().any(|w| w == "allow") {
        return true;
    }
    // "The desktop asks ...", "Yantrik wants ...": the desktop as the one who speaks. Where it is only spoken of ("the desktop is clean")
    // a verb of asking must follow; `is`, `has`, `can` and `would` are in the list only for "would like", "is asking", "can I".
    w.windows(2).any(|p| (p[0] == "desktop" || p[0] == "yantrik") && matches!(p[1].as_str(), "asks" | "asking" | "says" | "wants" | "needs" | "requests" | "requesting" | "requires"))
        || w.windows(3).any(|p| (p[0] == "desktop" || p[0] == "yantrik") && matches!(p[1].as_str(), "is" | "would" | "must") && matches!(p[2].as_str(), "asking" | "like" | "requesting"))
}
