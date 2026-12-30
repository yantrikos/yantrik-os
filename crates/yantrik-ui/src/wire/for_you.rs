//! The Lens's For you inbox on screen: its cards, their one button, the person's feedback, and the
//! toast a granted interrupt gets (design/initiative-inbox-2026-10-16.md).
//!
//! The rules are `notice_inbox`'s; this file applies them once a second, on the notification
//! poll's tick, from the mirror the poll keeps. Talking to the store goes through the same
//! fire-and-forget calls the notification centre uses, off the UI thread.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use slint::{ComponentHandle, ModelRc, VecModel};
use yantrik_ipc_contracts::notifications::notice::{self, ActionKind, FeedbackKind, NoticeAction};
use yantrik_ipc_contracts::notifications::{Notification, NOTICE_FEEDBACK, NOTICE_SHOWN};

use super::notifications::{act, act_retrying, resync, with_mirror, SILENT_SCREENS};
use crate::notice_inbox::{self, Opening, Screen, Toast};
use crate::{App, InboxState, NoticeCardData, OneLineState, ToastData};
use yantrik_companion::agenda::prepare::Outcome;

thread_local! {
    /// Cards toasted by this shell, so a card is never toasted twice while the store's record of
    /// it is on its way back through the poll. Also, for a desktop calendar card, its meeting
    /// (`notice_inbox::meeting_key`): the early heads-up, the reminder and the brief are cards for
    /// one meeting, and the shell shows one toast for it, whether or not the store has heard.
    static TOASTED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// Cards recorded as seen in the inbox, for the same reason.
    static SEEN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// A line under a card: what its button or a feedback press did.
    static NOTES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    /// Notifications rows whose "Why you got this" line is showing.
    static WHY_OPEN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// What the section last drew, so an unchanged second does not rebuild it.
    static DRAWN: RefCell<Vec<NoticeCardData>> = const { RefCell::new(Vec::new()) };
}

/// How many more times the report of a toast is sent when the service did not answer, one second
/// apart (`call_retry`).
const TOAST_REPORT_RETRIES: u32 = 3;

pub fn wire(ui: &App) {
    let state = ui.global::<InboxState>();

    let weak = ui.as_weak();
    state.on_open_action(move |id| {
        if let Some(ui) = weak.upgrade() {
            open_action(&ui, id.as_str());
        }
    });

    let weak = ui.as_weak();
    state.on_ask_action(move |id| {
        if let Some(ui) = weak.upgrade() {
            ask_action(&ui, id.as_str());
        }
    });

    let weak = ui.as_weak();
    state.on_more_action(move |id, kind| {
        if let Some(ui) = weak.upgrade() {
            more_action(&ui, id.as_str(), kind.as_str());
        }
    });

    let weak = ui.as_weak();
    state.on_question_press(move |id, which| {
        if let Some(ui) = weak.upgrade() {
            question_press(&ui, id.as_str(), which.as_str());
        }
    });

    let weak = ui.as_weak();
    state.on_feedback(move |id, kind| {
        let Some(ui) = weak.upgrade() else { return };
        let Some(kind) = FeedbackKind::parse(kind.as_str()).filter(|k| FeedbackKind::BUTTONS.contains(k)) else {
            return;
        };
        give_feedback(&ui, id.as_str(), kind);
    });

    // The desktop's one true line: Show me, Not now, "{n} more waiting".
    let line = ui.global::<OneLineState>();
    let weak = ui.as_weak();
    line.on_show_me(move |id, how| {
        let Some(ui) = weak.upgrade() else { return };
        match how.as_str() {
            "open_folder" => more_action(&ui, id.as_str(), "open_folder"),
            "open" => open_action(&ui, id.as_str()),
            "ask" => ask_action(&ui, id.as_str()),
            "attention" => review_decision(&ui),
            _ => {}
        }
    });
    let weak = ui.as_weak();
    line.on_not_now(move |id| {
        if id.as_str() == crate::attention::LINE_ID {
            return;
        }
        if let Some(ui) = weak.upgrade() {
            give_feedback(&ui, id.as_str(), FeedbackKind::NotNow);
        }
    });
    let weak = ui.as_weak();
    line.on_open_list(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_current_screen(9);
            ui.invoke_navigate(9);
        }
    });

    let weak = ui.as_weak();
    state.on_open_centre(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_current_screen(9);
            ui.invoke_navigate(9);
        }
    });
}

