//! Chat wiring — on_send_message + on_lens_submit.
//!
//! Both go through `dispatch`, which asks the harness host which mind is driving before it
//! sends anything. They used to call the builtin companion directly.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::{ComponentHandle, Timer};

use crate::app_context::AppContext;
use crate::bridge::{CompanionBridge, Served};
use super::lens_provider;
use crate::{streaming, App};

/// What the desktop tells a mind about where a turn came from: facts about the machine, as JSON.
///
/// A mind keeps its own clock but has no way to know where the computer is. Asked "what is the
/// weather like right now?" on a fresh install, Yantrik Mind answered for London while this
/// desktop had already worked out it was in Bentonville. These are facts about the machine,
/// never configuration for the mind — the same things the status bar shows.
pub(crate) fn desktop_context(place: &super::settings::Place) -> String {
    machine_context(place, std::env::var("HOME").ok().as_deref())
}

/// The context from its parts. `home` is the person's home directory, what `~` means in their
/// words: a mind running as its own account (#411) has another home, and cannot see this one, so
/// "save it in ~/notes" was read as its own directory and the file "not found" there.
fn machine_context(place: &super::settings::Place, home: Option<&str>) -> String {
    let mut machine = serde_json::Map::new();
    if let Some(home) = home.filter(|h| h.starts_with('/') && *h != "/") {
        machine.insert("home".into(), home.into());
    }
    if !place.city.trim().is_empty() {
        machine.insert(
            "place".into(),
            serde_json::json!({ "city": place.city, "region": place.region, "country": place.country }),
        );
    }
    if !place.timezone.trim().is_empty() {
        machine.insert("timezone".into(), place.timezone.clone().into());
    }
    serde_json::json!({ "machine": machine }).to_string()
}

/// The desktop's context with the conversation handed over in it, for a harness that said it reads
/// it there (`Attach::handover_context`): the person's words then go in `text` alone.
pub(crate) fn context_with_handover(context: &str, handover: &crate::agents::handover::Handover) -> String {
    let mut value: serde_json::Value = serde_json::from_str(context).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "handover".into(),
            serde_json::json!({ "from": handover.from, "text": handover.told }),
        );
    }
    value.to_string()
}

/// The built-in's turn: relayed to the chat panel, and counted when it ends answered.
///
/// The built-in used to score its own turns from inside its handlers — and those handlers also
/// run for the startup brief, EXECUTE urges and "Reflect naturally", prompts the machine sends
/// itself, so the store on VM 520 held `interaction` rows at times nobody was typing, each one
/// telling the proactive engine the person had just been around. The harness branch of
/// `dispatch` below already counts at the right point: after an answered turn, from the person's
/// own words. This is the same point for the built-in. Nothing that reaches the companion any
/// other way — `CompanionHandle::ask`, the proactive stream, the worker's own prompts — counts.
fn builtin_turn(
    ui_weak: &slint::Weak<App>,
    bridge: &Arc<CompanionBridge>,
    text: &str,
    handover: Option<&crate::agents::handover::Handover>,
    streams: &streaming::Streams,
    shown: bool,
    typed: bool,
) {
    let sent = crate::briefing::builtin_text(handover, text, typed); // the companion's own path for "What's going on" (#1416)
    let note = crate::setting_places::directory(text, typed);
    let (answer, by_model) = bridge.send_message_reporting(sent, false, typed, note);
    let (tx, rx) = crossbeam_channel::unbounded::<String>();
    let bridge = bridge.clone();
    let asked = text.to_string();
    let weak = ui_weak.clone();
    std::thread::spawn(move || {
        // Answered means the worker finished the turn (`__DONE__`) without putting its own
        // failure text in place of an answer. A `__REPLACE__` on its own is ordinary — tool
        // calls use it to strip raw XML from what was already streamed.
        let mut done = false;
        let mut failed = false;
        let mut replace_next = false;
        // What the person sees as the reply, so an empty one is not counted as an answer.
        let mut said = String::new();
        while let Ok(token) = answer.recv() {
            let end = token == "__DONE__";
            if token == "__REPLACE__" {
                replace_next = true;
            } else if !end {
                // The model thinking and giving no answer is a failed turn too: nobody was
                // talked to.
                if replace_next
                    && (token == crate::bridge::TURN_FAILED_REPLY || token == yantrik_ml::THOUGHT_WITHOUT_ANSWER)
                {
                    failed = true;
                }
                if replace_next {
                    said.clear();
                }
                said.push_str(&token);
                replace_next = false;
            }
            if end {
                done = true;
                break;
            }
            if tx.send(token).is_err() {
                return;
            }
        }
        // The worker sends the model outcome before DONE. Replace the offline
        // fallback in this bubble before the pump commits it to the transcript.
        let served = by_model.try_recv();
        if done {
            let builtin = super::harness::BUILTIN_ID;
            match &served {
                Ok(Served::Unreachable(_)) => {
                    failed = true;
                    said = lens_provider::offer(builtin);
                    let _ = tx.send("__REPLACE__".into());
                    let _ = tx.send(said.clone());
                }
                Ok(Served::Model) if !failed && !said.trim().is_empty() => lens_provider::record(builtin, true),
                _ => {}
            }
            let _ = tx.send("__DONE__".into());
        }
        if done && !failed {
            bridge.score_conversation_turn(asked);
        }
        // The first run's first success is a model's words, not the not-set-up reply.
        // A guard warning or a router reply is not a model's either (`without_model`), and
        // only the not-set-up reply itself means nothing is set up.
        // A model that thought and gave no answer is told as that, with what to do about it.
        let outcome = match served {
            Ok(Served::Model) if done && !failed && !said.trim().is_empty() => Ok(()),
            Ok(Served::NoModel) if said.trim() == yantrik_ml::not_set_up::NOT_SET_UP.trim() => {
                Err(super::onboarding::NOT_SET_UP_SENTENCE.to_string())
            }
            // The streamed sentence is the failure in words: no answer after thinking, or the
            // provider's own reason for refusing the request.
            Ok(Served::ModelFailed(_)) if !said.trim().is_empty() => Err(said.trim().to_string()),
            Ok(Served::ModelFailed(_)) => Err(yantrik_ml::THOUGHT_WITHOUT_ANSWER.to_string()),
            Ok(Served::Unreachable(_)) => Err(said),
            _ => Err(super::onboarding::no_answer_sentence("")),
        };
        super::onboarding::first_chat_ended(&weak, outcome);
    });
    let asked = (!shown).then_some(text);
    match handover.and_then(|h| crate::agents::handover::switch_line("Yantrik Companion", h)) {
        Some(line) => {
            streaming::say(ui_weak, asked, "desktop", &line);
            streaming::stream_answer(ui_weak.clone(), rx, streams);
        }
        None => stream_reply(ui_weak, rx, asked, streams),
    }
}

/// The reply in a bubble of its own, under the person's words: put in the conversation first when
/// `asked`, or already there (a queued message, whose bubble became the person's own).
fn stream_reply(ui_weak: &slint::Weak<App>, rx: crossbeam_channel::Receiver<String>, asked: Option<&str>, streams: &streaming::Streams) {
    match asked {
        Some(text) => streaming::stream_into(ui_weak.clone(), rx, text, streams),
        None => streaming::stream_answer(ui_weak.clone(), rx, streams),
    }
}

