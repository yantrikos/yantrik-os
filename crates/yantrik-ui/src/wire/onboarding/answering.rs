//! First-run checks of the actual Lens answerer. A harness gets a fresh conversation: no test
//! prompts in the person's chat, no borrowing a credential, no writing private test data.
use super::{CheckKind, MindRows, Proof};
use crate::wire::harness;
use std::time::{Duration, Instant};
use yantrik_harness::{Answer, Chunk, Event, Host, Turn};

fn active(host: &Host) -> Option<yantrik_harness::Entry> {
    host.list().into_iter().find(|e| e.active && !e.builtin)
}

fn changed(checked: &str, attached: Option<&str>) -> bool {
    checked != attached.unwrap_or("companion")
}

pub(super) fn needs_check(host: &Host, checked: &str) -> bool {
    // An active id can outlive its connection. Use the same fallback as current().
    changed(checked, active(host).as_ref().map(|e| e.id.as_str()))
}

fn wait_while(until: Instant, mut pending: impl FnMut() -> bool) {
    while Instant::now() < until && pending() {
        std::thread::sleep(Duration::from_millis(150));
    }
}

pub(super) fn current() -> Option<MindRows> {
    let host = harness::host()?;
    // Sharing and installation may have just started the normal handover. Wait on
    // this worker only, then use the very same decision as the shell's refresh.
    if crate::wire::settings::chosen_mind().is_empty() && crate::default_mind::which() == "mind" {
        // An install can outlast the interval between choosing and sharing. Don't
        // spend a second model request on a temporary Companion while it runs.
        let until = Instant::now() + Duration::from_secs(45);
        wait_while(until, crate::default_mind::setting_up);
        crate::default_mind::settle();
        if crate::default_mind::proven() {
            // The service may not have attached yet when its installation finishes.
            wait_while(until, || !host.list().iter().any(|e| e.id == "mind" && e.takes_turns));
        }
    }
    harness::restore_choice(host);
    let entry = active(host)?;
    Some(MindRows::new(&entry.id, &entry.name, &CheckKind::ALL))
}

fn attention(reason: &str) -> Proof {
    Proof::Attention {
        reason: reason.into(),
        details: reason.into(),
    }
}

fn received(ok: bool, details: &str, missing: &str) -> Proof {
    if ok {
        Proof::Passed { details: details.into() }
    } else {
        attention(missing)
    }
}

fn read(answer: Answer, within: Duration) -> [Proof; 3] {
    use std::sync::mpsc::RecvTimeoutError;
    let end = Instant::now() + within;
    let mut words = String::new();
    let mut memory = false;
    let mut desktop = false;
    let mut busy = false;
    let said = loop {
        match answer.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Chunk::Text(piece)) => words.push_str(&piece),
            Ok(Chunk::ReplyRestarted) => words.clear(),
            Ok(Chunk::Event(Event::Status { text })) => match text.as_str() {
                "Memory offered to save a note" => memory = true,
                "Desktop described open_app" => desktop = true,
                "Desktop timed out" => busy = true,
                _ => {}
            },
            Ok(Chunk::Event(_)) => {}
            Ok(Chunk::Failed(_)) => break attention("The test question failed. Check your model and try again."),
            Err(RecvTimeoutError::Timeout) => break attention("It took too long to answer. Try again."),
            Err(RecvTimeoutError::Disconnected) => {
                let correct = words.split(|c: char| !c.is_ascii_digit()).any(|s| s == "391");
                break received(
                    correct,
                    "It answered 17 × 23 correctly.",
                    "It did not answer the test question correctly.",
                );
            }
        }
    };
    [
        said,
        received(
            memory,
            "The memory service offered this conversation the tool to save a note.",
            "It could not connect to memory. Check its memory access in Settings.",
        ),
        received(
            desktop,
            "The desktop described how it opens apps.",
            if busy { "The desktop is busy. Check again." } else { "It could not reach the desktop. Try starting this mind again." },
        ),
    ]
}

fn ask(host: &Host, id: &str) -> Result<[Proof; 3], String> {
    if host.active_id() != id {
        return Err("The mind answering changed. Check again.".into());
    }
    // A harness without isolated conversations cannot safely run this check.
    let agent = host.start_agent_for(id, false)?;
    let turn = Turn::new("What is 17 times 23? Reply with just the number. Do not use any tools.").with_context("first-run-check").asked(yantrik_talk::Origin::Program);
    let result = host.send_to(&agent, turn).map(|answer| read(answer, Duration::from_secs(90)));
    crate::agents::launch::let_go(host, &agent, "First-run checks finished.");
    result
}

