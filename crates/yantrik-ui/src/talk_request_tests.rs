//! The regression list of #2112: a real host, the shell's own answer to a door, and the door's own
//! reading of it. Nothing here stands in for the host, the lookup or the decision.
use std::sync::Arc;

use serde_json::{json, Value};
use yantrik_agent_terminal::HostTokens;
use yantrik_app_runtime::control::{AgentTokenScope, Caller as Peer, CallerScope};
use yantrik_harness::{protocol, Host, Turn};
use yantrik_ipc_contracts::action_kind::ActionKind::{self, *};
use yantrik_ipc_transport::gate::{decide, Authority, Mode};
use yantrik_ipc_transport::reach;
use yantrik_talk::Origin::{self, *};

use super::*;
use crate::agents::{launch, reaches};
use crate::control_agent_terminal::{install_resolver, RESOLVER_TESTS};
use crate::control_agents::{delegating_caller, hand_off, new_agent, send_to_agent};

/// A host whose one harness is this test's process, as the shell makes it. The resolver is the
/// shell's one global, so a desk is held alone.
pub(crate) struct Desk {
    pub host: Host,
    session: String,
    id: &'static str,
    _resolver: std::sync::MutexGuard<'static, ()>,
    _peer: CallerScope,
}

impl Desk {
    pub(crate) fn new(id: &'static str) -> Desk {
        Desk::with(id, json!([]))
    }

    /// The same, its harness showing what it held of a desktop that is gone.
    fn with(id: &'static str, resume: Value) -> Desk {
        let resolver = RESOLVER_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let host = Host::new(vec![]).with_rekeyed(reaches::rekeyed);
        install_resolver(Arc::new(HostTokens::new(host.clone())));
        let peer = CallerScope::enter(Some(Peer { pid: std::process::id() as i32, uid: crate::control_approvals::own_uid(), gid: 0, the_mind: false }));
        let mut desk = Desk { host, session: String::new(), id, _resolver: resolver, _peer: peer };
        desk.attach(resume);
        desk
    }

    fn attach(&mut self, resume: Value) -> Value {
        let hello = json!({ "id": self.id, "name": self.id, "conversations": true, "resume": resume });
        let reply = self.host.handle_from(protocol::ATTACH, &hello, Some(std::process::id()), None).unwrap();
        self.session = reply["session"].as_str().unwrap().to_string();
        reply
    }

    pub(crate) fn main(&self) -> AgentId {
        self.host.ensure_main(self.id).unwrap()
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        self.host.handle_from(method, &params, Some(std::process::id()), None).unwrap()
    }

    pub(crate) fn poll(&self) -> Value {
        self.rpc(protocol::POLL, json!({ "session": self.session }))
    }

    pub(crate) fn done(&self, turn: &Value) {
        self.rpc(protocol::COMPLETE, json!({ "session": self.session, "turn_id": turn["turn_id"] }));
    }

    /// A turn the harness has taken and not ended: its token.
    fn take(&self, asked: Origin) -> (Value, String) {
        self.take_as(&self.main(), asked)
    }

    fn take_as(&self, agent: &AgentId, asked: Origin) -> (Value, String) {
        drop(self.host.send_to(agent, Turn::new("do it").asked(asked)).unwrap());
        let turn = self.poll();
        let token = token(&turn);
        (turn, token)
    }

    /// A turn that has ended: its token.
    pub(crate) fn turn(&self, asked: Origin) -> String {
        let (turn, token) = self.take(asked);
        self.done(&turn);
        token
    }

    /// What an app's door says to a call with `token`: the shell's answer about it, read and held
    /// as every door reads and holds it.
    fn door(&self, token: &str, mode: &str, grade: &str, kind: ActionKind) -> Result<(), String> {
        let digest = reach::token_digest(token);
        let answer = crate::control::reach_answer(&digest, self.host.bearer_by_digest(&digest, reach::token_digest));
        let mut authority = Authority { ceiling: "dangerous".into(), mode: Mode::named(mode), granted: false, asks_above: None };
        authority.held_by(&reach::held_in_reply(&json!({ "result": answer })).unwrap());
        decide(&authority.for_action(Some(kind)), "mail", "act", grade, "")
    }

