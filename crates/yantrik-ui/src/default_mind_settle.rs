//! Whether the default Mind takes over the conversation, and what its row says until it does: the
//! one rule ([`decide`]), pure, so that a table can hold it. `default_mind::settle` only reads what
//! the machine says into a [`Seen`] and writes what the [`Verdict`] says.

use std::time::Duration;

/// `attempt` until it works, as often as `every` fits into `total` (and once at least), waiting
/// `sleep(every)` between; the last error when none did.
pub fn keep_trying<T>(total: Duration, every: Duration, mut attempt: impl FnMut() -> Result<T, String>, mut sleep: impl FnMut(Duration)) -> Result<T, String> {
    let tries = 1 + (total.as_millis() / every.as_millis().max(1)) as u32;
    let mut last = Err(String::new());
    for n in 0..tries {
        last = attempt();
        if last.is_ok() {
            break;
        }
        if n + 1 < tries {
            sleep(every);
        }
    }
    last
}

/// What the gateway says about a call from the Mind, as far as it is known now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Not known: the accounts are not read yet (the shell starts locked), or Private mode pauses
    /// every call. Nothing is concluded from it and nothing is said.
    NotKnown,
    Takes,
    Refused { code: String, message: String },
}

/// The record of the desktop's own decision (`default-mind.json`), as found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum File {
    Missing,
    /// There, but empty or cut: not known.
    Unreadable,
    Read,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The rule's answer for this machine is Yantrik Mind (`default_mind::default_for`).
    pub default_is_mind: bool,
    /// Its `installed` mark is there.
    pub installed: bool,
    pub file: File,
    /// The record says the desktop started the Mind as the default.
    pub decided_mind: bool,
    /// The record says it answered.
    pub answered: bool,
    pub picked: bool,
    /// Its model is wired to the gateway.
    pub wired: bool,
    pub route: Route,
    /// The picked model's capabilities, where the catalogue lists them: does it take tools.
    pub takes_tools: Option<bool>,
}

/// What the row says: nothing known (as it is), nothing to say, or why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    Keep,
    Nothing,
    Why(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// What the record says from now on.
    pub answered: bool,
    pub say: Say,
}

/// What the Mind does from what is seen. The order is the rule:
/// 1. Not the default here, or not installed: nothing of this is its business (a choice of the
///    person's takes the conversation away; an install that is not there takes nothing).
/// 2. Only the desktop's own decision hands the conversation over: a record that says so, or one
///    that is there and cannot be read (a damaged record never takes a running Mind away). A Mind
///    installed once by hand, with no record, takes nobody over.
/// 3. Once it answered it keeps answering.
/// 4. What the machine lacks, in a sentence; what the gateway has not yet said is not known.
pub fn decide(seen: &Seen) -> Verdict {
    if !seen.default_is_mind {
        return Verdict { answered: false, say: Say::Nothing };
    }
    if !seen.installed {
        return Verdict { answered: seen.answered, say: Say::Nothing };
    }
    let may = seen.decided_mind || seen.file == File::Unreadable;
    if !may {
        return Verdict { answered: false, say: Say::Nothing };
    }
    if seen.answered {
        return Verdict { answered: true, say: Say::Nothing };
    }
    let not = |why: String| Verdict { answered: false, say: Say::Why(why) };
    if !seen.picked || !seen.wired {
        return not(why_not_answering(seen.picked, seen.wired, &Ok(())).unwrap_or_default());
    }
    match &seen.route {
        Route::Refused { code, .. } if code == "not_asked_yet" => Verdict { answered: false, say: Say::Keep },
        Route::NotKnown => Verdict { answered: false, say: Say::Keep },
        Route::Refused { code, message } => not(why_not_answering(true, true, &Err((code.clone(), message.clone()))).unwrap_or_default()),
        Route::Takes if seen.takes_tools == Some(false) => {
            not("Yantrik Mind is set up but does not take over: the model picked takes no tools, and the Mind needs them. Pick another in Settings → AI accounts.".to_string())
        }
        Route::Takes => Verdict { answered: true, say: Say::Nothing },
    }
}