/// The person's answer to a card, from the Lens's card or a Notifications row's "Not now".
pub(crate) fn give_feedback(ui: &App, id: &str, kind: FeedbackKind) {
    let id = id.to_string();
    // "Not now" and the like on a question card take it away: for the book that is a skip.
    if kind.takes_the_card_away() {
        if let Some(card) = with_mirror(|m| m.get(&id).and_then(|n| n.notice.as_ref()).map(|c| c.notice_id.clone())).flatten().filter(|c| crate::question_desk::is_card(c)) {
            crate::question_desk::withdrawn(&card);
        }
    }
    if kind.takes_the_card_away() {
        report_press(&id, Outcome::Dismissed);
    }
    // Pressed on the desktop's own screen and nowhere else: the store takes feedback only
    // from the desktop, so a mind cannot mark its own card useful.
    act(NOTICE_FEEDBACK, serde_json::json!({ "id": id, "kind": kind.as_str() }));
    with_mirror(|m| {
        if kind.takes_the_card_away() {
            m.dismiss_locally(&id);
        } else {
            m.mark_read_locally(&id);
        }
    });
    let said = match kind {
        FeedbackKind::NeverFamily => "This kind is off now. Settings › Harnesses › Initiative turns it back on.",
        FeedbackKind::InboxOnly => "This kind waits here from now on. Settings › Harnesses › Initiative changes it.",
        _ => "Thanks. The mind that sent it will hear this.",
    };
    NOTES.with(|n| n.borrow_mut().insert(id.clone(), said.to_string()));
    crate::wire::toast::remove(ui, &id);
    resync(ui);
    tick(ui);
}

/// A press on a Questions card (or its row): the answer, Skip or "Don't ask about ..." goes into
/// the question book, the card is taken away, and a line says what was done. `which` is
/// `answer:<n>`, `skip` or `never`.
pub(crate) fn question_press(ui: &App, id: &str, which: &str) {
    let Some(press) = crate::question_desk::Press::parse(which) else { return };
    let Some(card) = with_mirror(|m| m.get(id).and_then(|n| n.notice.as_ref()).map(|c| c.notice_id.clone())).flatten().filter(|c| crate::question_desk::is_card(c)) else {
        return;
    };
    let said = crate::question_desk::press(&card, press).map(|p| p.said);
    // The card goes whether or not the book took the press: a card the book no longer waits on
    // has nothing left to ask.
    act("notifications.dismiss", serde_json::json!({ "id": id }));
    with_mirror(|m| m.dismiss_locally(id));
    crate::wire::toast::remove(ui, id);
    if let Some(said) = said {
        NOTES.with(|n| n.borrow_mut().insert(id.to_string(), said));
    }
    resync(ui);
    tick(ui);
}

/// A card the book withdrew (a new request in the Lens, "Don't ask", a kind switched off): off the
/// screen, by its notice id. Not a feedback press: nothing is said to a mind, there is none.
pub(crate) fn withdraw_card(ui: &App, notice_id: &str) {
    let found = with_mirror(|m| m.all().find(|n| !n.dismissed && n.notice.as_ref().is_some_and(|c| c.notice_id == notice_id)).map(|n| n.id.clone())).flatten();
    if let Some(id) = found {
        act("notifications.dismiss", serde_json::json!({ "id": id }));
        with_mirror(|m| m.dismiss_locally(&id));
        crate::wire::toast::remove(ui, &id);
        resync(ui);
        tick(ui);
    }
}

