//! The note a mind gets in front of an app's summary while that app has no window on screen (#1928), and its
//! removal wherever a summary is shown to a person. The two stand together so that neither changes alone: on
//! 24 December 2026 the note stood in the person's own chat, "Looked at your calendar {2014} NOT ON THE PERSON'S
//! SCREEN (`open_app` ...".

const START: &str = "NOT ON THE PERSON'S SCREEN (";
const END: &str = " shows it). ";

/// `summary` as a mind reads it, for an app that is not on screen.
pub fn for_a_mind(app_id: &str, summary: &str) -> String {
    format!("{START}`open_app` with name `{app_id}`{END}{summary}")
}

/// `text` as a person may see it: without the note, wherever in it the note stands. A note that was cut short
/// goes to the end of the text, since nothing after it is left.
pub fn for_a_person(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = rest.find(START) {
        out.push_str(&rest[..at]);
        rest = &rest[at + START.len()..];
        rest = rest.find(END).map_or("", |end| &rest[end + END.len()..]);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_mind_is_told_is_not_shown_to_the_person() {
        let told = for_a_mind("calendar", "3 events this week");
        assert_eq!(told, "NOT ON THE PERSON'S SCREEN (`open_app` with name `calendar` shows it). 3 events this week");
        assert_eq!(for_a_person(&told), "3 events this week");
        assert_eq!(for_a_person(&format!("ok: {told}")), "ok: 3 events this week");
        assert_eq!(for_a_person(&format!("{told}; {told}")), "3 events this week; 3 events this week");
        assert_eq!(for_a_person("NOT ON THE PERSON'S SCREEN (`open_app` with name `cal{2026}"), "", "cut short");
        for plain in ["", "3 events", "It shows it). Done", "Notes {2014} {201c}Plan{201d}"] {
            assert_eq!(for_a_person(plain), plain);
        }
    }
}
