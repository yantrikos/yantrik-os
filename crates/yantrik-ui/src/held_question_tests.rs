use super::*;
use std::rc::Rc;

#[test]
fn only_a_shut_vault_that_holds_the_key_holds_a_question() {
    for (needs, known, protected, unlocked, want, why) in [
        (Needs::VaultKey, true, true, false, true, "locked"),
        (Needs::VaultKey, true, true, true, false, "open"),
        (Needs::VaultKey, true, false, false, false, "an unprotected vault is never locked"),
        (Needs::VaultKey, false, true, false, false, "not read yet: nothing is said of it"),
        (Needs::Nothing, true, true, false, false, "no key, or nothing set up"),
    ] {
        assert_eq!(holds(needs, known, protected, unlocked), want, "{why}");
    }
}

#[test]
fn what_counts_is_where_the_key_is_not_where_the_model_runs() {
    use crate::ai_accounts::account::KeyRef;
    let in_vault = |entry: &str| entry == "groq";
    for (key, want, why) in [
        (KeyRef::None, Needs::Nothing, "Kilo and OVH answer without a key"),
        (KeyRef::Vault { id: "free:groq".into(), fill: None }, Needs::VaultKey, "a free tier's key"),
        (KeyRef::Saved { entry: "groq".into() }, Needs::VaultKey, "a key typed in, at home or not"),
        (KeyRef::Saved { entry: "ollama".into() }, Needs::Nothing, "a saved server without a key"),
    ] {
        assert_eq!(needs_of(&key, in_vault), want, "{why}");
    }
}

type Log = Rc<RefCell<Vec<String>>>;

/// A question held as [`hold`] holds it, without the vault's queue, which is the whole process's.
fn ask(log: &Log, text: &'static str, chosen: &str) -> u64 {
    let log = log.clone();
    put(text, chosen, move |instead| log.borrow_mut().push(instead.unwrap_or(text).to_string()))
}

#[test]
fn a_question_goes_out_once_to_the_mind_it_was_asked_of_and_never_after_it_was_let_go() {
    let _serial = crate::vault_unlock::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let log = Log::default();
    let said = |want: &[&str], why: &str| assert_eq!(*log.borrow(), want, "{why}");

    let one = ask(&log, "one", "");
    release(one, "");
    release(one, "");
    said(&["one"], "once, however often the vault opens");

    let two = ask(&log, "two", "");
    assert!(let_go(), "Not now, or a new chat");
    release(two, "");
    assert!(!let_go(), "nothing is held any more");
    said(&["one"], "let go");

    let (three, four) = (ask(&log, "three", ""), ask(&log, "four", ""));
    release(three, "");
    release(four, "");
    said(&["one", "four"], "the newer one");

    let five = ask(&log, "five", "hermes");
    release(five, "pi");
    said(&["one", "four", OTHER_MIND], "another mind was chosen meanwhile");

    let six = ask(&log, "six", "hermes");
    release(six, "hermes");
    said(&["one", "four", OTHER_MIND, "six"], "the same mind");

    let seven = ask(&log, "seven", "");
    take_unsaid();
    crate::vault_unlock::on_screen_lock();
    crate::vault_unlock::on_screen_unlock();
    release(seven, "");
    said(&["one", "four", OTHER_MIND, "six"], "a screen lock ends it");
    assert_eq!((take_unsaid(), take_unsaid()), (Some(NOT_SENT), None), "and the chat says so, once");

    let eight = ask(&log, "correct horse", "");
    never_the_password("another");
    never_the_password("correct horse");
    release(eight, "");
    said(&["one", "four", OTHER_MIND, "six"], "a password typed in the wrong place is no question");
    assert_eq!(take_unsaid(), None);
}

/// The first question of an empty chat makes the reply box, which took the cursor a tick after the card; at a second question the
/// card did not ask for it again. Both times the password went into a field that shows it (VM 543 and the review, 27 December).
#[test]
fn while_the_card_asks_for_a_password_no_box_takes_keys() {
    let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
    let by_itself: Vec<&str> = lens.lines().map(str::trim).filter(|l| l.contains("composer.focus-input();") && l.contains("if (")).collect();
    assert_eq!(
        by_itself,
        ["if (self.lens-open && !root.password-asked) { composer.focus-input(); }", "if (root.password-asked) { root.password-wanted(); } else { composer.focus-input(); }"],
        "the third is a person's press on \"type instead\""
    );
    assert_eq!(lens.matches("composer.focus-input();").count(), 3);
    assert!(lens.contains("if (root.is-open && !root.chat-mode && !root.password-asked) {"), "nor the search field");
    assert!(lens.contains("closed: root.password-asked;"), "the reply box takes no words meanwhile");
    assert!(lens.contains("changed raise => { root.focus-owed = root.data.person-asked; }"), "each question brings the cursor back");
    let field = include_str!("../../yantrik-ui-kit/slint/composer_field.slint");
    assert!(field.contains("enabled: !root.closed;"));
    let composer = include_str!("../../yantrik-ui-slint/ui/components/chat_composer.slint");
    assert_eq!(composer.matches("!root.closed").count(), 4, "a click, Enter, an empty Enter and the button do nothing");
    assert!(include_str!("../../yantrik-ui-slint/ui/app.slint").contains("password-asked: root.vault-unlock.reason != \"\" && root.vault-unlock.person-asked;"));
    assert!(include_str!("../../yantrik-ui-slint/ui/desktop.slint").contains("password-asked: root.password-asked;"));
}

