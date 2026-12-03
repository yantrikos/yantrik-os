//! The bubble's real input, driven the way the compositor drives it: Wayland keys through
//! `keys::events` into the Slint window (#1481).

use std::cell::RefCell;
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Key, WindowEvent};
use slint::ComponentHandle;
use smithay_client_toolkit::seat::keyboard::Keysym;

use crate::keys::{self, Mods, Phase};
use crate::BubbleView;

/// The bubble draws text, so it needs a font fontconfig can match. A runner with no fonts at all (the
/// project runner) makes fontique panic before any test can look at the input; there the tests that
/// build a real bubble say so and stop, as the live-view tests do without `bwrap`.
macro_rules! skip_without_fonts {
    () => {
        // Held to the end of the test: the font test that changes the environment waits for it.
        let _fonts = crate::fonts::TEST_ENV
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !crate::fonts::matches_here() {
            eprintln!("skipped: no font matches here, so a bubble cannot be drawn");
            return;
        }
    };
}

/// A bubble on a platform of its own (Slint's platform is per thread, so each test has its own).
fn bubble() -> (BubbleView, Rc<RefCell<Vec<String>>>) {
    let (view, sent, _) = bubble_in();
    (view, sent)
}

fn bubble_in() -> (
    BubbleView,
    Rc<RefCell<Vec<String>>>,
    Rc<MinimalSoftwareWindow>,
) {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(crate::panel::Windows(RefCell::new(
        std::iter::once(window.clone()).collect(),
    ))))
    .ok();
    let view = BubbleView::new().unwrap();
    view.show().unwrap();
    window.set_size(slint::PhysicalSize::new(360, 340));
    view.window()
        .dispatch_event(WindowEvent::WindowActiveChanged(true));
    view.invoke_focus_input();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let s = sent.clone();
    view.on_submit(move |words| s.borrow_mut().push(words.to_string()));
    (view, sent, window)
}

fn press(view: &BubbleView, sym: Keysym, utf8: Option<&str>, mods: Mods) {
    for phase in [Phase::Press, Phase::Release] {
        for ev in keys::events(phase, sym, utf8, mods) {
            view.window().dispatch_event(ev);
        }
    }
}

fn hold(view: &BubbleView, key: Key) {
    view.window()
        .dispatch_event(WindowEvent::KeyPressed { text: key.into() });
}

fn release(view: &BubbleView, key: Key) {
    view.window()
        .dispatch_event(WindowEvent::KeyReleased { text: key.into() });
}

fn type_str(view: &BubbleView, s: &str) {
    for c in s.chars() {
        let t = c.to_string();
        press(view, Keysym::from_char(c), Some(&t), Mods::default());
    }
}

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
};

#[test]
fn typed_text_reaches_the_input_and_enter_submits_it() {
    skip_without_fonts!();
    let (view, sent) = bubble();
    type_str(&view, "why is this red");
    assert_eq!(view.get_draft(), "why is this red");
    press(&view, Keysym::Return, Some("\r"), NONE);
    assert_eq!(*sent.borrow(), ["why is this red"]);
}

#[test]
fn the_editing_keys_edit_the_input() {
    skip_without_fonts!();
    let (view, _) = bubble();
    type_str(&view, "hello world");
    press(&view, Keysym::BackSpace, Some("\u{8}"), NONE);
    assert_eq!(view.get_draft(), "hello worl");
    // Home, then Delete takes the first letter.
    press(&view, Keysym::Home, None, NONE);
    press(&view, Keysym::Delete, Some("\u{7f}"), NONE);
    assert_eq!(view.get_draft(), "ello worl");
    // End, then an arrow back and a letter lands before the last one.
    press(&view, Keysym::End, None, NONE);
    press(&view, Keysym::Left, None, NONE);
    type_str(&view, "D");
    assert_eq!(view.get_draft(), "ello worDl");
}

