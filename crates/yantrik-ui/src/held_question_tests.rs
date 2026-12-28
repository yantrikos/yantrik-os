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

    // Opening the vault first creates a new ticket for the press. A duplicate
    // vault callback, an old press and a second press cannot consume it.
    let after = Rc::new(std::cell::Cell::new(0));
    let resumed = after.clone();
    let messages = log.clone();
    let vault = put("first", "pi", move |reason| {
        assert!(reason.is_none());
        resumed.set(ask(&messages, "first", "pi"));
    });
    release(vault, "pi");
    release(vault, "pi");
    let press = after.get();
    assert!(waiting(press));
    finish(vault, "pi", || panic!("a stale ticket wrote an answer"));
    finish(press, "pi", || None);
    finish(press, "pi", || panic!("the press was replayed"));
    assert_eq!(log.borrow().iter().filter(|m| **m == "first").count(), 1);
    let changed = ask(&log, "again", "pi");
    finish(changed, "another", || panic!("a different mind wrote an answer"));
    assert_eq!(log.borrow().last().map(String::as_str), Some(OTHER_MIND));
    let locked = put_for("private", "", true, |_| panic!("sent after a lock"));
    let_go_unsaid();
    finish(locked, "", || panic!("wrote after a lock"));
    assert!(take_unsaid().unwrap().contains("screen locked"));
    assert!(take_unsaid().is_none());
}

/// The first question of an empty chat makes the reply box, which took the cursor a tick after the card; at a second question the
/// card did not ask for it again. Both times the password went into a field that shows it (VM 543 and the review, 27 December).
#[test]
fn while_the_card_asks_for_a_password_no_box_takes_keys() {
    let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
    let by_itself: Vec<&str> = lens.lines().map(str::trim).filter(|l| l.contains("composer.focus-input();") && l.contains("if (")).collect();
    assert_eq!(
        by_itself,
        [
            "if (self.lens-open && !root.yields) { composer.focus-input(); }",
            "if (root.password-asked) { root.password-wanted(); } else if (!root.yields) { composer.focus-input(); }",
            "if (root.password-asked) { root.password-wanted(); } else { composer.focus-input(); }",
        ],
        "the third is a person's press on a starter, and the one with no condition on \"type instead\""
    );
    assert_eq!(lens.matches("composer.focus-input();").count(), 4);
    assert!(lens.contains("if (root.is-open && !root.chat-mode && !root.yields) {"), "nor the search field");
    assert!(lens.contains("closed: root.password-asked;"), "the reply box takes no words meanwhile");
    assert!(lens.contains("changed raise => { root.focus-owed = root.data.person-asked; }"), "each question brings the cursor back");
    let field = include_str!("../../yantrik-ui-kit/slint/composer_field.slint");
    assert!(field.contains("enabled: !root.closed;"));
    let composer = include_str!("../../yantrik-ui-slint/ui/components/chat_composer.slint");
    assert_eq!(composer.matches("!root.closed").count(), 6, "a click, Enter, empty Enter, Send, a new picker question and focus after a pick all wait");
    assert!(composer.contains("if (!root.closed && PickerState.pick-ticket"));
    assert!(composer.contains("if (!root.closed) { input.focus-input(); }"));
    assert!(include_str!("../../yantrik-ui-slint/ui/app.slint").contains("password-asked: root.vault-unlock.reason != \"\" && root.vault-unlock.person-asked;"));
    assert!(include_str!("../../yantrik-ui-slint/ui/desktop.slint").contains("password-asked: root.password-asked;"));
}

