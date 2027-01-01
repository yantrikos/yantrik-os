//! Messages that are saved before they are sent, across a change of the agent's token.
use super::*;
use yantrik_talk::Origin::{self as Asked, *};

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
    let h = desk.open();
    let s = attach(&h);
    let agent = h.start_agent("durable-test").unwrap();
    let _one = say(&h, &agent, "typed", Pressed);
    let one = poll(&h, &s);
    let (_two, _three) = (say(&h, &agent, "spoken", Heard), say(&h, &agent, "typed too", Pressed));
    end(&h, &s, &one);
    let two = poll(&h, &s);
    assert_eq!((two["text"].as_str(), named(&h, &two)), (Some("spoken"), Some((Heard, false))));
    assert_eq!(named(&h, &one), Some((Pressed, true)));
    end(&h, &s, &two);
    let three = poll(&h, &s);
    assert_eq!((three["text"].as_str(), named(&h, &three)), (Some("typed too"), Some((Pressed, false))));
}

/// How a message was asked is not in the file, and a file that says so is not believed.
#[test]
fn a_saved_message_that_outlives_the_shell_counts_as_heard() {
    let desk = Desk::new();
    let h = desk.open();
    attach(&h);
    let agent = h.start_agent("durable-test").unwrap();
    let _rx = say(&h, &agent, "typed", Pressed);
    let path = desk.path(&h, 1);
    assert!(!fs::read_to_string(&path).unwrap().to_lowercase().contains("pressed"));
    drop(h);
    let h = desk.open();
    let s = attach(&h);
    assert_eq!(named(&h, &poll(&h, &s)), Some((Heard, false)));
}
