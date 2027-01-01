//! The voice's account of what a chat read (#2179), kept in the chat's own scope beside `read`: one record per read, with its kind and the
//! turn it was read in (`yantrik_aloud::Heard`). `read` stays the set of names that cards, commands, sending and helpers decide by; nothing
//! here adds to it or takes from it. The rules are in `yantrik-aloud`; this is only where they are kept.

use yantrik_aloud::{heard, Heard, Kind};

use crate::taint_scope::{Scope, READS_KEPT};

/// The scope's records, read back; one that cannot be read is of the third kind (`Heard::decode`).
pub(crate) fn records(scope: &Scope) -> Vec<Heard> {
    scope.voice.iter().map(|text| Heard::decode(text)).collect()
}

/// `what` was read in `harness`'s chat now, of `kind` (decided where it was read), or of the kind its name has. True when the account changed.
pub(crate) fn hear(scope: &mut Scope, harness: &str, what: &str, kind: Option<Kind>) -> bool {
    let kind = kind.unwrap_or_else(|| yantrik_aloud::marks::kind_of(what));
    let (turn, loose) = crate::voice_turns::stamp(harness);
    let before = records(scope);
    let mut list = before.clone();
    heard::record(&mut list, Heard::new(what, kind, turn, loose), READS_KEPT);
    if list == before {
        return false;
    }
    scope.voice = list.iter().map(Heard::encode).collect();
    true
}

/// The records of a scope read back from disk after the desktop was started again (`heard::after_restart`): kept as text, as they are in the scope.
pub(crate) fn after_restart(voice: &[String]) -> Vec<String> {
    let list: Vec<Heard> = voice.iter().map(|text| Heard::decode(text)).collect();
    heard::after_restart(&list).iter().map(Heard::encode).collect()
}

/// A chat from before this account: made from the names it has, once (`heard::legacy`).
pub(crate) fn migrate(scope: &mut Scope, harness: &str) {
    let (turn, _) = crate::voice_turns::stamp(harness);
    scope.voice = heard::legacy(&scope.read, turn).iter().map(Heard::encode).collect();
    scope.voiced = true;
}