/// Send what the person typed to whichever mind is actually driving.
///
/// This is the join between the body and the mind, and until now it did not exist. `chat.rs`
/// called `bridge.send_message` directly — the builtin companion — so `use_harness` switched a
/// name in the machine rail and a chip in the status bar while every word still went to the
/// builtin. An attached harness could appear in the picker, be chosen, be shown as active, and
/// never be asked anything.
///
/// The host already knew how to do this: `Host::send` routes to the builtin or queues for the
/// attached harness and hands back a stream either way. It was simply never called.
///
/// `shown`: the person's words are already in the conversation (a queued message, now sent);
/// otherwise they are put there first (`words`).
fn dispatch(
    ui_weak: &slint::Weak<App>,
    bridge: &Arc<CompanionBridge>,
    text: &str,
    streams: &streaming::Streams,
    shown: bool,
    typed: bool,
) {
    let words = (!shown).then_some(text);
    if typed { supersede(ui_weak); }
    // A person just said something — to whichever mind. The Synthesis Gate, which decides
    // whether the built-in companion may speak unprompted, used to read a timestamp bumped only
    // inside the companion's own message arm, so a conversation with a harness mind looked like
    // an idle user and unprompted messages landed in the middle of somebody else's answer.
    // This is the one join every typed message passes through, so this is where the clock goes.
    super::notifications::note_user_message();
    super::onboarding::first_chat_asked(ui_weak, text);
    // The question book (#1761). A new request withdraws a question card that is showing, and
    // what is typed is never its answer. Only words the person typed are read for an event they
    // have coming (`typed`: not the shell's `send_message` from a program on the socket), and
    // nothing is read in Private mode. Mail, web, tool output and a mind's replies never come here.
    // Whether a question card was showing when these words were sent: they may be its answer, so they
    // are the mind's (the direct lane reads this before the card is withdrawn, just below).
    let question_open = crate::question_desk::lens_request().is_some();
    if !crate::private_mode::is_on() {
        if let Some(card) = crate::question_desk::lens_request() {
            if let Some(ui) = ui_weak.upgrade() {
                super::for_you::withdraw_card(&ui, &card);
            }
        }
        if typed {
            crate::question_desk::person_said(text);
        }
    }

    // A word to a recipe — the answer to its question, or "pause the digest" — goes where the
    // Recipes screen's presses go, whichever mind is answering: the worker's `recipe_view::apply`.
    // Read from the published recipes, so nothing here waits on the worker. The companion's
    // interjection classifier was never wired to the chat, so only the screen could answer,
    // pause or cancel a recipe (#176).
    if let Some(word) = crate::recipes::said_in_chat(text) {
        // The companion answers it, whichever mind is chosen: for the speaker it is the built-in companion's turn, on the screen.
        let _by_companion = crate::aloud_shell::by_companion();
        let reply = crate::recipes::act_from_chat(bridge.handle(), word);
        stream_reply(ui_weak, reply, words, streams);
        return;
    }

    // Plain commands with no AI (#1931), after the question book and the recipes' word and before
    // anything is handed to a mind. Only what the person typed in the composer: a queued message
    // (`shown`) was sent when its mind finished and is never taken as a command now. It works in
    // Private mode, since no mind is asked. If the sentence is not the lane's (or the lane is slow),
    // `hand_over` runs, once, exactly as it would have here, with the person's words already shown;
    // once an act has started it never does.
    let origin = if shown { yantrik_say::lane::Origin::Queued } else { crate::turn_source::lane_origin() };
    let handing = {
        let (ui_weak, bridge, text, streams, how) = (ui_weak.clone(), bridge.clone(), text.to_string(), streams.clone(), crate::turn_source::carried());
        move |_row: Option<usize>| how.run(|| hand_over(&ui_weak, &bridge, &text, &streams, true, typed))
    };
    if crate::say_lane::take(ui_weak, streams, text, origin, question_open, handing) {
        return;
    }
    hand_over(ui_weak, bridge, text, streams, shown, typed);
}