/// A press on a mind's notice row in Notifications (`notice_inbox::row_actions`): the same
/// handlers as the card in the Lens, so the notice acts the same wherever it is listed.
pub(crate) fn row_press(ui: &App, id: &str, action: &str) {
    match action {
        notice_inbox::ROW_OPEN => open_action(ui, id),
        notice_inbox::ROW_ASK => ask_action(ui, id),
        notice_inbox::ROW_FOLDER => more_action(ui, id, "open_folder"),
        notice_inbox::ROW_DISCARD => more_action(ui, id, "discard_prepared"),
        notice_inbox::ROW_NOT_NOW => give_feedback(ui, id, FeedbackKind::NotNow),
        other if other.starts_with(notice_inbox::ROW_QUESTION) => question_press(ui, id, &other[notice_inbox::ROW_QUESTION.len()..]),
        notice_inbox::ROW_WHY => {
            WHY_OPEN.with(|w| {
                let mut w = w.borrow_mut();
                if !w.remove(id) {
                    w.insert(id.to_string());
                }
            });
            resync(ui);
        }
        _ => {}
    }
}

/// Whether a row shows its "Why you got this" line: pressed once to show, again to hide.
pub(crate) fn why_open(id: &str) -> bool {
    WHY_OPEN.with(|w| w.borrow().contains(id))
}

/// Once a second, after the poll: draw the cards, toast what may be toasted, and record what the
/// person has seen.
pub fn tick(ui: &App) {
    let now = chrono::Utc::now();
    let screen = Screen {
        silent: SILENT_SCREENS.contains(&ui.get_current_screen()),
        do_not_disturb: ui.get_dnd_mode(),
        focus: ui.get_focus_mode(),
        // No signal on this desktop says either yet (see `notice_inbox::Screen`).
        fullscreen: false,
        call: false,
    };
    let (cards, more, due) = with_mirror(|m| {
        let live = notice_inbox::cards(m.all(), now);
        let more = live.len().saturating_sub(notice_inbox::SHOWN);
        let shown: Vec<NoticeCardData> = live.iter().take(notice_inbox::SHOWN).map(|n| card(n)).collect();
        let due: Vec<Notification> = m
            .all()
            .filter(|n| notice_inbox::toast(n, screen, now) == Toast::Now)
            .filter(|n| !TOASTED.with(|t| t.borrow().contains(&n.id)))
            .cloned()
            .collect();
        (shown, more, due)
    })
    .unwrap_or_default();

    // A question card the person no longer has (dismissed in Notifications, past its day) is a
    // skip in the book, so the book never waits on a card nobody can see.
    if let Some(live) = with_mirror(|m| {
        notice_inbox::cards(m.all(), now)
            .iter()
            .filter_map(|n| n.notice.as_ref().map(|c| c.notice_id.clone()))
            .filter(|c| crate::question_desk::is_card(c))
            .collect::<Vec<String>>()
    }) {
        crate::question_desk::reconcile(&live);
    }

    for n in &due {
        // The meeting's toast is the first of its cards shown. A second one is not toasted, and
        // the store is told it stayed in the inbox, so it learns why.
        let key = notice_inbox::meeting_key(n);
        let again = key.clone().is_some_and(|key| !TOASTED.with(|t| t.borrow_mut().insert(key)));
        if again {
            TOASTED.with(|t| t.borrow_mut().insert(n.id.clone()));
            tracing::info!(key = ?key, id = %n.id, "a second card for a meeting stayed in the inbox");
            act_retrying(NOTICE_SHOWN, serde_json::json!({ "id": n.id, "shown_as": "inbox" }), TOAST_REPORT_RETRIES);
        } else {
            toast(ui, n);
        }
    }

    // Seen in the inbox: the Lens is open and the cards are on screen (its own page, or the
    // conversation with the section unfolded). A card seen there is not toasted afterwards.
    let state = ui.global::<InboxState>();
    let visible = ui.get_lens_open() && (!ui.get_lens_chat_mode() || state.get_expanded());
    if visible {
        for c in &cards {
            if SEEN.with(|s| s.borrow_mut().insert(c.id.to_string())) && !TOASTED.with(|t| t.borrow().contains(c.id.as_str())) {
                act(NOTICE_SHOWN, serde_json::json!({ "id": c.id.as_str(), "shown_as": "inbox" }));
            }
        }
    }

    let mut cards = cards;
    cards.extend(crate::gateway::card::for_you_cards(&crate::wire::harness::host().map(|h| h.active_id()).unwrap_or_default(), ui.get_lens_open()));
    cards.extend(crate::gateway::paid_card::for_you_cards(ui.get_lens_open()));
    let changed = DRAWN.with(|d| {
        let mut d = d.borrow_mut();
        if *d == cards {
            return false;
        }
        *d = cards.clone();
        true
    });
    if changed {
        state.set_cards(ModelRc::new(VecModel::from(cards)));
    }
    // The desktop's one true line (#1524): one sentence about the most pressing card.
    repaint_line(ui);
    if state.get_more() != more as i32 {
        state.set_more(more as i32);
    }
    crate::wire::initiative::refresh(ui);
}