    /// The same call at the shell's own table, where a card is made or not.
    fn table(&self, token: &str, kind: ActionKind) -> Decision {
        let _token = AgentTokenScope::enter(Some(token.to_string()));
        hold(Decision::Run { unasked: true }, of_the_call(), Some(kind), "mail.act")
    }

    /// Both say the same, for everything a mind may do.
    pub(crate) fn expect(&self, token: &str, origin: Origin) {
        // Auto, and Bypass, each at the most it runs with nobody asked.
        for (mode, grade) in [("auto", "standard"), ("bypass_all", "sensitive")] {
            assert!(self.door(token, mode, "safe", Read).is_ok(), "{origin:?}: a read runs");
            for kind in [Make, Change, Send, Delete] {
                let said = self.door(token, mode, grade, kind);
                match origin {
                    Pressed | Program => assert!(said.is_ok(), "{origin:?} {kind:?} {mode}: {said:?}"),
                    Heard => assert!(said.unwrap_err().starts_with("GRANT: "), "{kind:?} {mode}"),
                    Phone => assert!(said.unwrap_err().starts_with("PHONE: "), "{kind:?} {mode}"),
                }
            }
        }
        for kind in [Make, Change, Send, Delete] {
            let said = self.table(token, kind);
            match origin {
                Pressed | Program => assert!(matches!(said, Decision::Run { .. }), "{kind:?}"),
                Heard => assert!(matches!(said, Decision::Ask), "{kind:?}"),
                Phone => assert!(matches!(said, Decision::Refuse { .. }), "{kind:?}"),
            }
        }
        assert!(matches!(self.table(token, Read), Decision::Run { .. }));
    }
}

fn token(turn: &Value) -> String {
    turn["agent_token"].as_str().unwrap_or_else(|| panic!("no turn: {turn}")).to_string()
}

fn with<R>(token: &str, f: impl FnOnce() -> R) -> R {
    let _token = AgentTokenScope::enter(Some(token.to_string()));
    f()
}

#[test]
fn a_late_call_is_judged_by_its_own_request_after_the_next_has_begun() {
    for (first, second) in [(Heard, Pressed), (Pressed, Heard), (Phone, Pressed), (Heard, Program)] {
        let desk = Desk::new("talk-late");
        let one = desk.turn(first);
        desk.expect(&one, first);
        let (running, two) = desk.take(second);
        desk.expect(&two, second);
        desk.expect(&one, first);
        desk.done(&running);
        desk.expect(&one, first);
        desk.expect(&two, second);
    }
}

#[test]
fn a_person_who_types_is_never_asked_twice_nor_given_another_token() {
    let desk = Desk::new("talk-typed");
    let first = desk.turn(Pressed);
    for _ in 0..100 {
        assert_eq!(desk.turn(Pressed), first);
    }
    desk.expect(&first, Pressed);
}

/// A helper's token is its own, as strict as the call that started it, and stays so while its giver
/// goes on with something else.
#[test]
fn a_helper_is_asked_as_its_giver_was_and_never_better() {
    for (giver, later) in [(Heard, Pressed), (Pressed, Heard)] {
        let desk = Desk::new("talk-helper");
        let (running, parent) = desk.take(giver);
        let started = with(&parent, || new_agent(&desk.host, &delegating_caller().unwrap(), "talk-helper", "a part of it")).unwrap();
        let helper = AgentId(started["agent"].as_str().unwrap().to_string());
        let part = desk.poll();
        assert_eq!(part["conversation"], helper.conversation());
        desk.expect(&token(&part), giver);
        desk.done(&running);
        // The giver is asked something else, in another way. The helper is still at its part.
        let (running, next) = desk.take(later);
        desk.expect(&next, later);
        desk.expect(&token(&part), giver);
        desk.done(&part);
        settled(&helper);
        // It is told more by the new request: the stricter of the two, whichever that is.
        with(&next, || send_to_agent(&desk.host, &delegating_caller().unwrap(), &helper, "and this")).unwrap();
        let more = desk.poll();
        desk.expect(&token(&more), Heard);
        desk.done(&more);
        desk.done(&running);
        settled(&helper);
        // The person types in its own pane: that turn is pressed, and what it does late of the others is not.
        launch::send_on(&desk.host, &helper, "typed in the pane", Pressed).unwrap();
        let typed = desk.poll();
        desk.expect(&token(&typed), Pressed);
        desk.expect(&token(&more), Heard);
        desk.done(&typed);
        desk.host.stop_agent(&helper);
    }
}