/// The rest of `dispatch`: the sentence goes to whichever mind is driving.
fn hand_over(
    ui_weak: &slint::Weak<App>,
    bridge: &Arc<CompanionBridge>,
    text: &str,
    streams: &streaming::Streams,
    shown: bool,
    typed: bool,
) {
    // The turn that is sent here is the answer to these words, for the speaker (`aloud_shell::begin`).
    let _asking = crate::aloud_shell::asking(text);
    // Words that were on their way when the change of a model began (the direct lane's, a card's yes) wait for its end too. A spoken one is
    // still a spoken one when it is sent.
    if crate::picker::choose::changing() && !text.trim_start().starts_with('/') {
        let (weak, bridge, words, streams, how) = (ui_weak.clone(), bridge.clone(), text.to_string(), streams.clone(), crate::turn_source::carried());
        crate::picker::choose::wait_out(ui_weak, text, shown, typed, move || how.run(|| hand_over(&weak, &bridge, &words, &streams, shown, typed)));
        return;
    }
    let words = (!shown).then_some(text);
    let host = super::harness::host();
    let active = host.map(|h| h.active_id()).unwrap_or_else(|| super::harness::BUILTIN_ID.to_string());

    // The conversation, handed over when the answering mind has changed since the last word
    // (#245): the new mind is told what was said and what the last one is still doing, in front
    // of the person's words, so the switch is seamless. The person's bubble shows what they typed.
    // And the same for the mind that spoke last itself, when it or the desktop was started again since and its harness did not keep the chat
    // (#2128): once for each attach, known by the number the host gives it.
    let standing = host.and_then(|h| h.chat_standing(&active));
    let handover = (!text.trim_start().starts_with('/'))
        .then(|| crate::agents::store().read(|s| crate::agents::handover::for_turn_at(s, &active, crate::agents::model::now(), standing)))
        .flatten();
    // The hand-over's text is built now, from what the one before it said and still does: its marks are copied now too, so a mind
    // that was still at work and read on in between is in them (#2049). Nothing is copied when the person chose the mind.
    if let Some(handover) = &handover {
        crate::seat::between_minds(&handover.from_harness, &active);
    }

    // Private mode: no mind is talked to, the built-in companion included. Not a word goes to
    // one; the desktop says so under the person's own words, with the way out as the reply's
    // link (`private_mode::LEAVE_LINK`).
    if crate::private_mode::is_on() {
        let mind = host.and_then(|h| h.list().into_iter().find(|e| e.id == active)).map(|e| e.name).unwrap_or_else(|| active.clone());
        streaming::offer(ui_weak, words, &crate::private_mode::lens_offer(&mind), crate::private_mode::LEAVE_LINK);
        return;
    }

    // The keys are locked (every start of an encrypted machine, until the first unlock): nothing is sent yet. The person's words
    // stand, the vault's card is up, and they go out by themselves once it is open (`held_question`).
    if !text.trim_start().starts_with('/') {
        if crate::held_question::must_wait(&active) {
            // Words a program sent through the shell's `send_message`: no program brings up a password card, or has words held for it.
            if !typed {
                streaming::say(ui_weak, words, "desktop", crate::held_question::LOCKED_FOR_A_PROGRAM);
                return;
            }
            if crate::held_question::let_go() {
                streaming::say(ui_weak, None, "desktop", crate::held_question::EARLIER_NOT_SENT);
            }
            streaming::say(ui_weak, words, "desktop", crate::held_question::LOCKED_LINE);
            if let Some(ui) = ui_weak.upgrade() {
                super::vault::ask_the_person(&ui);
            }
            let (ui_weak, bridge, words, streams, how) = (ui_weak.clone(), bridge.clone(), text.to_string(), streams.clone(), crate::turn_source::carried());
            crate::held_question::hold(text, &super::settings::chosen_mind(), move |instead| match instead {
                None => how.run(|| hand_over(&ui_weak, &bridge, &words, &streams, true, typed)),
                Some(line) => streaming::say(&ui_weak, None, "desktop", line),
            });
            return;
        }
        if crate::forward_question::before_send(&active, ui_weak, bridge, text, shown, typed, {
            let (weak, bridge, streams, text, how) = (ui_weak.clone(), bridge.clone(), streams.clone(), text.to_string(), crate::turn_source::carried());
            move || how.run(|| hand_over(&weak, &bridge, &text, &streams, true, typed))
        }) { return; }
    }
    let Some(host) = host else {
        builtin_turn(ui_weak, bridge, text, None, streams, shown, typed);
        return;
    };

    // The builtin keeps its own path: it carries tool calls, the __REPLACE__ convention and the
    // job board, none of which the harness protocol has or needs.
    if active == super::harness::BUILTIN_ID {
        // No mind is set up, and this is not a sentence the desktop does itself (the lane has had it): one calm answer, once, in the
        // reply's place, with the one button that opens the chooser (#1989). Nothing failed and nothing is sent anywhere: no
        // amber bar, no retry, no first-run failure. (A mind that was set up and lost its model is not this: it has its own words.)
        let mind = super::ai_status::mind_now();
        if let Some(calm) = yantrik_say::no_mind::calm_for(mind) {
            // On the live system screen 2 is the disk installer, not a chooser of minds: the sentence is said, with no button.
            let live = ui_weak.upgrade().is_some_and(|ui| ui.get_onboard_installer_mode());
            let link = if yantrik_say::no_mind::button_offered(live) { crate::say_lane::MIND_LINK } else { "" };
            streaming::offer(ui_weak, words, calm, link);
            return;
        }
        // The built-in reads the person's files itself: the ones handed over are named for it.
        // On Yantrik models it asks for `picked`, and the gateway applies the picked effort.
        let handed = crate::picker::turn_options(&active, "lens").map(|o| o.attachments).unwrap_or_default();
        let said = if handed.is_empty() {
            text.to_string()
        } else {
            let names: Vec<String> = handed.iter().map(|a| format!("{} ({})", a.path, crate::picker::attach::size_words(a.size))).collect();
            format!("{text}\n\n[Files I handed over: {}]", names.join(", "))
        };
        builtin_turn(ui_weak, bridge, &said, handover.as_ref(), streams, shown, typed);
        crate::picker::files_sent(ui_weak);
        return;
    }

    // A message to a mind already at work no longer reaches here from the Lens: the composer
    // queues it until the turn ends (`lens_queue`), and the reply's timeline says what the mind is
    // doing. The desktop's "{mind} is working on …" reply went with that (#246's `Progress::told`,
    // which the hand-over still uses): nothing could tell a status question from any other
    // message, so every one got the status and was then held unseen.

    // An attached harness answers in Chunks. Adapt them to the token protocol the pump already
    // speaks, on a thread, because `Answer` is a blocking std channel and this is the UI thread.
    // A harness that reads the hand-over from the context gets the person's words alone; any other
    // gets it in front of them, as before.
    let context = crate::now_line::on_turn(desktop_context(&super::settings::place()), ui_weak, typed); // + how things are now (#1893)
    let (sent, context) = match &handover {
        Some(h) if host.reads_handover(&active) => (text.to_string(), context_with_handover(&context, h)),
        Some(h) => (crate::agents::handover::with_handover(h, text), context),
        None => (text.to_string(), context),
    };
    // What the person picked — model, effort, the files they handed over — goes with the turn.
    let context = crate::setting_places::with_directory(context, text, typed);
    let mut turn = crate::briefing::desk_turn(sent, context, typed); // + "What's going on" when the person typed it (#1416)
    if let Some(options) = crate::picker::turn_options(&active, "lens") {
        turn = turn.with_options(options);
    }
    turn = turn.asked(crate::turn_source::request_asked());
    crate::picker::files_sent(ui_weak);
    let answering = active.clone();
    let run_of = crate::agents::feed::main_agent(&active);
    // This attach is spoken to once a chunk comes back that is not a failure (`Reached`): a word that never got there leaves the next
    // one to be handed the chat. A slash command is no word of the chat.
    let spoken_to = standing.filter(|_| !text.trim_start().starts_with('/')).map(|s| (run_of.clone(), s.attach));
    // A New chat this mind has not confirmed (it was away, or another was chosen, or the desktop ended first) comes before this word.
    if !text.trim_start().starts_with('/') {
        crate::agents::launch::tell_owed_new(host, &run_of);
    }
    // The desktop's line "Now talking to ...": said at once, above the reply, for a real switch only (`switch_line`).
    let mind = host.list().into_iter().find(|e| e.id == active).map(|e| e.name).unwrap_or_else(|| active.clone());
    let told_line = handover.as_ref().and_then(|h| crate::agents::handover::switch_line(&mind, h));
    let (answer, key) = if host.input_owner().is_some() {
        let meta = crate::agents::feed::meta_for(&run_of);
        crate::agents::durable::send_visible(host, &meta, turn, None, None, text, true)
            .unwrap_or_else(|why| {
                let (tx, rx) = std::sync::mpsc::channel();
                let _ = tx.send(yantrik_harness::Chunk::Failed(why));
                (rx, None)
            })
    } else {
        (host.send(turn), None)
    };
    let answer = crate::agents::feed::lens_submission(&active, text, answer, typed, key);
    let (tx, rx) = crossbeam_channel::unbounded::<String>();
    let bridge = bridge.clone();
    let asked = text.to_string();
    let weak = ui_weak.clone();
    std::thread::spawn(move || {
        // Whether the mind answered, as opposed to giving up. A turn that ended in an error is
        // not a conversation: the person spoke and was not talked to.
        let mut answered = true;
        // Whether any words came back at all: the first run's first success needs some.
        let mut said = false;
        // Whether the reply has been told which run it started. The link goes on as soon as the
        // first call is on record, not when the answer ends, so the reply names its run (in
        // `describe shell`, and for the Agents screen) while the work it did is still going.
        let mut marked = false;
        let mut reached = crate::agents::handover::Reached::default();
        // A closed channel is the end of the turn — that is the protocol, and it is why this
        // loop ends on recv() failing rather than on a sentinel.
        while let Ok(chunk) = answer.recv() {
            if reached.by(matches!(chunk, yantrik_harness::Chunk::Failed(_))) {
                if let Some((run, attach)) = &spoken_to {
                    crate::agents::store().note_attach(run, *attach);
                }
            }
            let sent = match chunk {
                yantrik_harness::Chunk::ReplyRestarted => {
                    said = false;
                    tx.send("__REPLACE__".into()).and_then(|_| tx.send(String::new()))
                }
                yantrik_harness::Chunk::Text(t) => {
                    said |= !t.trim().is_empty();
                    tx.send(t)
                }
                // Said, not swallowed. A stream that simply stopped would look identical to a
                // harness that had finished, and the person would be left with half an answer
                // and no reason.
                yantrik_harness::Chunk::Failed(why) => {
                    answered = false;
                    let why = if lens_provider::transport_failure(&why) {
                        lens_provider::offer(&answering)
                    } else {
                        why
                    };
                    tx.send("__REPLACE__".to_string()).and_then(|_| tx.send(why))
                }
                // What the agent is doing — a tool call's card, its output, its thinking. The
                // chat panel draws text; the calls still show here as the trail line the harness
                // writes beside each event, and the Agents view is where the cards are drawn.
                yantrik_harness::Chunk::Event(_) => {
                    // `lens_turn` copies each chunk into the store before it forwards it, so a
                    // call that has just arrived here is already on record.
                    if !marked {
                        if let Some(run) = crate::agents::feed::chat_run(&run_of) {
                            marked = true;
                            let _ = tx.send(format!("{}{run}", crate::streaming::RUN_MARK));
                        }
                    }
                    Ok(())
                }
            };
            if sent.is_err() {
                return;
            }
        }
        // A reply that did work is told which run it was (the chat is the conversation; the run is
        // agent work), if the first call did not already say so. Named before the end so the pump
        // puts it on this reply.
        if !marked {
            if let Some(run) = crate::agents::feed::chat_run(&run_of) {
                let _ = tx.send(format!("{}{run}", crate::streaming::RUN_MARK));
            }
        }
        let _ = tx.send("__DONE__".to_string());
        // The bond is the person's relationship with the desktop, whichever mind answers — the
        // Bond screen and `describe shell` present it as such. But only the built-in ever
        // scored a turn, from inside its own handler, so a machine whose mind was Hermes said
        // "Stranger, 0.0" after forty minutes of talking. This is where a harness's answer
        // ends, so this is where its turn counts — as `builtin_turn` does for the built-in.
        // Acts on the control surface are not scored: those are the mind working, not the
        // person talking.
        lens_provider::record(&answering, answered && said);
        if answered {
            bridge.score_conversation_turn(asked);
        }
        super::onboarding::first_chat_ended(
            &weak,
            if answered && said { Ok(()) } else { Err(super::onboarding::no_answer_sentence(&crate::answering::mind_name(&answering))) },
        );
    });
    match told_line {
        Some(line) => {
            streaming::say(ui_weak, words, "desktop", &line);
            stream_reply(ui_weak, rx, None, streams);
        }
        None => stream_reply(ui_weak, rx, words, streams),
    }
}

