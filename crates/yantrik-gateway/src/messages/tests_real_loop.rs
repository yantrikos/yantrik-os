//! A chat as the minds really lead it (round 2): the requests are the shared loop's own, captured from `plain_loop.py`, and the
//! stand-in refuses as the real API does. Our minds shorten old results, drop the oldest turns, rewrite the line of a handed-over
//! file and add tools in the middle: none of it may end the chat.

use super::replay::*;
use super::stand_in::*;
use super::Kept;

fn run(name: &str, model: &str) -> (StandIn, Vec<(u16, String)>) {
    let requests = fixture(name);
    let stand = StandIn::strict(script(&requests));
    let played = play(&stand, &Kept::default(), &requests, model);
    (stand, played)
}

fn never_refused(name: &str, model: &str) {
    let (stand, played) = run(name, model);
    for (i, (status, text)) in played.iter().enumerate() {
        assert_eq!(*status, 200, "{name} request {i} of {}: {}", played.len(), &text[..text.len().min(300)]);
    }
    let _ = stand;
}

#[test]
fn a_file_handed_over_and_then_one_more_message_does_not_end_the_chat() {
    never_refused("handed_file", "claude-sonnet-5-6");
}

#[test]
fn sixteen_large_results_whose_old_ones_the_loop_shortens_do_not_end_the_chat() {
    never_refused("sixteen_results", "claude-sonnet-5-6");
}

#[test]
fn twelve_turns_with_a_large_result_each_do_not_end_the_chat() {
    never_refused("twelve_turns", "claude-sonnet-5-6");
}

#[test]
fn a_tool_group_that_joins_the_list_in_the_middle_of_a_turn_does_not_end_the_chat() {
    never_refused("web_go_midway", "claude-sonnet-5-6");
}

#[test]
fn the_same_chats_hold_on_the_other_models_that_check_the_prefix() {
    for model in ["claude-opus-5-6", "claude-fable-5-2", "claude-haiku-5-5"] {
        never_refused("handed_file", model);
        never_refused("sixteen_results", model);
    }
}

#[test]
fn what_the_api_left_out_is_counted_for_the_call_log_and_the_chat_goes_on() {
    for name in ["handed_file", "sixteen_results", "web_go_midway"] {
        let requests = fixture(name);
        let (kept, stand) = (Kept::default(), StandIn::strict(script(&requests)));
        let ctx_drops = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        for r in &requests {
            let mut body = r.clone();
            body["model"] = serde_json::json!("claude-sonnet-5-6");
            let mut ctx = ctx(&kept);
            ctx.drops = ctx_drops.clone();
            let mut reply = super::chat(&stand, &ctx, BASE, Some(KEY), body.to_string().as_bytes()).unwrap().unwrap();
            assert_eq!(reply.status, 200, "{name}");
            let mut sink = Vec::new();
            let _ = std::io::Read::read_to_end(&mut reply.body, &mut sink);
        }
        let dropped: usize = stand.dropped.lock().unwrap().iter().sum();
        assert!(dropped > 0, "{name}: a changed history drops something");
        assert_eq!(ctx_drops.load(std::sync::atomic::Ordering::Relaxed) as usize, dropped, "{name}: every drop is counted for the log");
    }
}
