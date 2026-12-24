use std::path::{Path, PathBuf};

fn read(rel: &str) -> String {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The text of the `YButton { … }` whose body contains `needle`.
fn button_with(src: &str, needle: &str) -> String {
    let at = src
        .find(needle)
        .unwrap_or_else(|| panic!("`{needle}` is no longer in the file"));
    let open = src[..at]
        .rfind("YButton {")
        .expect("a YButton opens before the label");
    let close = open + src[open..].find('}').expect("the YButton closes");
    src[open..close].to_string()
}

/// `pointer-only` used to gate the focus scope and nothing else: the accessibility default
/// action (AT-SPI DoDefaultAction, which a screen reader or any same-session process can
/// send with no pointer and no keyboard) still called `clicked()`, so it pressed Allow once.
#[test]
fn the_accessibility_default_action_does_not_press_a_pointer_only_button() {
    let src = read("crates/yantrik-ui-kit/slint/y_button.slint");
    let line = src
        .lines()
        .find(|l| l.contains("accessible-action-default"))
        .expect("YButton answers the default action");
    assert!(
        line.contains("pointer-only"),
        "the default action must be gated on pointer-only: {line}"
    );
    let focus = src.find("keyboard := FocusScope").expect("the focus scope");
    assert!(
        src[focus..focus + 200].contains("!root.pointer-only"),
        "the focus scope is disabled for pointer-only"
    );
    // Every other way a press can reach `clicked` is the keyboard scope or the pointer.
    let presses = src.matches("root.clicked()").count();
    assert_eq!(presses, 3, "clicked() has three callers (default action, key, pointer); a fourth needs a pointer-only gate and a line here");
    assert!(
        src.contains("if (!root.pointer-only) { keyboard.focus(); }"),
        "a click does not hand a pointer-only button the focus"
    );
}

#[test]
fn only_the_pointer_can_press_a_personal_retry() {
    // A button somewhere in the file is insufficient. Follow each actual
    // screen down to its status row, including the task page inside Agents.
    let agents = read("crates/yantrik-ui-slint/ui/agents.slint");
    let component = |name: &str| {
        let start = format!("component {name} inherits ");
        agents.split_once(start.as_str()).unwrap().1.split_once("\n}").unwrap().0
    };
    assert!(read("crates/yantrik-ui-slint/ui/app.slint").contains("AgentsScreen {"));
    assert!(component("AgentsScreen").contains("if AgentsState.detail-open : TaskDetail {"));
    assert!(component("AgentWindow").contains("AgentSession {"));
    for page in ["TaskDetail", "AgentSession"] {
        assert!(component(page).contains("if AgentsState.header.status != \"\" : TurnStatus {"), "{page}");
    }
    let status = component("TurnStatus");
    assert!(status.contains("if AgentsState.retry-key != \"\" : YButton {"));
    assert!(status.contains("AgentsState.retry-turn(AgentsState.retry-key)"));
    // Both words come from the shell. The label can change without
    // introducing a second or keyboard-accessible press path.
    for name in ["retry-label", "lens-retry-label"] {
        assert!(agents.contains(&format!("property <string> {name}: \"Try again\";")));
    }
    assert!(read("crates/yantrik-ui-slint/ui/app.slint")
        .contains("personal-retry-label: AgentsState.lens-retry-label;"));
    assert!(read("crates/yantrik-ui-slint/ui/desktop.slint")
        .contains("personal-retry-label: root.personal-retry-label;"));
    for (path, press, label) in [
        (
            "crates/yantrik-ui-slint/ui/components/intent_lens.slint",
            "root.personal-retry(root.personal-retry-key)",
            "root.personal-retry-label",
        ),
        ("crates/yantrik-ui-slint/ui/agents.slint", "AgentsState.retry-turn(AgentsState.retry-key)", "AgentsState.retry-label"),
    ] {
        let src = read(path);
        assert_eq!(src.matches(press).count(), 1, "one press path in {path}");
        let button = button_with(&src, press);
        assert!(button.contains(&format!("label: {label};")), "{path}: {button}");
        assert!(button.contains("pointer-only: true;"), "{path}: {button}");
        assert!(button.contains("clicked =>"), "{path}: {button}");
    }
}

/// Deleting `pointer-only: true` from the card must fail a test. The probe in
/// colour_system_probe.slint is a hand-built pair and would not notice.
#[test]
fn the_real_approval_card_keeps_pointer_only_on_both_buttons() {
    let src = read("crates/yantrik-ui-slint/ui/components/intent_lens.slint");
    // The Lens also contains a separate retry control. Count every
    // button in ApprovalCard itself, including any new unguarded one.
    let src = src
        .split_once("export component ApprovalCard ")
        .unwrap().1
        .split_once("\nexport ")
        .unwrap().0;
    assert_eq!(src.matches("YButton {").count(), 2, "review any new approval button");
    // The affirmative's words are the action's own since the sign-off of 4 October ("Delete
    // event", else "Allow once"), so it is found by the property that labels it.
    let confirm =
        "label: root.data.confirm-label != \"\" ? root.data.confirm-label : \"Allow once\";";
    // The other button's words may be a request's own ("Keep going", `approvals::Wording`); the
    // button is the same one and stays pointer-only.
    let decline =
        "label: root.data.decline-label != \"\" ? root.data.decline-label : \"Decline\";";
    for label in [decline, confirm] {
        let b = button_with(src, label);
        assert!(
            b.contains("pointer-only: true;"),
            "{label} lost pointer-only:\n{b}"
        );
    }
    assert_eq!(
        src.matches("pointer-only: true;").count(),
        2,
        "the card's two buttons, and no third left without it"
    );
    // Nothing on the card takes focus when it appears.
    let card = &src[src.find(decline).unwrap() - 600..src.find(confirm).unwrap() + 400];
    for banned in [
        "forward-focus",
        "init =>",
        ".focus()",
        "key-pressed",
        "accessible-action",
    ] {
        assert!(
            !card.contains(banned),
            "the approval buttons must not use `{banned}`"
        );
    }
}

/// The Bridge's Take back is the person's press, like the approval card's buttons: it is read
/// out, and no accessibility default action can press it (`a11y.act` presses any element that
/// offers one, and it would reach `take_back_now` without `may_press`).
#[test]
fn the_bridges_take_back_has_no_default_action() {
    // The Bridge draws what Y made with the kit's receipt row, and calls take-back from it.
    let src = read("crates/yantrik-ui-slint/ui/components/desk_bridge.slint");
    let call = src.find("BridgeState.take-back(").expect("the Bridge calls take-back");
    let row_at = src[..call].rfind("YReceiptRow {").expect("the kit's receipt row holds the call");
    let element = &src[row_at..call];
    assert!(!element.contains("accessible-action"), "the row that calls take-back offers no accessibility action:\n{element}");
    assert!(
        !src.lines().any(|l| l.contains("accessible-action-default") && l.contains("take-back")),
        "no default action calls take-back"
    );
    // The row's Take back is a button only the pointer presses...
    let row = read("crates/yantrik-ui-kit/slint/y_receipt_row.slint");
    let label = row.find("label: \"Take back\";").expect("the row's Take back button");
    let button = &row[label..row[label..].find("clicked =>").map(|n| label + n).expect("its click")];
    assert!(button.contains("pointer-only: true;"), "the receipt row's Take back must be pointer-only:\n{button}");
    // The button is the row's only way to take something back: no accessibility action on the
    // row itself, and one call (review of #1613, round 3).
    assert!(!row.contains("accessible-action"), "the receipt row offers no accessibility action of its own");
    assert_eq!(row.matches("root.take-back()").count(), 1, "the receipt row calls take-back from one place, its button");
    // ...and a pointer-only button's accessibility action does nothing.
    let kit = read("crates/yantrik-ui-kit/slint/y_button.slint");
    let action = kit.lines().find(|l| l.contains("accessible-action-default")).expect("the button's default action");
    assert!(action.contains("!root.pointer-only"), "a pointer-only button must ignore its accessibility action: {action}");
}

/// The Bridge's stations show and open; they press nothing. A card's own buttons (Open, the
/// prepared folder, Discard, the feedback) stay in the notification centre, where each is the
/// person's press: the desk names the cards and opens that centre. The same for the minds:
/// the station opens the Minds panel and starts, stops or answers nothing.
#[test]
fn the_bridges_stations_open_and_never_act() {
    let src = read("crates/yantrik-ui-slint/ui/components/desk_bridge.slint");
    for pressed in ["open-action(", "ask-action(", "more-action(", "feedback(", "open-agent("] {
        assert!(!src.contains(pressed), "the Bridge presses `{pressed}` itself");
    }
    // Each station's one act, from its click and from its accessibility action, and no other.
    assert_eq!(src.matches("InboxState.open-centre()").count(), 2, "the For you station opens the notification centre");
    assert_eq!(src.matches("MindPanelState.peek = true").count(), 2, "the minds station opens the Minds panel");
    assert_eq!(src.matches("InboxState.").count(), src.matches("InboxState.cards").count() + src.matches("InboxState.more").count() + 2,
        "the Bridge reads the cards and their count, and opens the centre: nothing else of the inbox");
    // The same for the minds: what it is now, the agents at work, and the one open. A setter or a
    // callback of the panel's (`set-shown`, `set-expanded`, one added later) is not on the desk.
    assert_eq!(src.matches("MindPanelState.").count(), src.matches("MindPanelState.now.").count() + src.matches("MindPanelState.agents-at-work").count() + 2,
        "the Bridge reads the mind and its agents, and opens the panel: nothing else of it");
    // The list with `since` in it is a new model every second for an agent's first minute: the
    // desk binds to the one without (review of #1622, round 2).
    assert!(!src.contains("MindPanelState.agents ") && !src.contains("MindPanelState.agents.") && !src.contains("MindPanelState.agents:"),
        "the Bridge reads `agents-at-work`, never the list that ticks");
}

/// A change a mind proposes is a consent too (review item 9): Apply answers a click only.
#[test]
fn a_proposals_apply_button_is_pointer_only() {
    let src = read("crates/yantrik-ui-kit/slint/agent_proposal.slint");
    let b = button_with(&src, "root.data.verb != \"\" ? root.data.verb : \"Apply\"");
    assert!(
        b.contains("pointer-only: true;"),
        "Apply lost pointer-only:\n{b}"
    );
}

/// The picker showed a teal swatch labelled Cyan and applied the soft blue.
#[test]
fn the_accent_swatches_come_from_the_presets_not_from_hex() {
    let settings = read("crates/yantrik-ui-slint/ui/settings.slint");
    let list = &settings[settings.find("for accent in [").unwrap()..];
    let list = &list[..list.find("] : AccentChoice").unwrap()];
    assert!(
        !list.contains('#'),
        "a swatch is a token, not a hex literal:\n{list}"
    );
    assert!(
        list.contains("Soft blue") && !list.contains("Cyan"),
        "preset 0 is the soft blue"
    );
    let theme = read("crates/yantrik-design-tokens/slint/theme.slint");
    assert!(
        theme.contains("swatch-0: #74aaf5"),
        "swatch-0 is the default accent"
    );
    assert!(
        theme.contains("ThemeMode.dark ? swatch-0 :"),
        "the preset reads the same token the swatch does"
    );
    assert!(
        !theme.contains("accent-override:       #38d8cd"),
        "the theme-file fallback is not the retired teal accent"
    );
    assert!(
        theme.contains(":              \"Soft blue\";"),
        "the preset's label, and the one any index not offered gets"
    );
}

/// Mind identity stays teal while the shell accent is blue.
#[test]
fn a_minds_thinking_dot_and_mark_are_teal_not_the_shell_accent() {
    let agents = read("crates/yantrik-ui-slint/ui/agents.slint");
    assert!(
        agents.contains("\"running_tool\" ? Theme.cyan"),
        "the thinking dot is the mind colour"
    );
    // The conversation header moved to chat_chrome.slint with Chat v2 (#580), which tints
    // the mark with its own mind token rather than the shell accent.
    let chrome = read("crates/yantrik-ui-slint/ui/components/chat_chrome.slint");
    let at = chrome.find("commands: Icons.companion;").unwrap();
    assert!(
        chrome[at..at + 120].contains("tint: Theme.chat-mind"),
        "the companion mark is the mind colour"
    );
}

/// `is-flagged ? 1 : 1` made a flagged and an unflagged email look the same.
#[test]
fn a_flagged_email_does_not_look_unflagged() {
    let email = read("crates/yantrik-ui-slint/ui/email.slint");
    assert!(
        !email.contains("is-flagged ? 1 : 1"),
        "both arms are the same"
    );
    assert!(email.contains("variant: root.email-detail.is-flagged ? 0 : 1;"));
}

/// Kind 2 was retired; no call site may still pass it, and the button no longer special-cases it.
#[test]
fn no_one_asks_for_the_retired_button_kind() {
    let src = read("crates/yantrik-ui-kit/slint/y_button.slint");
    assert!(!src.contains("variant == 2"), "variant 2 is not a kind");
    for rel in [
        "tests/ui-preview/preview.slint",
        "crates/yantrik-ui-slint/ui/file_browser.slint",
        "crates/yantrik-ui-slint/ui/email.slint",
    ] {
        assert!(
            !read(rel).contains("variant: 2;"),
            "{rel} still asks for variant 2"
        );
    }
}

/// Empty Trash cannot be undone, so it is the destructive kind (the dialog stays, too).
#[test]
fn empty_trash_is_destructive() {
    let src = read("crates/yantrik-ui-slint/ui/file_browser.slint");
    let at = src
        .find("label: \"Empty Trash\"; size: 0;")
        .expect("the toolbar button");
    assert!(src[at..at + 60].contains("variant: 3"));
}

/// YSwitch's `pointer-only` (#1864, the mail sense row): the same three ways a press can arrive, and only
/// the pointer's is left open. Its default action, its keys and its focus are shut.
#[test]
fn a_pointer_only_switch_answers_a_pointer_and_nothing_else() {
    let src = read("crates/yantrik-ui-kit/slint/y_switch.slint");
    assert!(src.contains("in property <bool> pointer-only: false;"), "off unless a consent asks for it");
    let default_action = src.lines().find(|l| l.contains("accessible-action-default")).expect("YSwitch answers the default action");
    assert!(default_action.contains("!root.pointer-only"), "the default action is gated: {default_action}");
    let focus = src.find("keys := FocusScope").expect("the focus scope");
    assert!(src[focus..focus + 120].contains("!root.pointer-only"), "no focus for a pointer-only switch");
    assert!(src.contains("accessible-enabled: root.enabled && !root.pointer-only;"), "assistive tech sees it as not pressable");
    // The three callers of flip(): the default action (gated above), the keys (no focus, so none), the pointer.
    assert_eq!(src.matches("root.flip()").count(), 3, "a fourth caller of flip() needs a pointer-only gate and a line here");
}