fn settled(agent: &AgentId) {
    for _ in 0..200 {
        if crate::agents::store().read(|s| s.agent(agent).is_some_and(|a| a.open_turn().is_none())) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the helper's turn did not end in the store");
}

/// With an argument that says who calls and no token to show for it, nothing is taken on trust.
#[test]
fn work_handed_over_with_no_proof_counts_as_heard() {
    let desk = Desk::new("talk-claimed");
    let me = Caller::Agent(desk.main());
    assert_eq!(handed_by(&me), Heard);
    let pressed = desk.turn(Pressed);
    assert_eq!(with(&pressed, || handed_by(&me)), Pressed);
    assert_eq!(with(&pressed, || handed_by(&Caller::Agent(AgentId::new("talk-claimed", "c-other")))), Heard, "another's token");
    assert_eq!(with("0123", of_the_call), Heard, "a token that is not believed");
    assert_eq!((of_the_call(), handed_by(&Caller::NoAgent)), (Program, Program), "the person's own `yos`, or a program");
}

#[test]
fn a_retired_token_starts_nothing_new() {
    let desk = Desk::new("talk-retired");
    let pressed = desk.turn(Pressed);
    assert!(with(&pressed, delegating_caller).is_ok());
    let heard = desk.turn(Heard);
    for begun in [with(&pressed, delegating_caller).map(drop), with(&pressed, refuse_retired)] {
        assert!(begun.unwrap_err().contains("starts nothing new"));
    }
    assert!(with(&heard, delegating_caller).is_ok());
    desk.expect(&pressed, Pressed);
}

/// What a role may touch is on every token the role's agent has, before it has it.
#[test]
fn a_role_is_held_on_its_new_token_and_on_its_old_one() {
    let desk = Desk::new("pi");
    let catalog = crate::agents::catalog::Catalog::from_layers(&crate::agents::catalog::SHIPPED, &[]);
    let (running, parent) = desk.take(Heard);
    let handed = with(&parent, || hand_off(&desk.host, &delegating_caller().unwrap(), &catalog, "scribe", "write it down", "")).unwrap();
    let first = desk.poll();
    let held = reaches::lookup(&token(&first)).expect("held from the first");
    desk.done(&first);
    settled(&handed.agent);
    launch::send_on(&desk.host, &handed.agent, "typed in its pane", Pressed).unwrap();
    let second = desk.poll();
    assert_eq!(second["rekeyed"], true);
    for token in [token(&first), token(&second)] {
        assert_eq!(reaches::lookup(&token), Some(held.clone()));
        assert_eq!(reaches::read_as_a_door(&token).unwrap(), Some(held.clone()));
    }
    desk.done(&second);
    desk.done(&running);
    crate::control_agents::stop_agent(&desk.host, &Caller::NoAgent, &handed.agent).unwrap();
    assert_eq!((reaches::lookup(&token(&first)), reaches::lookup(&token(&second))), (None, None));
}

/// The hold of a turn from a phone begins on one token and ends on another: the role is under both again.
#[test]
fn a_role_is_held_on_every_token_after_a_phones_turn() {
    let desk = Desk::new("pi");
    let catalog = crate::agents::catalog::Catalog::from_layers(&crate::agents::catalog::SHIPPED, &[]);
    let handed = hand_off(&desk.host, &Caller::NoAgent, &catalog, "scribe", "write it down", "").unwrap();
    let first = desk.poll();
    let role = reaches::lookup(&token(&first)).unwrap();
    desk.done(&first);
    let hold = reaches::hold_remote(&desk.host, &handed.agent).unwrap();
    let (turn, away) = desk.take_as(&handed.agent, Phone);
    for token in [&token(&first), &away] {
        assert_eq!(reaches::lookup(token).unwrap().asks_above.as_deref(), Some("safe"));
    }
    desk.done(&turn);
    drop(hold);
    for token in [&token(&first), &away] {
        assert_eq!(reaches::lookup(token), Some(role.clone()));
    }
    crate::control_agents::stop_agent(&desk.host, &Caller::NoAgent, &handed.agent).unwrap();
}

/// Words that wait in the Lens's queue behind a turn of the other kind.
#[test]
fn a_queued_send_is_asked_as_it_was_said() {
    use crate::turn_source::{asked_as, from_the_composer, mic_press, request_origin, spoken};
    use crate::wire::lens_queue::Queue;
    let desk = Desk::new("talk-queue");
    let typed: fn() -> Origin = || from_the_composer(request_origin);
    let heard: fn() -> Origin = || spoken(request_origin);
    let talk_key: fn() -> Origin = || mic_press(|| spoken(request_origin));
    for (running, said, origin) in [(Pressed, heard, Heard), (Heard, typed, Pressed), (Heard, talk_key, Pressed)] {
        let (turn, now) = desk.take(running);
        let mut queue = Queue::default();
        queue.hold("and then", &desk.main(), "Test", 1, true, || 0);
        queue.mark_asked(said());
        assert!(queue.due(|_| true, 1).is_none());
        desk.done(&turn);
        let held = queue.due(|_| false, 1).unwrap();
        let queued = desk.turn(asked_as(held.asked, request_origin));
        desk.expect(&queued, origin);
        desk.expect(&now, running);
    }
}

#[test]
fn a_harness_that_comes_back_and_a_shell_that_starts_again_confer_no_press() {
    let mut desk = Desk::new("talk-back");
    let pressed = desk.turn(Pressed);
    let heard = desk.turn(Heard);
    desk.attach(json!([{ "conversation": "main", "agent_token": pressed }]));
    desk.expect(&pressed, Pressed);
    desk.expect(&heard, Heard);
    assert!(with(&pressed, refuse_retired).is_err(), "shown again, and still retired");
    assert_eq!(desk.turn(Heard), heard, "what it showed is not what it is given");
    drop(desk);
    // The desktop starts again, and the harness shows it the pressed one.
    let desk = Desk::with("talk-back", json!([{ "conversation": "main", "agent_token": pressed }]));
    desk.expect(&pressed, Heard);
    let typed = desk.turn(Pressed);
    assert_ne!(typed, pressed);
    desk.expect(&typed, Pressed);
    desk.expect(&pressed, Heard);
}

#[test]
fn after_thirty_two_more_a_token_is_nobodys_at_the_door_too() {
    let desk = Desk::new("talk-many");
    let first = desk.turn(Heard);
    for n in 0..33 {
        desk.turn(if n % 2 == 0 { Pressed } else { Heard });
    }
    let digest = reach::token_digest(&first);
    let answer = crate::control::reach_answer(&digest, desk.host.bearer_by_digest(&digest, reach::token_digest));
    assert_eq!(answer, json!({ "reach": null, "known": false, "origin": null, "agent": null }));
    assert!(with(&first, || crate::control_agent_terminal::calling_agent()).unwrap().is_err(), "the shell's own doors refuse it");
}

/// A recipe's agents begin later: they are asked as the strictest request its asker started one in,
/// and as heard when nobody can say.
#[test]
fn a_recipes_work_is_asked_as_the_recipe_was() {
    let desk = Desk::new("talk-recipe");
    let me = desk.main();
    assert_eq!(of_recipe(None), Program);
    assert_eq!(of_recipe(Some(&me)), Heard, "nobody witnessed it");
    let pressed = desk.turn(Pressed);
    with(&pressed, || note_recipe(&Caller::Agent(me.clone())));
    assert_eq!(of_recipe(Some(&me)), Pressed);
    let heard = desk.turn(Heard);
    with(&heard, || note_recipe(&Caller::Agent(me.clone())));
    let pressed = desk.turn(Pressed);
    with(&pressed, || note_recipe(&Caller::Agent(me.clone())));
    assert_eq!(of_recipe(Some(&me)), Heard);
}

#[test]
fn a_refusal_always_stands_and_a_phone_is_never_asked_for() {
    for origin in [Pressed, Program, Heard, Phone] {
        let plan = hold(Decision::Refuse { why: "plan".into() }, origin, Some(Change), "x.y");
        assert!(matches!(plan, Decision::Refuse { why } if why == "plan"));
    }
    for kind in [Some(Read), Some(Change), None] {
        assert!(matches!(hold(Decision::Ask, Phone, kind, "x.y"), Decision::Refuse { .. }), "no card, for a read either");
    }
    assert!(matches!(hold(Decision::Run { unasked: false }, Heard, None, "x.y"), Decision::Ask), "what declares nothing is no read");
}