/// What the person sent from the Lens, done as the composer said it would be (`lens_queue`): sent
/// to the mind, queued while it works, or given as the answer to the question its run waits on.
/// A command is always sent at once; one that ends the run closes its waiting question with the
/// person's reason, before the run's end would close it as merely "stopped asking".
fn submit(ui_weak: &slint::Weak<App>, bridge: &Arc<CompanionBridge>, text: &str, streams: &streaming::Streams) {
    match super::lens_queue::new_chat(text) {
        Some(true) => {
            if let Some(ui) = ui_weak.upgrade() { crate::control_chat::start_new_chat(&ui, crate::turn_source::lane_origin() == yantrik_say::lane::Origin::Typed); }
            return;
        }
        Some(false) => return streaming::say(ui_weak, Some(text), "desktop", "Nothing was sent. Type /new on its own for a new chat, then write the rest."),
        None => {}
    }
    // A queued turn and a reply to an agent question also supersede a held message.
    if crate::turn_source::typed() { supersede(ui_weak); }
    let composer = super::lens_queue::Composer::active();
    let entered = composer.enter(text);
    // While the mind's model changes a message waits. A typed stop and an answer to an open question are no messages and go at once.
    if crate::picker::choose::changing() && super::lens_queue::waits_for_the_change(&entered, composer.agent.is_some(), text) {
        if let Some(ui) = ui_weak.upgrade() { super::lens_queue::hold(&ui, text, &composer); }
        return;
    }
    match entered {
        super::lens_queue::Enter::Send => {
            if let (Some(why), Some(agent)) = (super::lens_queue::closes_questions(text), composer.agent.as_ref()) {
                super::lens_queue::close_questions(agent, why);
                super::lens_stop::before_command(agent, composer.turn_id);
                // Stop means stop: what was queued behind the run is not sent when it ends, as with the button.
                if let Some(ui) = ui_weak.upgrade() {
                    super::lens_queue::take_back(&ui, agent);
                }
            }
            dispatch(ui_weak, bridge, text, streams, false, crate::turn_source::typed());
        }
        super::lens_queue::Enter::Queue => {
            if let Some(ui) = ui_weak.upgrade() {
                // A plain command typed while a mind works runs at once; if it is not one, it waits
                // in the queue for the mind as it always did. It is never taken as a command when
                // the queue is emptied (`dispatch` knows a queued message by `shown`).
                let held = {
                    let (ui_weak, composer, text) = (ui_weak.clone(), composer.clone(), text.to_string());
                    move |row: Option<usize>| {
                        if let Some(ui) = ui_weak.upgrade() {
                            super::lens_queue::hold_at(&ui, &text, &composer, row);
                        }
                    }
                };
                let question_open = crate::question_desk::lens_request().is_some();
                if !crate::say_lane::take(ui_weak, streams, text, crate::turn_source::lane_origin(), question_open, held) {
                    super::lens_queue::hold(&ui, text, &composer);
                }
            }
        }
        super::lens_queue::Enter::Answer(asking) => {
            super::agents::answer_typed(&asking.agent, &asking.request, text);
        }
        // The Stop control, typed: consumed, never delivered as a turn (#1058).
        super::lens_queue::Enter::Stop => super::lens_stop::press(ui_weak, composer.turn_id, Some(text)),
    }
}

/// Rebuild a queued question and answer, or continue a previously running answer (#246).
pub fn resume_in_lens(
    ui_weak: &slint::Weak<App>,
    mind: &str,
    prompt: &str,
    answer: yantrik_harness::Answer,
    saved: bool,
    streams: &streaming::Streams,
) {
    let (tx, rx) = crossbeam_channel::unbounded::<String>();
    let answering = mind.to_string();
    std::thread::spawn(move || {
        while let Ok(chunk) = answer.recv() {
            let sent = match chunk {
                yantrik_harness::Chunk::ReplyRestarted => tx.send("__REPLACE__".into()).and_then(|_| tx.send(String::new())),
                yantrik_harness::Chunk::Text(t) => tx.send(t),
                yantrik_harness::Chunk::Failed(why) => {
                    let why = if lens_provider::transport_failure(&why) {
                        lens_provider::offer(&answering)
                    } else {
                        why
                    };
                    tx.send("__REPLACE__".to_string()).and_then(|_| tx.send(why))
                }
                yantrik_harness::Chunk::Event(_) => Ok(()),
            };
            if sent.is_err() {
                return;
            }
        }
        let _ = tx.send("__DONE__".to_string());
    });
    if saved {
        streaming::stream_saved(ui_weak.clone(), prompt, mind, rx, streams);
        return;
    }
    streaming::say(
        ui_weak,
        None,
        "desktop",
        &format!(
            "The desktop restarted while {mind} was answering \u{201c}{}\u{201d}. It kept working; the rest of its answer follows.",
            crate::agents::progress::brief(prompt, 120)
        ),
    );
    streaming::stream_answer(ui_weak.clone(), rx, streams);
}