/// The line the desk says: a pending decision first, from the attention snapshot, and only with
/// none the notification picker's. No snapshot yet is "Checking for requests…", never an all-clear.
pub(crate) fn repaint_line(ui: &App) {
    if crate::attention::current().is_none() {
        // Seeded from the approval store on its own, here and never inside another lock.
        crate::attention::feed_approvals(&crate::approvals::cards());
    }
    let line = crate::attention::desk_line(crate::attention::current().as_ref()).unwrap_or_else(|| {
        let now = chrono::Utc::now();
        let river = super::today::greeting_now();
        with_mirror(|m| crate::one_line::line_with(m.all(), now, crate::prepare_work::running_item().as_deref(), river.as_ref()))
            .unwrap_or_else(crate::one_line::Line::nothing)
    });
    paint_line(ui, &line);
    crate::attention::publish(ui);
}

/// Pressing a decision's button: the trusted approval card is already drawn over every screen by
/// `control_approvals`; this takes the person where the bar's chip does, so the card and what is
/// behind it are both in front.
fn review_decision(ui: &App) {
    use crate::AgentsState;
    let state = ui.global::<AgentsState>();
    state.invoke_show_section(if state.get_needs_count() > 0 { "needs_you" } else { "workroom" }.into());
    ui.set_current_screen(34);
    ui.invoke_navigate(34);
}

/// Hand the line to the desktop, touching a property only when it changed.
fn paint_line(ui: &App, l: &crate::one_line::Line) {
    let g = ui.global::<OneLineState>();
    let (id, first, second, did, label, show) = (l.id.as_str(), l.first.as_str(), l.second.as_str(), l.did.as_str(), l.show_label.as_str(), l.show.as_str());
    if g.get_id() != id { g.set_id(id.into()); }
    if g.get_first() != first { g.set_first(first.into()); }
    if g.get_second() != second { g.set_second(second.into()); }
    if g.get_did() != did { g.set_did(did.into()); }
    if g.get_show_label() != label { g.set_show_label(label.into()); }
    if g.get_show() != show { g.set_show(show.into()); }
    if g.get_decision() != l.decision { g.set_decision(l.decision); }
    if g.get_more() != l.more as i32 { g.set_more(l.more as i32); }
    // The sentence's own event stays off the desk's next rows.
    if g.get_event() != l.event.as_str() { g.set_event(l.event.as_str().into()); }
    if g.get_thing() != l.thing.as_str() { g.set_thing(l.thing.as_str().into()); }
    super::today::repaint_desk(ui);
}

/// One card as the section draws it. Plain text all the way: the words are a mind's.
fn card(n: &Notification) -> NoticeCardData {
    let Some(notice) = &n.notice else { return NoticeCardData::default() };
    let mail = notice_inbox::is_mail_card(n);
    NoticeCardData {
        id: n.id.clone().into(),
        title: crate::notification_sender::one_line(&n.title).into(),
        body: notice::plain(&n.body, notice::MAX_BODY_NEWLINES).into(),
        why: notice_inbox::why_line(n).into(),
        // The OS's own card has no sender to check.
        sender: if notice.harness.id == notice::OS_HARNESS { Default::default() } else { crate::notifications::sender_line(n).into() },
        family: notice_inbox::family_label(n).into(),
        mail,
        answer_0: answer_at(notice, 0).into(),
        answer_1: answer_at(notice, 1).into(),
        answer_2: answer_at(notice, 2).into(),
        skip_label: if notice.question.is_some() { "Skip".into() } else { Default::default() },
        never_label: notice.question.as_ref().map(|q| crate::notification_sender::one_line(&q.never)).unwrap_or_default().into(),
        action_label: notice.action.as_ref().map(notice_inbox::button_label).unwrap_or_default().into(),
        ask_label: notice.ask.as_ref().map(notice_inbox::button_label).unwrap_or_default().into(),
        folder_label: more_of(notice, ActionKind::OpenFolder).map(notice_inbox::button_label).unwrap_or_default().into(),
        discard_label: more_of(notice, ActionKind::DiscardPrepared).map(notice_inbox::button_label).unwrap_or_default().into(),
        interrupt: notice_inbox::granted_interrupt(n),
        unread: !n.read,
        note: NOTES.with(|notes| notes.borrow().get(&n.id).cloned()).unwrap_or_default().into(),
    }
}