/// Opening the chat, or a press on its closed box, left the cursor nowhere, and so did "Not now" (VM 543, 27 December).
#[test]
fn the_cursor_is_in_the_card_while_it_asks_and_in_the_chat_once_the_person_answered_it() {
    let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
    assert_eq!(lens.matches("take-cursor(); }").count(), 2, "the chat opened, and made already open");
    assert!(lens.contains("closed-pressed => { root.password-wanted(); }"));
    assert!(lens.contains("changed wanted-back => { root.focus-owed = root.data.person-asked; }"), "never into a card a mind raised");
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    assert!(app.contains("password-wanted => { root.vault-cursor-wanted += 1; }") && app.contains("wanted-back: root.vault-cursor-wanted;"));

    let vault = include_str!("wire/vault.rs");
    let gives = vault.split_once("fn cursor_to_the_chat(").unwrap().1.split_once("\n}").unwrap().0;
    assert!(gives.contains("if !vault_unlock::screen_locked() {"), "under the lock screen the next words are a password");
    assert_eq!(vault.matches("cursor_to_the_chat(&ui);").count(), 2, "the right password, and Not now");
    let by_itself = vault.split_once("fn take_down_when_open(").unwrap().1.split_once("\n}").unwrap().0;
    assert!(!by_itself.contains("cursor_to_the_chat"), "opened by the screen's password: somebody may still be typing one");
}

#[test]
fn a_program_never_raises_the_card_and_every_end_of_a_hold_is_wired() {
    let chat = include_str!("wire/chat.rs");
    let gate = chat.split_once("if crate::held_question::must_wait(&active) {").unwrap().1.split_once("\n    }\n\n    // The builtin keeps its own path").unwrap().0;
    let program = gate.find("if !typed {").expect("words the shell's send_message brought");
    assert!(program < gate.find("raise_for_the_person(").unwrap() && program < gate.find("held_question::hold(").unwrap());
    let new_chat = chat.split_once("fn wire_new_chat(").unwrap().1;
    assert!(new_chat.contains("held_question::let_go()"));
    let vault = include_str!("wire/vault.rs");
    assert!(vault.contains("held_question::never_the_password(") && vault.contains("held_question::take_unsaid()"));
    assert!(vault.contains("on_open(") && vault.contains("vault_unlock::dismiss_when_open()"), "however the vault was opened, the card goes");
    let queue = include_str!("wire/lens_queue.rs");
    assert!(queue.contains("if crate::vault_unlock::screen_locked() || crate::vault_unlock::being_opened() {"), "a queued message waits for the screen, and for its password at the vault");
}

#[test]
fn the_vault_is_being_opened_until_every_try_has_ended() {
    use crate::vault_unlock::{being_opened, Opening};
    let _serial = crate::vault_unlock::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    assert!(!being_opened());
    let (first, second) = (Opening::begin(), Opening::begin());
    drop(first);
    assert!(being_opened());
    drop(second);
    assert!(!being_opened());
}

/// The sleep guard's lock is told twice, the second time up to three seconds after the person is back: by then they may have asked
/// something and be typing their password into the card.
#[test]
fn the_guards_lock_ends_a_question_from_before_it_and_not_one_from_after() {
    use crate::vault_unlock::{on_guards_lock, on_screen_unlock, pending, raise_for_the_person};
    let _serial = crate::vault_unlock::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    on_screen_unlock();
    let log = Log::default();
    take_unsaid();

    ask(&log, "before the sleep", "");
    raise_for_the_person("a reason");
    on_guards_lock(true);
    assert!(!let_go() && pending().is_none(), "the question and its card went with the lock");
    assert_eq!(take_unsaid(), Some(NOT_SENT));

    let after = ask(&log, "back again", "");
    raise_for_the_person("a reason");
    on_guards_lock(false);
    assert!(pending().is_some_and(|p| p.person_asked), "the card stays under the person's fingers");
    release(after, "");
    assert_eq!(*log.borrow(), ["back again"]);
    crate::vault_unlock::dismiss();

    // The shell slept through all of it and hears first of a lock that is over.
    ask(&log, "slept through", "");
    on_guards_lock(false);
    assert!(!let_go());
    on_screen_unlock();
    take_unsaid();
}