#[test]
fn ctrl_a_selects_all_and_typing_replaces_it() {
    skip_without_fonts!();
    let (view, _) = bubble();
    type_str(&view, "one two");
    hold(&view, Key::Control);
    press(&view, Keysym::a, Some("\u{1}"), Mods { ctrl: true, ..NONE });
    release(&view, Key::Control);
    type_str(&view, "x");
    assert_eq!(view.get_draft(), "x");
}

#[test]
fn ctrl_and_alt_move_by_a_word() {
    skip_without_fonts!();
    let (view, _) = bubble();
    type_str(&view, "one two three");
    hold(&view, Key::Control);
    press(&view, Keysym::Left, None, Mods { ctrl: true, ..NONE });
    release(&view, Key::Control);
    hold(&view, Key::Alt);
    press(&view, Keysym::Left, None, Mods { alt: true, ..NONE });
    release(&view, Key::Alt);
    // Each move is one word boundary: Ctrl.. to the start of "three", Alt.. to the end of "two".
    type_str(&view, "|");
    assert_eq!(view.get_draft(), "one two| three");
}

#[test]
fn shift_enter_breaks_the_line_and_does_not_submit() {
    skip_without_fonts!();
    let (view, sent) = bubble();
    type_str(&view, "a");
    hold(&view, Key::Shift);
    press(
        &view,
        Keysym::Return,
        Some("\r"),
        Mods {
            shift: true,
            ..NONE
        },
    );
    release(&view, Key::Shift);
    type_str(&view, "b");
    assert_eq!(view.get_draft(), "a\nb");
    assert!(sent.borrow().is_empty());
}

#[test]
fn paste_does_nothing_and_nothing_crashes() {
    skip_without_fonts!();
    let (view, _) = bubble();
    type_str(&view, "kept");
    hold(&view, Key::Control);
    press(
        &view,
        Keysym::v,
        Some("\u{16}"),
        Mods { ctrl: true, ..NONE },
    );
    release(&view, Key::Control);
    assert_eq!(view.get_draft(), "kept");
}

#[test]
fn a_long_question_grows_the_box_to_four_lines_then_scrolls() {
    skip_without_fonts!();
    let (view, _) = bubble();
    let empty = view.get_box_height();
    type_str(
        &view,
        &"can you please save all the things you are doing. ".repeat(4),
    );
    let grown = view.get_box_height();
    assert!(grown > empty, "{grown:?} > {empty:?}");
    type_str(&view, &"and then some more words to fill it. ".repeat(20));
    let most = view.get_box_height();
    // Four lines of 20 px and the box's own 16 px, and no more however much is written.
    assert_eq!(most, 4.0 * 20.0 + 16.0);
    type_str(&view, &"even more. ".repeat(20));
    assert_eq!(view.get_box_height(), most);
    // Nothing was lost: the input holds all of it, and the caret is where the last word is.
    assert!(view.get_draft().ends_with("even more. "));
    assert!(view.get_typing());
}

/// Draw once so layout settles, then read how the composer is scrolled.
fn settle(window: &MinimalSoftwareWindow) {
    window.draw_if_needed(|r| {
        let mut buf = vec![slint::platform::software_renderer::Rgb565Pixel(0); 360 * 340];
        r.render(&mut buf, 360);
    });
}

#[test]
fn the_caret_line_stays_fully_in_view_when_the_question_scrolls() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    // The caret's line is the last one: its bottom is the end of the words. Whatever the font's
    // line height, the visible window must reach it.
    let in_view = |view: &BubbleView| {
        let (scroll, room) = (view.get_composer_scroll(), view.get_composer_room());
        let end = view.get_composer_content();
        assert!(
            scroll + room + 0.5 >= end,
            "scroll {scroll} + room {room} < {end}"
        );
    };
    for c in "word and more words to fill the line. ".repeat(12).chars() {
        type_str(&view, &c.to_string());
        settle(&window);
    }
    assert!(view.get_composer_content() > view.get_composer_room());
    in_view(&view);
    // A new line from Shift+Enter, and more on it.
    press(
        &view,
        Keysym::Return,
        Some("\r"),
        Mods {
            shift: true,
            ..NONE
        },
    );
    type_str(&view, "x");
    settle(&window);
    in_view(&view);
}