/// The nth answer a Questions card offers, as plain text; empty when it offers fewer.
fn answer_at(notice: &notice::Notice, n: usize) -> String {
    notice.question.as_ref().and_then(|q| q.choices.get(n)).map(|c| crate::notification_sender::one_line(c)).unwrap_or_default()
}

/// A card's extra button of this kind.
fn more_of(notice: &notice::Notice, kind: ActionKind) -> Option<&NoticeAction> {
    notice.more.iter().find(|a| a.kind == kind)
}

/// Toast a granted interrupt, and tell the store it was shown that way.
fn toast(ui: &App, n: &Notification) {
    TOASTED.with(|t| t.borrow_mut().insert(n.id.clone()));
    // Retried: the store reads "already toasted" from this report, and one lost to a busy or
    // restarting service would let the next card for the meeting toast again.
    act_retrying(NOTICE_SHOWN, serde_json::json!({ "id": n.id, "shown_as": "toast" }), TOAST_REPORT_RETRIES);
    let name = crate::notifications::sender_name(n);
    crate::wire::toast::push(
        ui,
        ToastData {
            id: n.id.clone().into(),
            app_name: name.clone().into(),
            summary: crate::notification_sender::one_line(&n.title).into(),
            body: super::toast::brief(&notice::plain(&n.body, 0)).into(),
            urgency: 1,
            icon_char: name.chars().next().unwrap_or('N').to_uppercase().to_string().into(),
            // The card's button is pressed from the card, in the Lens, where "Why you got this"
            // is beside it; a toast's buttons forward to an app's control surface, which a
            // mind's card never may.
            actions: ModelRc::new(VecModel::from(Vec::new())),
            // A picture is only the desktop's own capture; a mind's card never shows one.
            thumbnail: Default::default(),
            has_thumbnail: false,
        },
        1,
    );
}

/// Press a card's one button: open what it names, as the person, if its check still holds.
pub(crate) fn open_action(ui: &App, id: &str) {
    if !crate::control::locked_screen(ui.get_current_screen()) && (crate::gateway::card::pressed_in_for_you(id, 0) || crate::gateway::paid_card::pressed_in_for_you(id, 0)) {
        return tick(ui);
    }
    if crate::control::locked_screen(ui.get_current_screen()) {
        return;
    }
    let Some(action) = with_mirror(|m| m.get(id).and_then(|n| n.notice.as_ref()).and_then(|c| c.action.clone())).flatten() else {
        return;
    };
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    match notice_inbox::plan(&action, &home) {
        Err(why) => say_on_card(ui, id, &format!("Not opened: {why}.")),
        Ok(opening) => carry_out(ui, id, opening, say_on_card),
    }
    report_press(id, Outcome::Opened);
    act(NOTICE_SHOWN, serde_json::json!({ "id": id, "opened": true }));
    with_mirror(|m| m.mark_read_locally(id));
    resync(ui);
    tick(ui);
}