/// Whether this look would hand the conversation to the Mind for the first time: only then is its account asked what it takes, so
/// nobody else's key is used for it (Hermes, Pi or the Companion chosen; a Mind that answers already).
pub fn about_to_answer(seen: &Seen) -> bool {
    !seen.answered && decide(seen).answered
}

/// The desktop's decision as the record keeps it from now on, `mind` being the Mind's id. A record that could not be read and let
/// the Mind answer is written whole again, and says why it may: without that the next look finds a record that reads and says
/// nothing, and takes the conversation away for good.
pub fn decided_from_now_on(was: &str, file: File, verdict: &Verdict, mind: &str) -> String {
    if file == File::Unreadable && verdict.answered { mind.to_string() } else { was.to_string() }
}

/// Why the default Mind, set up and attached, cannot answer yet; `None` when it can. The Companion
/// goes on answering until then, and the row says this: one sentence a person can act on.
/// `route` is the gateway's own decision for a call from the Mind (`gateway::route_for`): its
/// refusal's code and words.
pub fn why_not_answering(picked: bool, wired: bool, route: &Result<(), (String, String)>) -> Option<String> {
    if !picked {
        return Some("Yantrik Mind is set up but cannot answer yet: no model is picked for your minds. Choose one in Settings → AI accounts.".to_string());
    }
    if !wired {
        return Some("Yantrik Mind is set up but does not use your model yet. Settings → Minds → Use Yantrik models connects it.".to_string());
    }
    match route {
        Ok(()) => None,
        // The model asks first: the person is asked when they next send a message. Not a failure.
        Err((code, _)) if code == "not_asked_yet" => None,
        Err((code, _)) if code == "private_context_not_shared" => {
            Some("Yantrik Mind is set up but cannot use your model: sharing with that account is off. Allow it in Settings → AI accounts.".to_string())
        }
        Err((code, _)) if code == "pick_too_small" => Some(
            "Yantrik Mind is set up but does not take over: it sends more at once than your model's account takes. Yantrik Companion answers. A model with more room, picked in Settings → AI accounts, lets the Mind take over."
                .to_string(),
        ),
        Err((_, message)) => Some(format!("Yantrik Mind is set up but your model does not answer: {}", message.trim().trim_end_matches('.'))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mind that was started as the default, with a model picked, wired, and a gateway that takes it.
    fn ready() -> Seen {
        Seen {
            default_is_mind: true,
            installed: true,
            file: File::Read,
            decided_mind: true,
            answered: false,
            picked: true,
            wired: true,
            route: Route::Takes,
            takes_tools: Some(true),
        }
    }

    fn refused(code: &str, message: &str) -> Route {
        Route::Refused { code: code.into(), message: message.into() }
    }

    fn why(verdict: &Verdict) -> &str {
        match &verdict.say {
            Say::Why(w) => w,
            other => panic!("expected a reason, got {other:?}"),
        }
    }

    /// A damaged record, looked at twice: the first look writes it again, the second reads what the first wrote.
    #[test]
    fn a_damaged_record_hands_over_at_every_look_and_not_only_the_first() {
        let damaged = Seen { file: File::Unreadable, decided_mind: false, ..ready() };
        let first = decide(&damaged);
        assert!(first.answered);
        let kept = decided_from_now_on("", damaged.file, &first, "mind");
        for route in [Route::Takes, Route::NotKnown] {
            let next = Seen { file: File::Read, decided_mind: kept == "mind", answered: first.answered, route, ..ready() };
            assert!(decide(&next).answered, "{next:?}");
        }
        // Not read as a decision where it let nobody answer, and a record that reads is left as it is.
        let refusing = Seen { route: refused("private_context_not_shared", "off"), ..damaged };
        assert_eq!(decided_from_now_on("", File::Unreadable, &decide(&refusing), "mind"), "");
        assert_eq!(decided_from_now_on("", File::Read, &first, "mind"), "");
        assert_eq!(decided_from_now_on("mind", File::Read, &first, "mind"), "mind");
    }

    #[test]
    fn it_takes_over_when_the_gateway_would_take_its_call() {
        assert_eq!(decide(&ready()), Verdict { answered: true, say: Say::Nothing });
    }

    /// Point 1: at every start of the shell the accounts are not read yet, and that is not a refusal.
    #[test]
    fn what_is_not_known_changes_nothing_and_says_nothing() {
        let seen = Seen { route: Route::NotKnown, ..ready() };
        assert_eq!(decide(&seen), Verdict { answered: false, say: Say::Keep });
        // One that answered keeps answering, and has no reason left to say.
        assert_eq!(decide(&Seen { answered: true, ..seen }), Verdict { answered: true, say: Say::Nothing });
    }

    /// Point 1: once it answered it keeps answering, whatever the gateway says later.
    #[test]
    fn once_it_answered_it_stays_so() {
        for route in [Route::Takes, Route::NotKnown, refused("private_context_not_shared", "off"), refused("account_not_found", "There is no account `x`.")] {
            let seen = Seen { answered: true, route, ..ready() };
            assert!(decide(&seen).answered, "{seen:?}");
        }
        let unwired = Seen { answered: true, wired: false, picked: false, ..ready() };
        assert!(decide(&unwired).answered);
    }

    /// Point 2: sharing is off until the person is asked; the answer comes after the setup began.
    #[test]
    fn sharing_off_is_said_and_taken_back_when_it_is_allowed() {
        let off = Seen { route: refused("private_context_not_shared", "Set up a private lane."), ..ready() };
        let said = decide(&off);
        assert!(!said.answered);
        assert!(why(&said).contains("sharing") && why(&said).contains("Settings → AI accounts"), "{}", why(&said));
        assert_eq!(decide(&Seen { route: Route::Takes, ..off }), Verdict { answered: true, say: Say::Nothing });
    }

    /// Point 2: Private mode pauses every call; it is not a refusal of this model.
    #[test]
    fn ask_once_unasked_is_not_a_failed_mind() {
        let mut seen = ready();
        seen.route = refused("not_asked_yet", "waiting");
        assert!(matches!(decide(&seen).say, Say::Keep));
    }

    #[test]
    fn private_mode_is_not_known() {
        let seen = Seen { route: Route::NotKnown, ..ready() };
        assert_eq!(decide(&seen).say, Say::Keep);
    }

    #[test]
    fn what_is_missing_is_said_in_a_sentence_a_person_can_act_on() {
        let no_model = decide(&Seen { picked: false, wired: false, ..ready() });
        assert!(why(&no_model).contains("no model is picked") && why(&no_model).contains("Settings → AI accounts"));
        let unwired = decide(&Seen { wired: false, ..ready() });
        assert!(why(&unwired).contains("does not use your model yet") && why(&unwired).contains("Use Yantrik models"));
        let down = decide(&Seen { route: refused("upstream", "the model did not answer."), ..ready() });
        assert_eq!(why(&down), "Yantrik Mind is set up but your model does not answer: the model did not answer");
        for v in [no_model, unwired, down] {
            assert!(!v.answered);
            assert!(why(&v).starts_with("Yantrik Mind is set up but") && !why(&v).contains("Hermes") && !why(&v).contains("terminal"), "{}", why(&v));
        }
    }

    /// Small: from what the gateway already knows, not by trying.
    #[test]
    fn a_model_without_tools_or_with_too_little_room_does_not_take_over() {
        let none = decide(&Seen { takes_tools: Some(false), ..ready() });
        assert!(!none.answered && why(&none).contains("tools"), "{none:?}");
        let small = decide(&Seen { route: refused("pick_too_small", "gpt-x takes 8,000 tokens a request; Yantrik Mind sends more."), ..ready() });
        assert!(!small.answered && why(&small).contains("more at once than your model's account takes") && why(&small).contains("Yantrik Companion answers"), "{small:?}");
        // Unknown is not "no": the catalogue does not list it, so nothing is held against it.
        assert!(decide(&Seen { takes_tools: None, ..ready() }).answered);
    }

    /// Everybody else's account is left alone: the question goes out only when all the rest says yes.
    #[test]
    fn an_account_is_asked_only_for_a_mind_about_to_take_over() {
        assert!(about_to_answer(&ready()));
        for (other, why) in [
            (Seen { default_is_mind: false, ..ready() }, "Hermes, Pi or the Companion was chosen"),
            (Seen { installed: false, ..ready() }, "not installed"),
            (Seen { decided_mind: false, ..ready() }, "not the desktop's own decision"),
            (Seen { answered: true, ..ready() }, "it answers already"),
            (Seen { picked: false, ..ready() }, "no model is picked"),
            (Seen { wired: false, ..ready() }, "not wired"),
            (Seen { route: Route::NotKnown, ..ready() }, "Private mode, or locked"),
            (Seen { route: refused("private_context_not_shared", ""), ..ready() }, "sharing is off"),
            (Seen { takes_tools: Some(false), ..ready() }, "the model takes no tools"),
        ] {
            assert!(!about_to_answer(&other), "{why}");
        }
    }

    /// Point 3, the limit that matters most: only a record of the desktop's own decision (or one
    /// that is there and cannot be read) lets the Mind take over. Everything else stays as it is.
    #[test]
    fn nobody_is_handed_over_without_the_desktops_own_decision() {
        // (file, decided) → may it take over
        for (file, decided, may) in [
            (File::Read, true, true),
            (File::Unreadable, false, true),
            (File::Read, false, false),
            (File::Missing, false, false),
        ] {
            let verdict = decide(&Seen { file, decided_mind: decided, ..ready() });
            assert_eq!(verdict.answered, may, "{file:?} decided: {decided}");
        }
    }

    /// Point 3: the Mind was installed once and never chosen, there is no record, and the Companion
    /// (or Hermes, Pi, DeepSeek, OpenClaw) is what the person uses: nothing changes at the next start.
    #[test]
    fn a_mind_installed_by_hand_takes_nobody_over() {
        let by_hand = Seen { file: File::Missing, decided_mind: false, ..ready() };
        assert_eq!(decide(&by_hand).answered, false);
        // Every other mind chosen, or the Companion: the rule's answer is not the Mind.
        for default_is_mind in [false] {
            let seen = Seen { default_is_mind, answered: true, ..ready() };
            assert!(!decide(&seen).answered, "a choice of the person's takes the conversation away");
            assert_eq!(decide(&seen).say, Say::Nothing);
        }
    }

    #[test]
    fn a_mind_that_is_not_installed_is_left_as_it_is() {
        let gone = Seen { installed: false, answered: true, ..ready() };
        assert_eq!(decide(&gone), Verdict { answered: true, say: Say::Nothing });
    }

    /// #2039 point 5: the wiring asks for about 30 seconds, then gives up with the last reason.
    #[test]
    fn the_wiring_is_tried_again_for_thirty_seconds() {
        use std::cell::{Cell, RefCell};
        let (total, every) = (Duration::from_secs(30), Duration::from_secs(3));
        let (calls, slept) = (Cell::new(0u32), RefCell::new(Duration::ZERO));
        let late = keep_trying(total, every, || {
            calls.set(calls.get() + 1);
            if calls.get() < 4 { Err("not there".to_string()) } else { Ok(calls.get()) }
        }, |d| *slept.borrow_mut() += d);
        assert_eq!(late, Ok(4), "the socket opened on the fourth ask");
        assert_eq!(*slept.borrow(), every * 3);

        calls.set(0);
        *slept.borrow_mut() = Duration::ZERO;
        let never: Result<(), String> = keep_trying(total, every, || {
            calls.set(calls.get() + 1);
            Err(format!("no socket ({})", calls.get()))
        }, |d| *slept.borrow_mut() += d);
        assert_eq!(never, Err("no socket (11)".to_string()));
        assert_eq!(*slept.borrow(), total, "it waited what it was told to, and not after the last ask");
        assert_eq!(keep_trying(total, every, || Ok::<_, String>(()), |_| panic!("no wait after success")), Ok(()));
    }
}