fn supersede(ui_weak: &slint::Weak<App>) {
    if crate::held_question::let_go() {
        if let Some(ui) = ui_weak.upgrade() { crate::forward_question::clear(&ui); }
        streaming::say(ui_weak, None, "desktop", crate::held_question::EARLIER_NOT_SENT);
    }
}

/// Wire on_send_message and on_lens_submit callbacks.
pub fn wire(ui: &App, ctx: &AppContext) {
    // The "Undo" under a plain command's line (#1931).
    crate::say_lane::wire(ui);
    crate::forward_question::wire(ui, &ctx.bridge);
    wire_send_message(ui, ctx);
    wire_lens_submit(ui, ctx);
    wire_new_chat(ui, ctx);
    wire_queue(ui, ctx);
}

/// The Lens's queued message (`lens_queue`): sent as an ordinary turn once the mind it waits for
/// has finished, looked for four times a second, and taken back by its ×.
fn wire_queue(ui: &App, ctx: &AppContext) {
    let ui_weak = ui.as_weak();
    ui.on_lens_cancel_queued({
        let ui_weak = ui_weak.clone();
        move |row| {
            if let Some(ui) = ui_weak.upgrade() {
                super::lens_queue::cancel_row(&ui, row as usize);
            }
        }
    });
    ui.global::<crate::LensStop>().on_pressed({
        let ui_weak = ui_weak.clone();
        move || super::lens_stop::pressed(&ui_weak)
    });
    let bridge = ctx.bridge.clone();
    let streams = streaming::Streams::new();
    // Sends a held message once its mind has finished. Runs only while one is held (#1615):
    // `lens_queue::hold` wakes it.
    let ticker = crate::at_rest::Ticker::new(concat!(file!(), ":", line!()), std::time::Duration::from_millis(250), move || {
        let Some(ui) = ui_weak.upgrade() else { return false };
        if let Some(super::lens_queue::Queued { text, typed, bare, spoken, asked, .. }) = super::lens_queue::due(&ui) {
            // The words of "Ask the Mind instead" go as they were said, with no file picked since: set aside for the send.
            let aside = bare.then(crate::picker::set_files_aside);
            // A message the person said aloud is answered aloud when its turn comes, as it would have been at once.
            let send = || dispatch(&ui_weak, &bridge, &text, &streams, true, typed);
            super::lens_queue::send_before_waiting(&ui, || {
                crate::turn_source::asked_as(asked, || if spoken { crate::turn_source::spoken(send) } else { send() });
            });
            drop(aside);
            crate::picker::files_sent(&ui_weak);
        }
        super::lens_queue::pending()
    });
    super::lens_queue::set_ticker(ticker);
}

/// New chat (#246): the Lens empties, and whichever mind is answering starts a new conversation.
/// The built-in drops its conversation history; an attached mind is sent `/new`, which every
/// harness answers itself (harnesses/lib/yantrik_harness.py `_command`, Hermes's own `/new`).
/// Nothing is forgotten: the old conversation stays in Agents → History, and memory is not the
/// conversation.
fn wire_new_chat(ui: &App, ctx: &AppContext) {
    let bridge = ctx.bridge.clone();
    let ui_weak = ui.as_weak();
    ui.on_lens_new_chat(move || {
        use slint::Model as _;
        let Some(ui) = ui_weak.upgrade() else { return };
        crate::aloud_shell::quiet();
        // A line that was only shown (a reminder, an entry) is put away with the conversation: nothing is written.
        crate::say_lane::put_away(&ui_weak);
        crate::say_lane::forget_volume_line();
        // `/new` ends the work in progress as well as the conversation, in every harness. A mind
        // at work is left at work: the desktop says so rather than stopping it on a press that
        // looked like housekeeping.
        if let Some(host) = super::harness::host() {
            let agent = super::lens_queue::answering(host);
            // A run that is only waiting on the person's answer is not at work: a new chat drops
            // the question with it, and the card says so.
            let busy = crate::agents::store().read(|s| {
                let a = s.agent(&agent)?;
                crate::agents::progress::of(a, crate::agents::model::now())
                    .filter(|p| p.question.is_none() || p.running.is_some())
                    .map(|p| (a.meta.mind.clone(), p.task))
            });
            if let Some((mind, task)) = busy {
                streaming::say(
                    &ui_weak,
                    None,
                    "desktop",
                    &format!(
                        "{mind} is still working on \u{201c}{}\u{201d}. A new chat would stop it, so this one \
                         carries on; send /stop first if stopping it is what you want.",
                        crate::agents::progress::brief(&task, 100)
                    ),
                );
                return;
            }
        }
        if let Some(host) = super::harness::host() {
            let agent = super::lens_queue::answering(host);
            super::lens_queue::close_questions(&agent, crate::agents::model::Question::NEW_CONVERSATION);
            let now = crate::agents::model::now();
            let busy = crate::agents::store().read(|s| {
                // Not the one this chat was with: what it was in ends here, a question it still asked too.
                let at_work = s.agents().iter().filter(|a| a.meta.id != agent && crate::agents::progress::of(a, now).is_some());
                at_work.map(|a| (a.meta.id.0.clone(), a.meta.mind.clone())).collect::<Vec<_>>()
            });
            crate::control_files_cursor::home_again(&busy);
        }
        crate::voice::cancel(&ui); // Only after the busy-chat refusal. No late words in a new chat.
        super::lens_queue::cancel(&ui);
        crate::forward_question::clear(&ui);
        let unsent = crate::held_question::let_go();
        if unsent {
            crate::vault_unlock::dismiss();
            super::vault::render(&ui);
        }
        let messages = ui.get_messages();
        if let Some(model) = messages.as_any().downcast_ref::<slint::VecModel<crate::MessageData>>() {
            // Through `streaming`, so an answer still arriving from a mind the person switched
            // away from cannot write into the bubbles that take its row next.
            streaming::clear(model);
        }
        if unsent { streaming::say(&ui.as_weak(), None, "desktop", "Your previous message was not sent."); }
        // Stay in the conversation: an empty one says what a desk is and offers three ways to
        // begin, which the search row it used to fall back to did not.
        ui.set_lens_chat_mode(true);
        // From here the conversation is new: the next word to any mind goes without a handover of what was said before
        // (agents/handover.rs). Set only now, past the refusal above. Every mind that has something of the old chat is owed `/new` until it
        // has confirmed it: that is kept with the fence, so it is told also when it was away or the desktop ended first (#2128).
        let active = super::harness::host().map(|h| h.active_id());
        let harness = active.as_deref().filter(|id| *id != super::harness::BUILTIN_ID);
        let answering = harness.map(crate::agents::feed::main_agent);
        let press = crate::taint_scope::is_press();
        crate::agents::store().new_conversation(answering.as_ref(), press);
        crate::control_approvals::new_chat(&ui);
        // The mind that is answering at once; any other before its next word (`launch::tell_owed_new`).
        if let (Some(agent), Some(host)) = (answering.as_ref(), super::harness::host()) {
            crate::agents::launch::tell_owed_new(host, agent);
        }
        // The built-in companion keeps no agent file, so it is told each time, also when another mind is answering. Only the person's own press
        // of + begins a taint scope that has read nothing (`taint_scope`); not `new_chat` on the control surface, which invokes this same
        // callback: a caller there may be a mind that passes for the person, and only the person may untaint a conversation.
        match bridge.handle().new_conversation() {
            Ok(()) => {
                if press {
                    crate::taint_scope::begin_by_person(super::harness::BUILTIN_ID);
                }
            }
            Err(_) => tracing::warn!("New chat: the companion was not told"),
        }
        tracing::info!("New chat");
    });
}

