//! Messages that are saved before they are sent, across a change of the agent's token.
use super::*;
use yantrik_harness::host::Witness;
use yantrik_talk::Origin::{self as Asked, *};

/// The shell's own file is tested where it is; here it is enough that one is there.
fn open(desk: &Desk) -> Host {
    let kept = crate::asked_kept::Kept::at(desk.0.path().join("asked.json"), |_| true);
    desk.open().with_witness(Arc::new(kept) as Arc<dyn Witness>)
}

/// A harness that may take every kind of turn.
fn attach(h: &Host) -> String {
    let hello = json!({"id":"durable-test","name":"Test","conversations":true,"no_shell_of_its_own":true});
    call(h, protocol::ATTACH, hello).unwrap()["session"].as_str().unwrap().into()
}

fn say(h: &Host, agent: &AgentId, text: &str, asked: Asked) -> Answer {
    send(h, &AgentMeta::new(agent.clone(), "Test"), Turn::new(text).asked(asked), None, None).unwrap()
}

fn named(h: &Host, job: &Value) -> Option<(Asked, bool)> {
    h.bearer(job["agent_token"].as_str().unwrap_or_else(|| panic!("{job}"))).map(|b| (b.origin, b.retired))
}

fn end(h: &Host, s: &str, job: &Value) {
    call(h, protocol::COMPLETE, json!({"session":s, "turn_id":job["turn_id"]})).unwrap();
}

/// Both wait while a typed one runs, so both are saved under its token. The spoken one changes it,
/// and the typed one behind it must still be known for the agent's.
#[test]
fn saved_messages_outlive_a_change_of_token() {
    let desk = Desk::new();
    let h = open(&desk);
    let s = attach(&h);
    let agent = h.start_agent("durable-test").unwrap();
    let _one = say(&h, &agent, "typed", Pressed);
    let one = poll(&h, &s);
    let (_two, _three) = (say(&h, &agent, "spoken", Heard), say(&h, &agent, "typed too", Pressed));
    end(&h, &s, &one);
    let two = poll(&h, &s);
    assert_eq!((two["text"].as_str(), named(&h, &two)), (Some("spoken"), Some((Heard, false))));
    assert_eq!(named(&h, &one), Some((Heard, true)));
    end(&h, &s, &two);
    let three = poll(&h, &s);
    assert_eq!((three["text"].as_str(), named(&h, &three)), (Some("typed too"), Some((Pressed, false))));
}

/// How a message was asked is kept with it: a restart asks no more of a typed one and no less of a
/// heard one. One that an older desktop saved has no word of it and is as a program's.
#[test]
fn a_saved_message_that_outlives_the_shell_is_asked_as_it_was() {
    for asked in [Pressed, Heard] {
        let desk = Desk::new();
        let h = open(&desk);
        attach(&h);
        let agent = h.start_agent("durable-test").unwrap();
        let _rx = say(&h, &agent, "saved", asked);
        drop(h);
        let h = open(&desk);
        let s = attach(&h);
        assert_eq!(named(&h, &poll(&h, &s)), Some((asked, false)));
    }
    assert_eq!((asked_in(None), asked_in(Some("shouted"))), (Program, Heard));
}