/// Opening the chat, or a press on its closed box, left the cursor nowhere, and so did "Not now" (VM 543, 27 December).
#[test]
fn the_cursor_is_in_the_card_while_it_asks_and_in_the_chat_once_the_person_put_it_away() {
    let lens = include_str!("../../yantrik-ui-slint/ui/components/intent_lens.slint");
    assert_eq!(lens.matches("take-cursor(); }").count(), 2, "the chat opened, and made already open");
    assert!(lens.contains("closed-pressed => { root.password-wanted(); }"));
    assert!(lens.contains("changed wanted-back => { root.focus-owed = root.data.person-asked; }"), "never into a card a mind raised");
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    // The behaviour itself is held by yantrik-ui-kit's `password_card_cursor`, over the same wiring as these lines.
    for wired in [
        "password-asked: root.vault-unlock.reason != \"\" && root.vault-unlock.person-asked;",
        "password-typing: root.vault-card-up && root.vault-cursor-here;",
        "password-wanted => { root.vault-cursor-wanted += 1; root.vault-card-wanted(); }",
        "chat-cursor-asked: root.chat-cursor-asked;",
        "wanted-back: root.vault-cursor-wanted;",
        "cursor-moved(here) => { root.vault-cursor-here = here; }",
        "changed vault-card-up => { if (!root.vault-card-up) { root.vault-cursor-here = false; } }",
    ] {
        assert!(app.contains(wired), "{wired}");
    }

    let vault = include_str!("wire/vault.rs");
    let gives = vault.split_once("fn cursor_to_the_chat(").unwrap().1.split_once("\n}").unwrap().0;
    assert!(gives.contains("if !vault_unlock::screen_locked() && vault_unlock::pending().is_none() {"), "under the lock screen, or with another card up, the next words are a password");
    assert_eq!(vault.matches("cursor_to_the_chat(&ui);").count(), 1);
    let not_now = vault.split_once("fn wire_dismiss(").unwrap().1.split_once("\n}").unwrap().0;
    assert!(not_now.contains("cursor_to_the_chat(&ui);"), "after a password nobody takes it: it may be typed a second time");
}

#[test]
fn a_program_never_raises_the_card_and_every_end_of_a_hold_is_wired() {
    let chat = include_str!("wire/chat.rs");
    let gate = chat.split_once("if crate::held_question::must_wait(&active) {").unwrap().1.split_once("forward_question::before_send").unwrap().0;
    let program = gate.find("if !typed {").expect("words the shell's send_message brought");
    assert!(program < gate.find("ask_the_person(").unwrap() && program < gate.find("held_question::hold(").unwrap());
    let ask = include_str!("wire/vault.rs").split_once("fn ask_the_person(").unwrap().1.split_once("\n}").unwrap().0;
    let up = ask.find("raise_for_the_person(").unwrap();
    assert!(up < ask.find("card_in_front()").unwrap(), "the keyboard comes with the card, out of an app beside the chat");
    let vault = include_str!("wire/vault.rs");
    assert!(vault.contains("ui.on_vault_card_wanted(card_in_front)") && vault.split_once("fn card_in_front(").unwrap().1.split_once("
}").unwrap().0.contains("windows::raise_shell()"));
    let app = include_str!("../../yantrik-ui-slint/ui/app.slint");
    assert!(app.contains("root.vault-cursor-wanted += 1; root.vault-card-wanted();"), "a press on the closed reply box");
    for asks in [chat, include_str!("picker/mod.rs")] {
        assert!(asks.contains("vault::ask_the_person(&ui)") && !asks.contains("raise_for_the_person("));
    }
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

/// Two tries in flight: the second answer took down, or put its words on, whatever card was up by then.
#[test]
fn an_answer_is_only_for_the_card_it_was_typed_into() {
    use crate::vault_unlock::{dismiss, dismiss_answered, pending, raise, set_prompt_error};
    let _serial = crate::vault_unlock::TEST_SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    dismiss();
    raise("one", false);
    let first = pending().map(|p| p.raise);
    dismiss_answered(first);
    assert!(pending().is_none());
    raise("two", false);
    dismiss_answered(first);
    set_prompt_error(first, "That did not open it.");
    assert_eq!(pending().map(|p| (p.reason, p.error)), Some(("two".to_string(), String::new())));
    set_prompt_error(pending().map(|p| p.raise), "That did not open it.");
    assert!(pending().is_some_and(|p| !p.error.is_empty()));
    dismiss();
}

#[test]
fn ask_once_the_vault_then_consent_before_a_persons_turn() {
    let chat = include_str!("wire/chat.rs");
    let send = chat.split_once("fn hand_over(").unwrap().1;
    assert!(send.contains("forward_question::before_send"));
    assert!(send.find("held_question::must_wait").unwrap() < send.find("forward_question::before_send").unwrap());
    assert!(send.find("forward_question::before_send").unwrap() < send.find("builtin_turn(").unwrap());
}

#[test]
fn ask_once_an_assignment_cannot_write_a_forwarding_address_to_a_mind() {
    let plan = include_str!("wire/harness_provider.rs").split_once("pub(crate) fn plan(").unwrap().1;
    assert!(plan.split_once("adapter.plan(").unwrap().0.contains("forwards::"));
}

#[test]
fn ask_once_onboarding_cannot_advance_after_a_failed_write() {
    let page = include_str!("../../yantrik-ui-slint/ui/onboarding_first_run.slint");
    let after = page.split_once("root.sharing-chosen(root.sharing-mode());").unwrap().1;
    assert!(after.split_once("root.finished()").unwrap().0.contains("sharing-words"));
}
