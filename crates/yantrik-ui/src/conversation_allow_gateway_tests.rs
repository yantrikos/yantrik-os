//! Round 3 of #1522: a gateway turn is the Lens's by the host's in-flight origin, and the
//! conversation press is the answer only.
use super::*;
use crate::mind_mode::{Bypass, Declared, Decision, Modes};
use std::time::{Duration, Instant, SystemTime};
use yantrik_harness::{protocol::Origin, AgentEntry, AgentId, AgentState};

/// The same guard as `conversation_allow::tests`: the two modules share one store.
fn serial() -> MutexGuard<'static, ()> {
    test_serial()
}

fn row(harness: &str, state: AgentState, turns: u32, queued: usize, origin: Option<Origin>) -> AgentEntry {
    AgentEntry {
        id: AgentId::new(harness, AgentId::MAIN),
        harness: harness.into(),
        harness_name: harness.into(),
        conversations: false,
        state,
        started: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000),
        turns,
        queued,
        last: None,
        origin,
    }
}

fn phone() -> Origin {
    Origin { channel: "telegram".into(), remote: true, ..Origin::desk() }
}

/// Finding A: in a queued follow-up's turn N+1, before its first chunk, the call is still the Lens
/// conversation (the host's in-flight origin says so), reaches the same record, and so hand-offs
/// and new addresses still ask. Goes through `active_turn_in`, `followed` (`own_answer`'s Lens
/// branch) and `key_has_read` (`caller_turn_has_read_private`'s Lens branch).
#[test]
fn a_queued_follow_up_in_a_lens_chat_is_still_the_lens_conversation_before_its_first_chunk() {
    let _g = serial();
    let h = "gwr3a";
    let lens = || "scope-r3a".to_string();
    let turn_n = active_turn_in(h, &[row(h, AgentState::Thinking, 3, 0, Some(Origin::desk()))], lens);
    // N has ended and the host started N+1: no chunk has reached the shell, the agents store has
    // no open turn, and the host's row says the assignment came from the Lens.
    let turn_n1 = active_turn_in(h, &[row(h, AgentState::Thinking, 4, 0, Some(Origin::desk()))], lens);
    assert_eq!(turn_n.as_deref(), Some("gwr3a:main@scope-r3a"));
    assert_eq!(turn_n, turn_n1, "the follow-up is the same conversation");
    let key = turn_n1.unwrap();

    // Turn N read private state, into the Lens scope.
    let said = followed(h, &key, Some("os_describe"), false);
    assert_eq!((said["follows"].clone(), said["kind"].clone()), (true.into(), "lens".into()));
    assert_eq!(said["read"], serde_json::json!(["os_describe"]));
    assert!(key_has_read(&key), "N+1 reads what N read");
    assert_eq!(followed(h, &key, None, false)["scope"], said["scope"], "and the bridge is told the same scope");

    // Hand-offs and a new web address ask, whatever answer the chat holds.
    for (app, action) in [("shell", "new_agent"), ("shell", "send_to_agent"), ("browser", "go")] {
        for answered in [false, true] {
            let got = crate::taint_ask::resolve_in(Decision::Run { unasked: false }, false, None, key_has_read(&key), app, action, "", answered);
            assert_eq!(got, Decision::Ask, "{app}.{action} (answer held: {answered}) still asks in N+1");
        }
    }

    // What the store used to decide, and a non-Lens turn, are different conversations.
    for other in [None, Some(phone())] {
        let k = active_turn_in(h, &[row(h, AgentState::Thinking, 4, 0, other)], lens).unwrap();
        assert_eq!(k, "gwr3a:gateway@turn-1000-4");
        assert_eq!(followed(h, &k, None, false)["kind"], "turn");
        assert!(!key_has_read(&k), "a turn that is not the Lens's starts with nothing read");
    }
    assert_eq!(active_turn_in(h, &[row(h, AgentState::Queued, 4, 1, Some(Origin::desk()))], lens), None, "not yet taken: unplaced");
    assert_eq!(active_turn_in(h, &[row("other", AgentState::Thinking, 4, 0, Some(Origin::desk()))], lens), None, "another harness's row");
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/conversation_allow.rs")).unwrap();
    let code = src.split("#[cfg(test)]").next().unwrap();
    assert!(!code.contains("open_turn") && !code.contains("TurnOrigin"), "Lens-ness is never the agents store's");
}