/// Might an answer of this chat be spoken now, by what the chat has read: `said`, `this_answer` (not this one) or `whole_chat`. The same judgement
/// as `aloud_shell` makes of a spoken answer, for a note that is made now: it goes by this when it is recalled (#2209).
pub(crate) fn voice_now(harness: &str, scope: &Scope) -> &'static str {
    let (turn, _) = crate::voice_turns::stamp(harness);
    match heard::verdict(&records(scope), turn, scope.read.len() >= READS_KEPT) {
        _ if scope.unmarked => "whole_chat",
        yantrik_aloud::Verdict::Clear => "said",
        yantrik_aloud::Verdict::ThisAnswer => "this_answer",
        yantrik_aloud::Verdict::WholeChat(_) => "whole_chat",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taint_scope::{Begun, Scopes};

    #[test]
    fn a_note_goes_by_what_the_voice_might_say_when_it_is_made() {
        use yantrik_aloud::marks::{MEMORY_NOT_PLAIN, MEMORY_UNSURE};
        let mut scopes = Scopes::in_memory(|| "4".repeat(32));
        let chat = "voice-marks-note";
        crate::voice_turns::begin(chat);
        assert_eq!(voice_now(chat, &scopes.begin_by_person(chat)), "said");
        for said in ["calendar.list", "notes.read_notes", "shell.files_look", "web_search", "memory_recall"] {
            assert_eq!(voice_now(chat, &scopes.mark(chat, said)), "said", "{said}");
        }
        // What was read for this answer only: not now, and again once that answer is over.
        for (this, kind) in [("terminal.run", Some(Kind::ThisAnswer)), (MEMORY_UNSURE, None)] {
            assert_eq!(voice_now(chat, &scopes.mark_as(chat, this, kind)), "this_answer", "{this}");
            crate::voice_turns::begin(chat);
            crate::voice_turns::begin(chat);
            assert_eq!(voice_now(chat, &scopes.current(chat)), "said", "{this}");
        }
        for never in ["email.search", "vault.get", "browser.go", "a_tool_nobody_has_named", MEMORY_NOT_PLAIN] {
            scopes.begin_by_person(chat);
            scopes.mark(chat, never);
            crate::voice_turns::begin(chat);
            crate::voice_turns::begin(chat);
            assert_eq!(voice_now(chat, &scopes.mark(chat, "calendar.list")), "whole_chat", "{never}");
        }
        let mut full = scopes.begin_by_person(chat);
        full.read = (0..READS_KEPT).map(|i| format!("notes.read_{i}")).collect();
        assert_eq!(voice_now(chat, &full), "whole_chat", "what came after the last name kept is not known");
        let mut unmarked = scopes.begin_by_person(chat);
        unmarked.unmarked = true;
        assert_eq!(voice_now(chat, &unmarked), "whole_chat", "a mind that marks nothing answered here");
    }

    fn old_chat(read: &[&str]) -> Scope {
        Scope { id: "0".repeat(32), begun: Begun::Start, read: read.iter().map(|s| s.to_string()).collect(), outside: Vec::new(), unmarked: false, voice: Vec::new(), voiced: false }
    }

    #[test]
    fn the_extra_recall_classification_only_changes_the_voice() {
        let mut scopes = Scopes::in_memory(|| "3".repeat(32));
        let chat = "voice-marks-recall";
        scopes.begin_by_person(chat);
        let before = scopes.mark(chat, "memory_recall");
        let after = scopes.mark(chat, yantrik_aloud::marks::MEMORY_NOT_PLAIN);
        assert_eq!(before.read, after.read);
        assert_eq!(scopes.mark(chat, yantrik_aloud::marks::MEMORY_UNSURE).read, before.read);
        assert_eq!(records(&after).last().unwrap().kind, Kind::WholeChat);
    }

    #[test]
    fn an_old_chat_is_made_once_from_its_names_and_its_third_kind_stays() {
        let mut scope = old_chat(&["calendar.list", "os_describe", "shell.read_screen"]);
        migrate(&mut scope, "voice-marks-old");
        assert!(scope.voiced);
        let kinds: Vec<(String, Kind)> = records(&scope).into_iter().map(|h| (h.name, h.kind)).collect();
        assert_eq!(kinds, [("os_describe".to_string(), Kind::WholeChat), ("shell.read_screen".to_string(), Kind::ThisAnswer)]);
        assert_eq!(scope.read.len(), 3, "the names that cards and commands decide by are untouched");
    }

    #[test]
    fn a_read_made_again_in_a_later_turn_is_kept_again_and_the_names_are_not() {
        let mut scopes = Scopes::in_memory(|| "1".repeat(32));
        crate::voice_turns::begin("voice-marks-again");
        scopes.mark_as("voice-marks-again", "terminal.run", Some(Kind::ThisAnswer));
        let first = scopes.current("voice-marks-again");
        crate::voice_turns::begin("voice-marks-again");
        let second = scopes.mark_as("voice-marks-again", "terminal.run", Some(Kind::ThisAnswer));
        assert_eq!(second.read, first.read, "one name in `read`, as always");
        assert_eq!(records(&second).iter().map(|h| h.turn).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_chat_read_back_after_a_restart_has_no_turn_for_what_this_answer_read_and_keeps_the_whole_chat() {
        let kept = vec![Heard::new("os_describe", Kind::ThisAnswer, 9, false).encode(), Heard::new("email.read", Kind::WholeChat, 4, false).encode()];
        let back: Vec<Heard> = after_restart(&kept).iter().map(|text| Heard::decode(text)).collect();
        assert_eq!((back[0].kind, back[0].turn, back[0].loose), (Kind::ThisAnswer, 0, true), "the running turn and the next");
        assert_eq!((back[1].kind, back[1].turn, back[1].loose), (Kind::WholeChat, 4, false));
    }

    #[test]
    fn a_new_chat_has_no_records_and_a_record_that_is_lost_is_the_third_kind() {
        let mut scopes = Scopes::in_memory(|| "2".repeat(32));
        assert!(records(&scopes.begin_by_person("voice-marks-new")).is_empty());
        let mut lost = scopes.current("voice-marks-new");
        lost.voice = vec!["garbage".into()];
        assert_eq!(records(&lost)[0].kind, Kind::WholeChat);
    }
}