/// Direct chat: send message → stream response.
fn wire_send_message(ui: &App, ctx: &AppContext) {
    let bridge = ctx.bridge.clone();
    let ui_weak = ui.as_weak();
    // One per entry point, holding the pumps for answers still arriving. Two at once is ordinary:
    // a person answers an approval while the task waiting on it keeps talking.
    let streams = streaming::Streams::new();

    ui.on_send_message(move |text| {
        let text = text.to_string();
        if text.is_empty() {
            return;
        }
        // V22: No offline guard — companion handles offline mode internally
        // via OfflineResponder (memory recall + pattern matching + templates)
        crate::turn_source::from_a_tap(|| submit(&ui_weak, &bridge, &text, &streams));
    });
    // The composer's own Enter says the same, inside the mark that it was the person's typing
    // (`turn_source::from_the_composer`); a card, a starter and Retry do not. (#1931)
    let typed_weak = ui.as_weak();
    ui.on_typed_message(move |text| {
        if let Some(ui) = typed_weak.upgrade() {
            crate::turn_source::from_the_composer(|| ui.invoke_send_message(text));
        }
    });
    // One of the first tasks the desktop offers, pressed (#1989): the same words, as the person's own if they are exactly one of
    // the three (`turn_source::first_task_pressed`), otherwise as any tapped words are.
    let task_weak = ui.as_weak();
    ui.on_first_task(move |text| {
        if let Some(ui) = task_weak.upgrade() {
            crate::turn_source::first_task_pressed(text.as_str(), || ui.invoke_send_message(text.clone()));
        }
    });
}

/// A row of the Lens that asks ("Ask: …", a tool's question): sent to whichever mind is answering, as a message of the
/// chat is. Never read as the name of a program: until December 2026 a question with the word "files", "browser" or
/// "terminal" in it started an old program of that name, or none, and was gone.
fn wire_lens_submit(ui: &App, ctx: &AppContext) {
    let bridge = ctx.bridge.clone();
    let ui_weak = ui.as_weak();
    // One per entry point, holding the pumps for answers still arriving. Two at once is ordinary:
    // a person answers an approval while the task waiting on it keeps talking.
    let streams = streaming::Streams::new();
    ui.on_lens_submit(move |query| {
        if !query.is_empty() {
            crate::turn_source::from_a_tap(|| submit(&ui_weak, &bridge, &query, &streams));
        }
    });
}

#[cfg(test)]
mod handover_context_tests {
    use super::*;

    /// A harness that reads the hand-over from the context gets it there, beside what the desktop
    /// already says about itself, with the contract strings a mind may still key on unchanged.
    #[test]
    fn the_handover_rides_in_the_context_beside_the_machine() {
        let handover = crate::agents::handover::Handover {
            from: "Hermes Agent".into(),
            from_harness: "hermes".into(),
            told: format!(
                "{}Hermes Agent. The person expects you to know what was said.{}\n- The person: build the town model{}",
                crate::agents::handover_words::OPENS,
                crate::agents::handover_words::RECORD,
                crate::agents::handover_words::CLOSES
            ),
            again: false,
        };
        let context = r#"{"machine":{"timezone":"America/Chicago"}}"#;
        let with: serde_json::Value = serde_json::from_str(&context_with_handover(context, &handover)).unwrap();
        assert_eq!(with["machine"]["timezone"], "America/Chicago", "what was there stays");
        assert_eq!(with["handover"]["from"], "Hermes Agent");
        let text = with["handover"]["text"].as_str().unwrap();
        assert!(text.starts_with("[From the desktop:") && text.ends_with(crate::agents::handover_words::CLOSES), "{text}");
        assert!(!text.contains("Carry on from here"), "the record asks for nothing: {text}");

        let broken: serde_json::Value = serde_json::from_str(&context_with_handover("not json", &handover)).unwrap();
        assert_eq!(broken["handover"]["from"], "Hermes Agent", "a context that did not parse still carries it");
    }
}

#[cfg(test)]
mod tests {
    /// This file, read as text.
    ///
    /// The bug this guards was not a wrong line — it was a MISSING one, and no type, signature or
    /// call graph could have noticed. `on_send_message` called the builtin companion directly and
    /// compiled perfectly; the harness host, the socket, the picker and the status-bar chip were
    /// all built, all correct, and simply never consulted. Selecting a mind changed a label.
    ///
    /// Nothing observable was broken either: the desktop answered every question, because the
    /// builtin always answers. It took attaching a harness, watching it be chosen, and then
    /// watching its log stay empty to see it. So the property is asserted where it lives.
    const SELF_SRC: &str = include_str!("chat.rs");