/// Press a card's second button: the words it carries go into the ask bar, ready to read and edit.
/// The person presses send; nothing is sent for them, and no mind is asked.
pub(crate) fn ask_action(ui: &App, id: &str) {
    if !crate::control::locked_screen(ui.get_current_screen()) && (crate::gateway::card::pressed_in_for_you(id, 1) || crate::gateway::paid_card::pressed_in_for_you(id, 1)) {
        return tick(ui);
    }
    if crate::control::locked_screen(ui.get_current_screen()) {
        return;
    }
    let Some(ask) = with_mirror(|m| m.get(id).and_then(|n| n.notice.as_ref()).and_then(|c| c.ask.clone())).flatten() else {
        return;
    };
    if ui.get_current_screen() != 1 {
        ui.set_current_screen(1);
        ui.invoke_navigate(1);
    }
    // A fresh conversation, as the Lens's "+" starts one, and the words in its composer; the
    // composer follows `lens-input-text` (intent_lens.slint). A mind at work keeps its
    // conversation (the "+" says so), and the words go in that one.
    crate::control_chat::start_new_chat(ui, false);
    ui.set_lens_input_text(ask.reference.into());
    ui.set_lens_open(true);
    ui.invoke_open_lens();
    report_press(id, Outcome::Opened);
    act(NOTICE_SHOWN, serde_json::json!({ "id": id, "opened": true }));
    with_mirror(|m| m.mark_read_locally(id));
    resync(ui);
    tick(ui);
}

/// Press one of the "Prepared for …" card's extra buttons, as the person: **Open folder** shows
/// the folder in Files; **Discard** moves it to `Documents/Prepared/.discarded/` and takes the
/// card away. Neither deletes anything. The folder must be one Prepare for me made (directly in
/// `Documents/Prepared`, not hidden, not a link); anything else is said on the card and left.
pub(crate) fn more_action(ui: &App, id: &str, kind: &str) {
    if !crate::control::locked_screen(ui.get_current_screen()) && (crate::gateway::card::pressed_in_for_you(id, if kind == "open_folder" { 2 } else { 3 }) || crate::gateway::paid_card::pressed_in_for_you(id, if kind == "open_folder" { 2 } else { 3 })) {
        return tick(ui);
    }
    if crate::control::locked_screen(ui.get_current_screen()) {
        return;
    }
    let wanted = ActionKind::parse(kind);
    let Some(action) = with_mirror(|m| m.get(id).and_then(|n| n.notice.as_ref()).and_then(|c| c.more.iter().find(|a| Some(&a.kind) == wanted.as_ref()).cloned())).flatten() else {
        return;
    };
    match action.kind {
        ActionKind::OpenFolder => match crate::prepare_work::folder_to_open(&action.reference) {
            Ok(folder) => {
                ui.set_current_screen(8);
                ui.invoke_navigate(8);
                ui.invoke_file_navigate_to_path(folder.to_string_lossy().to_string().into());
                report_press(id, Outcome::Opened);
                act(NOTICE_SHOWN, serde_json::json!({ "id": id, "opened": true }));
                with_mirror(|m| m.mark_read_locally(id));
                resync(ui);
                tick(ui);
            }
            Err(why) => say_on_card(ui, id, &format!("Not opened: {why}.")),
        },
        ActionKind::DiscardPrepared => match crate::prepare_work::discard_folder(&action.reference) {
            Ok(_) => {
                give_feedback(ui, id, FeedbackKind::NotNow);
                say_on_card(ui, id, "Moved to Documents/Prepared/.discarded. Nothing was deleted.");
            }
            Err(why) => say_on_card(ui, id, &format!("Not discarded: {why}.")),
        },
        _ => {}
    }
}

/// Tell the agenda what the person did with a "prepare" card (`prepare_moment`); any other card
/// is not its.
fn report_press(id: &str, outcome: Outcome) {
    if let Some((notice_id, harness)) = with_mirror(|m| m.get(id).and_then(|n| n.notice.as_ref()).map(|c| (c.notice_id.clone(), c.harness.id.clone()))).flatten() {
        crate::prepare_moment::pressed(&notice_id, outcome);
        // A card of mail reports to the judge the same way (`mail_judge_shell`), and only the OS's own is one:
        // the store refuses a mind's notice that wears a mail id, and this does not rely on that alone.
        if harness == yantrik_ipc_contracts::notifications::notice::OS_HARNESS {
            crate::mail_judge_shell::pressed(&notice_id, outcome);
        }
    }
}