/// Lay the bubble out, as the compositor's frame would.
fn lay_out(window: &MinimalSoftwareWindow) {
    window.draw_if_needed(|r| {
        let mut px = vec![crate::panel::Bgra::default(); 360 * 340];
        r.render(&mut px, 360);
    });
}

fn show(view: &BubbleView, window: &MinimalSoftwareWindow, words: &str) {
    crate::answer::show(view, words);
    window.request_redraw();
    lay_out(window);
}

const LONG: &str = "# Findings\n\n- first **bold** point\n- second point\n1. one\n2. two\n\n| File | Size |\n|------|------|\n| a.txt | 4 KB |\n| b.txt | 9 KB |\n\nThe rest of it runs on and on, with `code` and more words to fill the lines of the bubble. The rest of it runs on and on, with more words to fill the lines of the bubble. The rest of it runs on and on, with more words to fill the lines of the bubble.\n\nLast line.";

#[test]
fn a_long_answer_can_be_scrolled_to_its_end() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    show(&view, &window, &"a line of the answer. ".repeat(80));
    assert!(view.get_answer_reach() > 0.0);
    show(&view, &window, "short");
    // The answer has most of the bubble to itself.
    assert!(view.get_answer_room() > 100.0, "{}", view.get_answer_room());
    assert_eq!(view.get_answer_reach(), 0.0);
}

#[test]
fn an_answer_shows_none_of_its_raw_markers() {
    use slint::Model;
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    show(&view, &window, LONG);
    let blocks: Vec<_> = view.get_answer().iter().collect();
    let kinds: Vec<&str> = blocks.iter().map(|b| b.block_type.as_str()).collect();
    assert_eq!(kinds[0], "heading", "{kinds:?}");
    assert_eq!(
        kinds.iter().filter(|k| **k == "item").count(),
        4,
        "{kinds:?}"
    );
    assert!(
        !kinds.contains(&"table"),
        "a table is lines in a bubble this narrow: {kinds:?}"
    );
    let markers: Vec<&str> = blocks
        .iter()
        .filter(|b| b.block_type == "item")
        .map(|b| b.marker.as_str())
        .collect();
    assert_eq!(markers, ["\u{2022}", "\u{2022}", "1.", "2."]);
    for b in &blocks {
        for raw in ["#", "**", "|---", "| ", "`"] {
            assert!(!b.text.contains(raw), "{raw:?} in {:?}", b.text);
        }
        assert!(!b.text.starts_with("- "), "{:?}", b.text);
    }
    let rows: Vec<String> = blocks
        .iter()
        .map(|b| b.text.to_string())
        .filter(|t| t.contains("a.txt") || t.contains("File"))
        .collect();
    assert_eq!(rows, ["File \u{2014} Size", "a.txt \u{2014} 4 KB"]);
}

#[test]
fn the_last_line_sits_fully_inside_the_answer_area() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    show(&view, &window, &format!("{LONG}\n\n{LONG}"));
    assert!(
        view.get_answer_reach() > 0.0,
        "it has to scroll for this to mean anything"
    );
    view.invoke_answer_to_end();
    lay_out(&window);
    let (bottom, room) = (view.get_answer_last_line(), view.get_answer_room());
    assert!(
        bottom > 0.0 && bottom <= room - 8.0,
        "the last line ends at {bottom} of {room}: no room under it"
    );
}

#[test]
fn a_cue_says_more_lies_below_and_goes_at_the_end() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    show(&view, &window, "short");
    assert!(!view.get_answer_more(), "nothing below a short answer");
    show(&view, &window, &format!("{LONG}\n\n{LONG}"));
    assert!(view.get_answer_more(), "reach {}", view.get_answer_reach());
    view.invoke_answer_to_end();
    lay_out(&window);
    assert!(!view.get_answer_more(), "at the end there is no more");
}