    /// Everything below `dispatch` is the part of the file that decides where a message goes.
    /// Cut at the test module, or this test would read itself.
    fn callbacks() -> &'static str {
        let after = SELF_SRC
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .1;
        &after[..after.find("#[cfg(test)]").unwrap_or(after.len())]
    }

    /// "/stop" said "stopping." and left the approval card up: the mind sat behind it for up to two minutes and answered nobody.
    #[test]
    fn a_command_that_ends_the_run_stops_it_as_the_button_does_before_the_mind_hears_it() {
        let send = SELF_SRC.split_once("lens_queue::Enter::Send => {").unwrap().1.split_once("lens_queue::Enter::Queue").unwrap().0;
        let ended = send.find("lens_stop::before_command(agent, composer.turn_id)").expect("the run is stopped");
        let queued = send.find("lens_queue::take_back(&ui, agent)").expect("what was queued is taken back");
        assert!(send.find("closes_questions(text)").unwrap() < ended && ended < queued && queued < send.find("dispatch(").unwrap());
    }

    #[test]
    fn every_way_of_talking_to_this_desktop_asks_who_is_answering() {
        let body = callbacks();
        assert!(
            !body.contains("start_ai_stream") && !body.contains("builtin_turn("),
            "a callback sends straight to the builtin companion. Both ways of talking to this desktop — the chat panel and the Lens — must go through `dispatch`, which reads the harness host; otherwise choosing a mind changes a label and nothing else."
        );
        assert_eq!(
            body.matches(" submit(&ui_weak").count(),
            2,
            "there are two entry points — on_send_message and the Lens fallback — and both should reach the chosen mind through `submit`, then `dispatch`"
        );
        assert_eq!(body.matches("dispatch(").count(), 1, "and the queued message, sent when its mind finishes, goes through `dispatch` too");
        let submit = SELF_SRC.split_once("fn submit(").expect("submit").1;
        assert!(submit[..submit.find("\n}\n").unwrap()].contains("dispatch(ui_weak, bridge, text, streams, false, crate::turn_source::typed())"), "what is sent goes through `dispatch`");
    }

    /// The builtin's own path still has to exist. `dispatch` sends to it by id rather than by
    /// being the default, so this is the one place the name may appear.
    #[test]
    fn the_builtin_is_chosen_by_name_not_by_default() {
        let before = SELF_SRC
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .0;
        assert!(
            before.contains("harness::BUILTIN_ID"),
            "`dispatch` decides between the builtin and an attached harness by comparing the active id; without that comparison the builtin is simply whatever happens to run"
        );
    }
    /// The bond counts conversation with the desktop, whichever mind answered.
    ///
    /// The built-in scores its own turns inside the companion. A harness's turn is relayed
    /// from the host to the panel by the thread below `host.send(`, and nothing else in the
    /// shell sees it end — so if this branch does not score it, nothing does, and a machine
    /// whose mind is Hermes stays "Stranger, 0.0" however long the person talks.
    #[test]
    fn a_turn_a_harness_answered_counts_toward_the_bond() {
        let dispatch = SELF_SRC
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .0;
        let harness_branch = dispatch
            .split_once("host.send(")
            .expect("dispatch sends a harness its turn through the host")
            .1;
        assert!(
            harness_branch.contains("bridge.score_conversation_turn("),
            "the harness branch of `dispatch` relays the answer and must also score the turn; the built-in scores its own, and nothing else sees a harness's answer end"
        );
        assert!(
            harness_branch.contains("if answered"),
            "a turn the harness failed is not a conversation and must not count"
        );
    }

    /// The built-in's turn counts at the same point, from the same text — not inside its own
    /// handlers, which also run for the startup brief, EXECUTE urges and "Reflect naturally".
    /// The store on VM 520 held `interaction` rows at times nobody was typing.
    #[test]
    fn a_turn_the_builtin_answered_counts_at_the_same_point() {
        let above_wiring = SELF_SRC
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .0;
        let relay = above_wiring
            .split_once("fn builtin_turn(")
            .expect("the built-in's turn has its own relay, `builtin_turn`, beside dispatch")
            .1;
        let relay = &relay[..relay.find("fn dispatch(").unwrap_or(relay.len())];
        assert!(
            relay.contains("bridge.score_conversation_turn(asked)"),
            "the built-in's relay must score the turn when it ends, from the text the person typed; the companion's own handlers no longer do, because they also run for prompts the machine sends itself"
        );
        assert!(
            relay.contains("TURN_FAILED_REPLY") && relay.contains("if done && !failed"),
            "a turn the worker failed is not a conversation and must not count — the rule the harness path applies to `Chunk::Failed`"
        );
        let dispatch = above_wiring
            .split_once("fn dispatch(")
            .expect("dispatch is below the relay")
            .1;
        assert_eq!(
            dispatch.matches("builtin_turn(").count(),
            2,
            "both roads to the built-in — no host yet, and the built-in chosen by id — go through the relay that counts the turn"
        );
        assert!(
            !dispatch.contains("start_ai_stream"),
            "a road to the built-in that bypasses the relay is a turn that never counts"
        );
    }

    /// A word to a recipe — its answer, or "pause the digest" — goes where the Recipes screen's
    /// presses go, whichever mind is answering, and before any mind is asked (#176). The
    /// companion's interjection classifier was never wired to the chat, so only the screen could
    /// answer, pause or cancel a recipe.
    #[test]
    fn a_word_to_a_recipe_goes_where_the_recipes_screen_s_presses_go() {
        let dispatch = SELF_SRC
            .split_once("fn dispatch(")
            .expect("dispatch")
            .1
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .0;
        let recipes = dispatch
            .find("crate::recipes::said_in_chat(")
            .expect("dispatch asks the published recipes whether the line speaks to one");
        let mind = dispatch.find("harness::host()").expect("dispatch reads the harness host");
        assert!(recipes < mind, "a word to a recipe is taken before any mind is asked");
        assert!(dispatch.contains("crate::recipes::act_from_chat("), "and it acts through the screen's own path");
    }

    /// Plain commands with no AI (#1931): in `dispatch`, after the recipes' word and before any mind is
    /// asked, with where the words came from and never for a queued message, and in `submit` for a
    /// command typed while a mind works; and nowhere else.
    #[test]
    fn plain_commands_are_taken_after_the_recipes_and_before_any_mind() {
        let dispatch = SELF_SRC
            .split_once("fn dispatch(")
            .expect("dispatch")
            .1
            .split_once("/// Wire on_send_message and on_lens_submit callbacks.")
            .expect("the wiring doc comment marks the end of dispatch")
            .0;
        let (dispatch, rest) = dispatch.split_once("fn hand_over(").expect("the hand-over to a mind is its own function");
        let recipes = dispatch.find("crate::recipes::said_in_chat(").expect("recipes");
        let lane = dispatch.find("crate::say_lane::take(").expect("dispatch offers the sentence to the direct lane");
        assert!(recipes < lane, "the question book and the recipes' word come first");
        assert!(lane < dispatch.find("hand_over(ui_weak, bridge, text, streams, shown, typed);").expect("and then the mind"), "before the hand-over");
        assert!(dispatch.contains("take(ui_weak, streams, text, origin, question_open, handing)"), "with where the words came from");
        assert!(
            dispatch.contains("if shown { yantrik_say::lane::Origin::Queued } else { crate::turn_source::lane_origin() }"),
            "a queued message is never taken as a command when the queue is emptied, and only the composer's own Enter is typed"
        );
        assert!(
            dispatch.find("question_desk::lens_request().is_some()").expect("the open question is read") < dispatch.find("withdraw_card(").expect("withdrawn"),
            "a question card is read before the new request withdraws it"
        );
        assert!(!dispatch.contains("harness::host()"), "no mind is asked on the way");
        assert!(rest.contains("harness::host()"), "the hand-over is where the mind is asked");
        // The hand-over after the lane is told the person's words are shown already.
        assert!(dispatch.contains("hand_over(&ui_weak, &bridge, &text, &streams, true, typed)"));
        // Typed while a mind works: the lane first, and only then the queue.
        let queue = rest.split_once("Enter::Queue =>").expect("the queue branch").1.split_once("Enter::Answer").expect("its end").0;
        assert!(queue.find("crate::say_lane::take(").expect("a command runs at once") < queue.find("lens_queue::hold(").expect("else it waits"));
        assert!(queue.contains("lens_queue::hold_at("), "a sentence that was not a command waits under the bubble the lane showed");
        // The composer's own Enter is the one door that says "typed".
        // (That wiring is below the end of `dispatch`, in `wire`; the code above the tests is read, not this test.)
        let code = SELF_SRC.split("\n#[cfg(test)]\nmod tests").next().unwrap();
        assert!(code.contains("ui.on_typed_message(") && code.contains("crate::turn_source::from_the_composer(|| ui.invoke_send_message(text))"));
        assert_eq!(code.matches("crate::say_lane::take(").count(), 2, "dispatch and the queue, and nowhere else");
    }

    const LENS: &str = include_str!("../../../yantrik-ui-slint/ui/components/intent_lens.slint");
    const FIELD: &str = include_str!("../../../yantrik-ui-kit/slint/composer_field.slint");
    const BOX: &str = include_str!("../../../yantrik-ui-slint/ui/components/chat_composer.slint");
    const MESSAGE: &str = include_str!("../../../yantrik-ui-slint/ui/components/chat_message.slint");

    /// The code of `file` above its tests.
    fn production(file: &std::path::Path) -> String {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.split("#[cfg(test)]").next().unwrap_or_default().to_string()
    }

    fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// #1931 round 3, the way in: whatever fills the composer from code marks the words as filled, and filled
    /// words are sent as tapped words are, never as a command. One test for each road that fills it.
    #[test]
    fn every_road_that_puts_words_in_the_lens_goes_through_the_one_fill_that_marks_them() {
        // Rust puts words in the field in three places only: `open_lens` with `text`, a card's "Ask", the minds panel.
        // A fourth is a new road, and has to be looked at here.
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        let mut users: Vec<String> = files
            .iter()
            .filter(|f| production(f).lines().any(|l| !l.trim_start().starts_with("//") && l.contains("set_lens_input_text(")))
            .map(|f| f.strip_prefix(&src).unwrap().to_string_lossy().into_owned())
            .collect();
        users.sort();
        assert_eq!(users, ["control.rs", "forward_question.rs", "streaming.rs", "wire/for_you.rs", "wire/minds_panel.rs"], "a new road that fills the Lens is a road for this test too");
        // `streaming.rs` only ever empties it, once the words stand in the chat.
        let streaming = production(&src.join("streaming.rs"));
        assert_eq!(streaming.matches("set_lens_input_text(").count(), 1);
        assert!(streaming.contains("set_lens_input_text(SharedString::default())"));
        // Every one of them reaches the box through `asked`, which fills it (below).
        assert!(LENS.contains("property <string> asked: root.input-text;") && LENS.contains("composer.fill(self.asked)"));
    }

    #[test]
    fn the_text_open_lens_prefills_is_filled_not_typed() {
        let control = production(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/control.rs"));
        assert!(control.contains("ui.set_lens_input_text(text.clone().into())"), "`open_lens` with `text` sets the field's words from code");
        assert!(LENS.contains("changed asked =>") && LENS.contains("composer.fill(self.asked)"), "and the box takes them by `fill`");
    }

    #[test]
    fn a_cards_ask_and_the_minds_panels_text_are_filled_not_typed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wire");
        assert!(production(&root.join("for_you.rs")).contains("ui.set_lens_input_text(ask.reference.into())"), "a card's Ask");
        assert!(production(&root.join("minds_panel.rs")).contains("ui.set_lens_input_text(text.into())"), "the minds panel");
        assert!(LENS.contains("changed asked =>"), "both reach the box through `asked`, which fills it");
    }

    #[test]
    fn the_empty_chats_starters_and_the_words_there_before_the_box_was_are_filled_not_typed() {
        let starter = LENS.split_once("starter(words) => {").expect("a starter").1;
        assert!(starter.trim_start().starts_with("composer.fill(words);"), "a starter");
        assert!(LENS.contains("composer.fill(root.input-text)"), "words set before the box was made");
    }

    /// The first words, in the field of the Lens before there is a chat: what a question holds never starts a program, and
    /// only what the person typed there is sent as typed.
    #[test]
    fn the_first_question_is_asked_whatever_words_are_in_it() {
        let code = SELF_SRC.split("\n#[cfg(test)]\nmod tests").next().unwrap();
        let submit = code.split_once("fn wire_lens_submit(").unwrap().1.split_once("\n}\n").unwrap().0;
        for forbidden in ["Command", "apps::", "launch", "spawn"] {
            assert!(!submit.contains(forbidden), "asking must not reach `{forbidden}`");
        }
        // Super+K is the chat at once, with or without a conversation.
        let lens = include_str!("lens.rs");
        let open = lens.split_once("ui.on_open_lens(").unwrap().1.split_once("ui.on_close_lens(").unwrap();
        assert!(open.0.contains("ui.set_lens_chat_mode(true);") && !open.1.contains("set_lens_chat_mode(false)"));
        assert!(LENS.contains("edited => { root.by-hand = self.text; }"), "typing, and only typing");
        assert!(LENS.contains("changed input-text => { if (root.input-text != root.by-hand) { root.by-hand = \"\"; } }"), "words that code put there are not");
        let ask = LENS.split_once("function ask(words: string, typed: bool) {").unwrap().1.split_once("\n    }").unwrap().0;
        assert!(ask.find("root.by-hand = \"\";").unwrap() < ask.find("root.typed-message(words)").unwrap(), "cleared before the dispatch");
        assert!(ask.contains("if (typed) { root.typed-message(words); } else { root.send-message(words); }"));
    }

    #[test]
    fn filled_words_are_marked_until_the_person_changes_them_by_typing_and_are_never_sent_as_typed() {
        assert!(FIELD.contains("in-out property <bool> filled: false;"));
        assert!(FIELD.contains("root.filled = words != \"\";") && FIELD.contains("public function fill("), "fill marks them");
        assert!(FIELD.contains("edited => { root.filled = false; }"), "typing, and only typing (Slint emits `edited` for the person's edits), takes the mark off");
        let clear = FIELD.split_once("public function clear() {").expect("clear").1.split_once('}').unwrap().0;
        assert!(clear.contains("root.filled = false;"), "an emptied box has none");
        assert!(BOX.contains("out property <bool> filled: input.filled;"));
        let send = LENS.split_once("send(text) => {").expect("the composer's send").1;
        let (before, branches) = send.split_once("if (composer.filled)").expect("filled words are told apart");
        assert!(!before.contains("composer.clear()"), "decide the origin before clearing it");
        let (filled, typed) = branches.split_once("} else {").unwrap();
        assert!(!filled.contains("typed-message"), "filled words must never be commands");
        for (branch, callback) in [(filled, "root.send-message(text)"), (typed, "root.typed-message(text)")] {
            let body = branch.split_once('}').map_or(branch, |(body, _)| body);
            let dispatch = body.find(callback).expect("send by the original route");
            assert!(body[..dispatch].contains("composer.clear();"));
            assert!(body[..dispatch].contains("root.input-text = \"\";"), "clear the shared draft before dispatch");
        }
    }

    #[test]
    fn the_undo_button_is_only_on_the_last_row() {
        assert!(MESSAGE.contains("in property <bool> is-last: true;"));
        assert!(MESSAGE.contains("root.data.run == \"say:undo\" && !root.data.is-streaming && root.is-last"));
        assert!(LENS.contains("is-last: idx == root.messages.length - 1;"), "the Lens says which row is last");
    }

    #[test]
    fn a_turn_tells_the_mind_where_the_machine_is_and_nothing_more() {
        let place = crate::wire::settings::Place {
            city: "Bentonville".into(),
            region: "Arkansas".into(),
            country: "US".into(),
            lat: 36.37,
            lon: -94.2,
            timezone: "America/Chicago".into(),
            source: "detected".into(),
        };
        let v: serde_json::Value =
            serde_json::from_str(&super::machine_context(&place, Some("/home/ann"))).unwrap();
        assert_eq!(v["machine"]["place"]["city"], "Bentonville");
        assert_eq!(v["machine"]["timezone"], "America/Chicago");
        assert_eq!(v["machine"]["home"], "/home/ann", "what ~ means in the person's words");
        // Coordinates and how the place was found stay on the machine.
        assert!(v["machine"].get("lat").is_none() && v["machine"]["place"].get("lat").is_none());
        assert!(v["machine"].get("source").is_none());

        let unknown: serde_json::Value =
            serde_json::from_str(&super::machine_context(&Default::default(), None)).unwrap();
        assert_eq!(unknown, serde_json::json!({ "machine": {} }));
        for not_a_home in ["", "relative/dir", "/"] {
            let v: serde_json::Value =
                serde_json::from_str(&super::machine_context(&Default::default(), Some(not_a_home))).unwrap();
            assert!(v["machine"].get("home").is_none(), "{not_a_home:?}");
        }
    }

}