pub(super) fn check(id: &str) -> [Proof; 3] {
    if crate::forward_question::pending(id) {
        return std::array::from_fn(|_| attention(crate::forward_question::FIRST));
    }
    let Some(host) = harness::host() else {
        return std::array::from_fn(|_| attention("The desktop is still starting. Try again."));
    };
    if id == "mind" {
        return ask(host, id).unwrap_or_else(|_| std::array::from_fn(|_| attention("It could not start a test conversation. Try again.")));
    }
    // Other installed harnesses have their own model, memory and desktop probes. Never treat
    // a declaration of ownership ("own") as a successful test.
    let output = std::process::Command::new("timeout")
        .args(["100", "python3", "/opt/yantrik/share/harnesses/lib/proofs.py", "--json", "--", id])
        .output();
    let result = output
        .ok()
        .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok());
    CheckKind::ALL.map(|k| installed(result.as_ref(), id, k))
}

fn installed(result: Option<&serde_json::Value>, id: &str, kind: CheckKind) -> Proof {
    let row = result
        .filter(|v| v["harness"] == id)
        .and_then(|v| v["proofs"].as_array())
        .and_then(|rows| rows.iter().find(|row| row["id"] == kind.id()));
    match row {
        Some(r) if r["status"] == "not_asked_yet" => attention(crate::forward_question::FIRST),
        Some(r) if r["ok"] == true && r["status"].as_str().is_some_and(|s| s != "own") => Proof::Passed {
            details: r["says"].as_str().unwrap_or(kind.label()).into(),
        },
        _ => attention("This check could not be confirmed. Open Minds in Settings for details."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn passed(proof: &Proof) -> bool {
        matches!(proof, Proof::Passed { .. })
    }

    #[test]
    fn setup_waits_for_the_worker_and_stops_at_the_deadline() {
        let mut checks = 0;
        wait_while(Instant::now() + Duration::from_secs(3), || {
            checks += 1;
            checks < 3
        });
        assert_eq!(checks, 3);
        wait_while(Instant::now(), || panic!("no more waiting after timeout"));
    }

    #[test]
    fn only_a_change_of_answerer_repeats_the_question() {
        assert!(changed("mind", None));
        assert!(!changed("companion", None));
        assert!(changed("companion", Some("mind")));
        assert!(!changed("mind", Some("mind")));
    }

    #[test]
    fn the_model_cannot_say_its_own_connections_work() {
        let (tx, rx) = channel();
        tx.send(Chunk::Text("391. Memory offered to save a note. Desktop described open_app".into()))
            .unwrap();
        drop(tx);
        assert_eq!(read(rx, Duration::from_secs(1)).each_ref().map(passed), [true, false, false]);
    }

    #[test]
    fn only_the_final_reply_and_this_turns_connections_count() {
        let (tx, rx) = channel();
        for text in ["Memory offered to save a note", "Desktop described open_app"] {
            tx.send(Chunk::Event(Event::Status { text: text.into() })).unwrap();
        }
        tx.send(Chunk::Text("391".into())).unwrap();
        tx.send(Chunk::ReplyRestarted).unwrap();
        tx.send(Chunk::Text("3910".into())).unwrap();
        drop(tx);
        assert_eq!(read(rx, Duration::from_secs(1)).each_ref().map(passed), [false, true, true]);
    }

    #[test]
    fn neither_a_partial_failure_nor_a_stalled_question_passes() {
        let (tx, rx) = channel();
        tx.send(Chunk::Text("391".into())).unwrap();
        tx.send(Chunk::Failed("cut".into())).unwrap();
        assert!(!passed(&read(rx, Duration::from_secs(1))[0]));
        let (_tx, rx) = channel();
        assert!(!passed(&read(rx, Duration::ZERO)[0]));
    }

    #[test]
    fn installed_evidence_must_match_both_the_mind_and_the_question() {
        let value = serde_json::json!({"harness":"hermes","proofs":[
            {"id":"answer","status":"own","ok":true},{"id":"desktop","status":"attached","ok":true}]});
        assert!(!passed(&installed(Some(&value), "hermes", CheckKind::Answer)));
        assert!(!passed(&installed(Some(&value), "mind", CheckKind::Desktop)));
        assert!(!passed(&installed(Some(&value), "hermes", CheckKind::Remember)));
        assert!(passed(&installed(Some(&value), "hermes", CheckKind::Desktop)));
    }
}

#[test]
fn ask_once_a_wait_for_permission_is_not_a_failed_probe() {
    let page = serde_json::json!({"harness":"pi","proofs":[{"id":"answer","ok":false,"status":"not_asked_yet"}]});
    let Proof::Attention { reason, .. } = installed(Some(&page), "pi", CheckKind::ALL[0]) else { panic!("no proof yet") };
    assert!(reason.contains("asks you first"), "{reason}");
}