#[test]
fn a_piece_arriving_does_not_send_the_scroll_back_to_the_top() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    let long = format!("{LONG}\n\n{LONG}");
    show(&view, &window, &long);
    view.invoke_answer_to_end();
    lay_out(&window);
    let at = view.get_answer_reach();
    show(&view, &window, &format!("{long} and a piece **more"));
    assert!(
        view.get_answer_reach() >= at,
        "the area still reaches as far"
    );
    assert!(
        !view.get_answer_more() || view.get_answer_reach() > at,
        "it stays where it was"
    );
}

#[test]
fn the_surface_grows_with_the_answer_to_sixty_percent_of_the_output() {
    let fit = crate::answer::Fit::new((1280, 720), (100, 200));
    assert_eq!(
        fit.height_for(10.0, 140.0),
        340,
        "never under the opening size"
    );
    assert_eq!(fit.height_for(300.0, 140.0), 440);
    assert_eq!(
        fit.height_for(5000.0, 140.0),
        140 + 432,
        "the area stops at 60% of 720"
    );
    let tiny = crate::answer::Fit::new((1280, 300), (0, 0));
    assert_eq!(tiny.height_for(5000.0, 140.0), 300, "never past the screen");
    assert_eq!(fit.top_for(500), 200);
    assert_eq!(fit.top_for(700), 20, "moved up to stay on the output");
}

/// The body of `fn name` in app.rs, up to the next function.
fn app_fn(name: &str) -> &'static str {
    let src = include_str!("app.rs");
    let from = &src[src.find(&format!("fn {name}(")).unwrap()..];
    &from[..from[3..]
        .find("\n    fn ")
        .or_else(|| from[3..].find("\n    pub(crate) fn "))
        .unwrap_or(from.len() - 3)]
}

#[test]
fn clearing_the_input_drops_a_typed_draft() {
    skip_without_fonts!();
    let (view, _) = bubble();
    type_str(&view, "about the other window");
    view.invoke_clear_input();
    assert_eq!(view.get_draft(), "");
}

#[test]
fn every_way_a_bubble_ends_clears_the_draft_and_a_new_one_starts_empty() {
    skip_without_fonts!();
    // Esc, idle, a new gesture, the close button and the private-mode stop all end in
    // close_bubble(); it clears the one long-lived input, and open_bubble() clears it again
    // before focus goes to it.
    assert!(app_fn("close_bubble").contains("invoke_clear_input()"));
    let open = app_fn("open_bubble");
    let (clear, focus) = (
        open.find("invoke_clear_input()").unwrap(),
        open.find("invoke_focus_input()").unwrap(),
    );
    assert!(clear < focus);
    let all = [
        include_str!("app.rs"),
        include_str!("gesture.rs"),
        include_str!("handlers.rs"),
    ];
    assert!(all
        .iter()
        .all(|s| !s.contains("self.bubble = None") || s.contains("fn close_bubble")));
    // Esc, then the next bubble: the draft is empty.
    let (view, _) = bubble();
    type_str(&view, "private words");
    view.invoke_clear_input(); // close_bubble
    view.invoke_clear_input(); // open_bubble
    view.invoke_focus_input();
    assert_eq!(view.get_draft(), "");
}

#[test]
fn typing_stops_at_the_cap_and_backspace_still_works() {
    skip_without_fonts!();
    let (view, _) = bubble();
    let most = crate::ask::MOST_TYPED;
    for c in "x".repeat(most + 50).chars() {
        let t = c.to_string();
        let sym = Keysym::from_char(c);
        for phase in [Phase::Press, Phase::Repeat, Phase::Release] {
            let typed = view.get_draft().chars().count();
            if keys::dropped_at_cap(phase, sym, Some(&t), NONE, typed, most) {
                continue;
            }
            for ev in keys::events(phase, sym, Some(&t), NONE) {
                view.window().dispatch_event(ev);
            }
        }
    }
    assert_eq!(view.get_draft().chars().count(), most);
    // Editing keys, and Enter, are never dropped at the cap.
    for sym in [
        Keysym::BackSpace,
        Keysym::Left,
        Keysym::Return,
        Keysym::Home,
    ] {
        assert!(!keys::dropped_at_cap(
            Phase::Press,
            sym,
            None,
            NONE,
            most,
            most
        ));
    }
    press(&view, Keysym::BackSpace, Some("\u{8}"), NONE);
    assert_eq!(view.get_draft().chars().count(), most - 1);
}