/// What a press says back, on the card or row it was pressed on: `(ui, key, words)`. Empty words
/// are the press having worked: the app or the shell did open it. Anything else is why it did not.
pub(crate) type Say = fn(&App, &str, &str);

/// Open what a button named, as the person, now that its check has passed: the one opener for the
/// For you cards and for the meeting brief's rows, so a card never gets a second way to open a
/// file, a note, an event or a message. `key` names the card or row, for its copy's file name and
/// for `say`.
pub(crate) fn carry_out(ui: &App, key: &str, opening: Opening, say: Say) {
    match opening {
        Opening::File(path) => {
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            use crate::mime_dispatch::FileAction;
            let how = match crate::mime_dispatch::classify(&name) {
                // Never the browser: it is started with the DevTools flags that let `yos web` drive
                // the page, and a mind that can read the screen would be reading the file. A page
                // or a drawing a card names is opened as the text it is.
                FileAction::Browser => FileAction::TextEditor,
                other => other,
            };
            // Every kind opens a read-only copy (`notice_inbox::read_only_copy`): the spec opens a
            // card's file read-only, and an app handed the original would resolve the path again
            // later, after the check, when a component could have become a symlink.
            let opened = card_copies()
                .ok_or_else(|| "there is no private place to copy it to (XDG_RUNTIME_DIR is not set)".to_string())
                .and_then(|into| notice_inbox::read_only_copy(&path, &into, &format!("{key}-{name}")));
            match opened {
                Ok(target) => {
                    super::open_with::launch(&how, &name, &target, Some(ui));
                    say(ui, key, "");
                }
                Err(why) => say(ui, key, &format!("Not opened: {why}.")),
            }
        }
        Opening::Url { url, host } => {
            let host2 = host.clone();
            let _ = std::thread::Builder::new().name("yos-notice-url".into()).spawn(move || {
                if let Err(e) = crate::open_url::open(&url) {
                    tracing::warn!(host = %host2, error = %e, "a card's link could not be opened");
                }
            });
            say(ui, key, &format!("Opened {host} in the browser."));
        }
        // The app's answer comes back to the card's line, so a press that opened nothing says so.
        Opening::Note(reference) => {
            super::app_act::act(ui, "notes", "open_note", serde_json::json!({ "title": reference }), key, say);
        }
        Opening::Email => {
            // The dock's own way in, with the name fixed here and not taken from the card.
            ui.invoke_launch_app("email".into());
            say(ui, key, "");
        }
        Opening::Message(message) => super::app_act::press_message(ui, &message, key, say),
        Opening::Event(reference) => open_event(ui, key, reference, say),
    }
}

/// A line under a For you card.
fn say_on_card(ui: &App, card: &str, text: &str) {
    NOTES.with(|n| n.borrow_mut().insert(card.to_string(), text.to_string()));
    DRAWN.with(|d| d.borrow_mut().clear());
    tick(ui);
}

/// Where a card's read-only copies go: this account's runtime directory, which is in memory, only
/// this account's, and gone at logout. Never the shared temp directory: `None` refuses instead.
fn card_copies() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| std::path::PathBuf::from(d).join("yantrik-card-files"))
}

/// Show an event in Calendar, once Calendar says it knows the id. Asked off the UI thread.
fn open_event(ui: &App, card: &str, event: String, say: Say) {
    let weak = ui.as_weak();
    let card = card.to_string();
    let _ = std::thread::Builder::new().name("yos-notice-event".into()).spawn(move || {
        use yantrik_ipc_contracts::calendar::method::GET_EVENT;
        let found = yantrik_ipc_transport::SyncRpcClient::for_service("calendar")
            .with_timeout(std::time::Duration::from_secs(3))
            .call(GET_EVENT, serde_json::json!({ "id": event }))
            .ok()
            .and_then(|e| e["start"].as_str().map(|s| s.chars().take(10).collect::<String>()))
            .filter(|d| d.len() == 10);
        let _ = weak.upgrade_in_event_loop(move |ui| match found {
            // Calendar's own answer comes back to the card's line: a Calendar that is stopped and
            // cannot start says so, and the press is not counted as opened.
            Some(date) => super::app_act::act(&ui, "calendar", "show_date", serde_json::json!({ "date": date }), &card, say),
            None => say(&ui, &card, "Not opened: Calendar does not know this event."),
        });
    });
}