/// Finding B: the conversation press makes no session rule, so after Bypass lapses to Auto an
/// untainted command from another mind still asks.
#[test]
fn the_conversation_press_makes_no_session_rule() {
    let _g = serial();
    *state() = State::default();
    note_pending("req-b", "pi:c-9".into());
    assert!(answered_in(Mode::Bypass, "req-b"), "a card that offered the conversation: the press is that answer");
    assert!(!answered_in(Mode::Bypass, "req-b"), "spent");
    assert!(!answered_in(Mode::Bypass, "never-raised"), "any other card: not a conversation press, so it keeps its session rule");
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control_approvals.rs")).unwrap();
    assert!(src.contains("card.filter(|c| !conversation && !crate::approval_whole::is_question("), "no rule on a conversation press");
    assert!(src.contains("let conversation = match approvals::grant_for_session(&id) {"));

    let open = Declared { cannot_be_undone: false, open_ended: true, take_back: false, kind: None, own: yantrik_ipc_transport::make_list::Own::NOTHING };
    let t0 = Instant::now();
    let later = t0 + Duration::from_secs(16 * 60);
    let lapse = |rule: bool| {
        let mut modes = Modes::new(Mode::Ask);
        modes.person_set_mode(Mode::Bypass, Bypass::Minutes15, t0, 0);
        if rule {
            modes.person_add_rule("", "terminal", "run", "sensitive", "Run a command.").unwrap();
        }
        modes.decide("", "sensitive", "terminal", "run", open, "dangerous", later)
    };
    assert_eq!(lapse(false), Decision::Ask, "Bypass lapsed to Auto, no rule: another mind's untainted command asks");
    *state() = State::default();
}

/// Finding B: the sentence is under the buttons, wrapped, not elided.
#[test]
fn the_sentence_is_under_the_buttons_and_wraps() {
    let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../yantrik-ui-slint/ui/components");
    let lens = std::fs::read_to_string(ui.join("intent_lens.slint")).unwrap();
    let at = lens.find(COVERS).expect("the card draws the sentence");
    let allow = lens.find("clicked => { root.allow(); }").unwrap();
    assert!(at > allow, "after the Decline / Allow buttons");
    let block = &lens[lens[..at].rfind("if root.data.can-session").unwrap()..at + COVERS.len() + 300];
    let block = block.split("}\n").next().unwrap();
    assert!(block.contains("root.data.conversation") && block.contains("wrap: word-wrap") && !block.contains("elide"), "{block}");
    let row = std::fs::read_to_string(ui.join("session_allow_row.slint")).unwrap();
    assert!(row.contains("if !root.conversation : Text"), "the row keeps no sentence on a conversation card");
}

/// Finding E: a phone turn of the same `main` reads private state; in the next Lens turn the mind
/// still holds it, so hand-offs and a new web address still ask.
#[test]
fn a_phone_turns_reads_join_the_lens_scope_in_the_next_lens_turn() {
    let _g = serial();
    let h = "gwr4e";
    let lens = || "scope-r4e".to_string();
    let phone_key = active_turn_in(h, &[row(h, AgentState::Thinking, 5, 0, Some(phone()))], lens).unwrap();
    assert_eq!(phone_key, "gwr4e:gateway@turn-1000-5");
    assert_eq!(followed(h, &phone_key, Some("os_describe"), false)["kind"], "turn");
    assert!(key_has_read(&phone_key));

    let key = active_turn_in(h, &[row(h, AgentState::Thinking, 6, 0, Some(Origin::desk()))], lens).unwrap();
    assert_eq!(key, "gwr4e:main@scope-r4e");
    assert!(key_has_read(&key), "the Lens turn reads what the phone turn read");
    for (app, action) in [("shell", "new_agent"), ("shell", "send_to_agent"), ("browser", "go")] {
        let got = crate::taint_ask::resolve_in(Decision::Run { unasked: false }, false, None, key_has_read(&key), app, action, "", false);
        assert_eq!(got, Decision::Ask, "{app}.{action} asks in the Lens turn after a tainted phone turn");
    }
    assert_eq!(followed(h, &key, None, false)["read"], serde_json::json!(["os_describe"]));
    assert!(!key_has_read(&phone_key), "the turn's reads moved to the Lens scope");
}

/// Round 4 (#2049): two helpers in plain Bypass. The Allow pressed for a card of one is not remembered, so the other's commands
/// still ask; the key the bridge's call would be answered under for an Allow does not exist, though the marks have theirs.
#[test]
fn one_allow_does_not_cover_two_helpers_and_a_lone_helper_is_not_remembered_either() {
    let _g = serial();
    let h = "gwr4";
    let (a, b) = (format!("{h}:c-a"), format!("{h}:c-b"));
    let at = |id: &str, began: u64| crate::gateway_turn::tests::working(id, began);
    let two = [crate::gateway_turn::tests::idle(&format!("{h}:main")), at(&a, 500), at(&b, 600)];
    let lens = || "scope-r4".to_string();
    assert!(active_turn_in(h, &two, lens).is_some(), "the marks go both ways, under the helpers' shared key");
    let allow_key = key_for(h, "gateway", lens, || allow_turn_in(h, &two, lens));
    assert_eq!(allow_key, None, "no Allow can be bound to the helpers' shared key");
    let one = [crate::gateway_turn::tests::idle(&format!("{h}:main")), at(&a, 500)];
    assert_eq!(key_for(h, "gateway", lens, || allow_turn_in(h, &one, lens)), None, "a lone helper: not remembered");
    // The shared key itself never holds an answer: nothing was noted for it.
    let shared = active_turn_in(h, &two, lens).unwrap();
    assert!(!allowed_in(Mode::Bypass, &shared), "an Allow was never taken for it");
}