#[test]
fn a_pressed_link_reaches_the_opener_with_its_address() {
    use slint::ComponentHandle;
    let (view, _) = bubble();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let s = seen.clone();
    crate::links::wire(&view, move |url| s.borrow_mut().push(url));
    view.global::<crate::ReplyActions>()
        .invoke_open_link("https://example.com/x".into());
    assert_eq!(*seen.borrow(), vec!["https://example.com/x".to_string()]);
}

#[test]
fn the_answer_area_keeps_its_height_when_the_composer_grows() {
    skip_without_fonts!();
    let (view, _, window) = bubble_in();
    let fit = crate::answer::Fit::new((1280, 720), (100, 200));
    // Long enough that the answer wants more than the opening size, short of the 60% cap.
    show(&view, &window, &"a line of the answer. ".repeat(40));
    let want = view.get_answer_want();
    let chrome = view.get_chrome();
    let area = |surface: u32, chrome: f32| surface as f32 - chrome;
    let before = fit.height_for(want, chrome);
    assert!(
        before > crate::BUBBLE.1,
        "the answer sets the height here: {before}"
    );
    type_str(
        &view,
        &"a long question that fills more than one line of the box. ".repeat(3),
    );
    show(&view, &window, &"a line of the answer. ".repeat(40));
    let (want_after, chrome_after) = (view.get_answer_want(), view.get_chrome());
    assert!(
        chrome_after > chrome,
        "the box grew, so the chrome did: {chrome} -> {chrome_after}"
    );
    assert_eq!(want_after, want, "the answer did not change");
    // The surface the answer path asks for grows by what the box grew by, so the answer's area is
    // what it was: the box takes its room from the surface, not from the answer.
    let after = fit.height_for(want_after, chrome_after);
    assert!(
        (area(after, chrome_after) - area(before, chrome)).abs() <= 1.0,
        "the answer area was {} and is {}",
        area(before, chrome),
        area(after, chrome_after)
    );
    // And the box emptied: the surface goes back.
    view.invoke_clear_input();
    show(&view, &window, &"a line of the answer. ".repeat(40));
    assert_eq!(
        fit.height_for(view.get_answer_want(), view.get_chrome()),
        before
    );
}

#[test]
fn a_table_row_whose_first_cell_looks_like_an_ordered_item_stays_a_line() {
    let blocks = crate::answer::blocks_of(
        "| Step | What |\n|---|---|\n| 1. Intro | read it |\n| 2) Setup | run it |",
    );
    let types: Vec<&str> = blocks.iter().map(|b| b.block_type.as_str()).collect();
    assert_eq!(
        types,
        vec!["text", "text", "text"],
        "no row became a list entry"
    );
    assert_eq!(blocks[1].text, "1. Intro \u{2014} read it");
    assert_eq!(blocks[2].text, "2) Setup \u{2014} run it");
    // Empty cells are dropped, and the columns after them close up.
    let gap = crate::answer::blocks_of("| a | b | c |\n|---|---|---|\n| x | | z |");
    assert_eq!(gap[1].text, "x \u{2014} z");
}

#[test]
fn a_bold_or_emphasised_first_cell_keeps_its_emphasis_and_a_bare_ordinal_its_characters() {
    let blocks = crate::answer::blocks_of(
        "| Name | What |\n|---|---|\n| **Step 1** | x |\n| *note* | y |\n| 1. | z |",
    );
    assert_eq!(blocks[1].text, "Step 1 \u{2014} x");
    assert_eq!(blocks[2].text, "note \u{2014} y");
    assert_eq!(blocks[3].block_type, "text");
    assert_eq!(blocks[3].text, "1. \u{2014} z");
}