/// The inbox as `describe` says it while locked, onboarding or Private: the same keys, nothing in them.
pub fn describe_gated() -> serde_json::Value {
    let mut inbox = serde_json::json!({ "count": 0, "unread": 0, "newest": [] });
    if let Some(o) = inbox.as_object_mut() {
        o.insert("desk".into(), super::today::describe_desk_empty());
    }
    inbox
}

/// What `describe shell` says about the inbox. `ahead_drawn` is `BridgeState.ahead-drawn`.
pub fn describe(ahead_drawn: usize) -> serde_json::Value {
    // Locked, onboarding or Private: an empty inbox, whatever it holds (#1708).
    if crate::attention::describe_gated() {
        return describe_gated();
    }
    let mind = crate::control_files_mind::a_mind_is_calling();
    let mut inbox = with_mirror(|m| notice_inbox::describe(m.all(), chrono::Utc::now(), mind)).unwrap_or_else(|| serde_json::json!({ "count": 0, "unread": 0, "newest": [] }));
    // The desk's next rows, as drawn: what a check reads instead of a picture.
    if let Some(o) = inbox.as_object_mut() {
        o.insert("desk".into(), super::today::describe_desk(mind, ahead_drawn));
        // What the question book has done, as counts: delivered, answered, skipped, expired and
        // the kinds switched off. Never a word the person typed.
        o.insert("questions".into(), crate::question_desk::describe());
    }
    inbox
}

#[cfg(test)]
mod open_event_tests {
    /// "Open in Calendar" is fire-and-forget through `forward_to_app`, which answers nothing, and the
    /// card was marked opened before Calendar had said a word. It goes through `app_act::act`,
    /// which brings Calendar's own answer back to the card's line.
    #[test]
    fn open_in_calendar_waits_for_calendars_own_answer() {
        let source = include_str!("for_you.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let body = code.split("fn open_event(").nth(1).expect("open_event").split("\n}\n").next().unwrap();
        assert!(body.contains("app_act::act("), "{body}");
        assert!(!body.contains("forward_to_app"), "{body}");
        assert!(!code.contains("forward_to_app"), "no card press is fire-and-forget");
    }
}

#[cfg(test)]
mod ask_tests {
    /// "Ask Pi for a shot list" puts words in the Lens and the person presses send: nothing here
    /// submits, queries a mind or sends a message.
    #[test]
    fn the_ask_button_fills_the_lens_and_never_sends() {
        let source = include_str!("for_you.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let body = code.split("pub(crate) fn ask_action(").nth(1).expect("ask_action").split("\n}\n").next().unwrap();
        assert!(body.contains("set_lens_input_text("), "{body}");
        for sent in ["invoke_send_message", "invoke_submit_query", "invoke_lens_query", "send_message(", "CompanionCommand"] {
            assert!(!body.contains(sent), "ask_action must not call {sent}");
        }
    }

    /// The press opens the Lens on a fresh conversation and puts the words in the composer: the
    /// new chat comes first (it does not clear the field), and the composer follows
    /// `lens-input-text`, which `describe shell`'s `lens.text` reads.
    #[test]
    fn the_ask_button_starts_a_new_chat_then_fills_the_composer() {
        let source = include_str!("for_you.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let body = code.split("pub(crate) fn ask_action(").nth(1).expect("ask_action").split("\n}\n").next().unwrap();
        let fresh = body.find("start_new_chat(ui, false)").expect("a new conversation");
        let fill = body.find("set_lens_input_text(").expect("the words");
        assert!(fresh < fill, "the new chat would wipe the words if it came after");
        let lens = include_str!("../../../yantrik-ui-slint/ui/components/intent_lens.slint");
        assert!(lens.contains("composer.fill(self.asked)") && lens.contains("composer.fill(root.input-text)"), "the composer follows input-text");
        assert!(lens.contains("root.input-text = self.typed"), "input-text follows the composer");
    }
}
