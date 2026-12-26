//! #1989, part 3: on "Who should do the thinking?" **Not now** is an answer. These read the screen's source (the tree's
//! `yantrik-ui` does not build where this runs; CI compiles it), as the crate's other tests read `lens.rs` and the chat's.

const SCREEN: &str = include_str!("../../yantrik-ui-slint/ui/onboarding_first_run.slint");
const DEFAULT_MIND: &str = include_str!("../../yantrik-ui/src/default_mind.rs");

/// The source of the second screen, from its `if` to the third's.
fn who_thinks() -> &'static str {
    let from = SCREEN.find("if root.step == 2 : VerticalLayout").expect("the second screen");
    let to = SCREEN[from..].find("if root.step == 3 : VerticalLayout").expect("the third screen") + from;
    &SCREEN[from..to]
}

/// Not now is one button, at the top beside the title: on screen, with no scrolling, at 1280x800 and at 800x600, however many
/// providers are listed below it.
#[test]
fn not_now_is_beside_the_title_and_is_the_only_one() {
    let screen = who_thinks();
    assert_eq!(screen.matches("label: \"Not now\"").count(), 1, "one Not now on the screen");
    let title = screen.find("text: \"Who should do the thinking?\"").expect("the title");
    let not_now = screen.find("label: \"Not now\"").unwrap();
    let first_card = screen.find("FrProviderCard").expect("the cards");
    let nearby = screen.find("look-nearby").expect("the look on the network");
    assert!(title < not_now && not_now < nearby && not_now < first_card, "above the list, the look and the cards");
    // In the title's own row: the one `HorizontalLayout` that holds the title also holds the button.
    let row = &screen[..not_now];
    let row = &row[row.rfind("HorizontalLayout {").expect("a row")..];
    assert!(row.contains("Who should do the thinking?"), "beside the title, not under it");
    assert!(!row.contains("FrProviderCard") && !row.contains("Choose one."), "and nothing between them");
}

/// It leads straight to the desktop: not to "Getting your minds ready", not to "Your minds", and so to no "Needs attention".
#[test]
fn not_now_goes_to_the_desktop_and_nowhere_else() {
    let screen = who_thinks();
    let at = screen.find("label: \"Not now\"").unwrap();
    let press = &screen[at..];
    // To the next control or text on the screen: all of this button's press, and no other's.
    let end = ["Text {", "FrButton {", "if root."].iter().filter_map(|next| press[1..].find(next)).min().expect("something after it");
    let press = &press[..end];
    assert!(press.contains("root.finished()"), "{press}");
    for not in ["step = 4", "step = 5", "step = 3", "start-checks", "choose-provider"] {
        assert!(!press.contains(not), "Not now does {not}: {press}");
    }
    // What the checks and the minds' list say amber is theirs alone: nothing on this screen says it.
    assert!(!screen.contains("Needs attention"));
    // And the way out of the first run is the one that hands over to the desktop's chat.
    assert!(SCREEN.contains("callback finished();"));
}

/// The line about looking on the network has its room under it, so that it does not run into the first card.
#[test]
fn the_line_about_the_network_does_not_run_into_the_first_card() {
    let screen = who_thinks();
    let at = screen.find("if root.connect-mode == \"\" && root.nearby-status != \"found\" : VerticalLayout").expect("the look");
    let block = &screen[at..];
    let block = &block[..block.find("if root.connect-mode == \"\" && root.nearby-status == \"found\"").unwrap()];
    let pad: i32 = block.split("padding-bottom: ").nth(1).and_then(|r| r.split("px").next()).and_then(|n| n.trim().parse().ok()).expect("a bottom padding");
    assert!(pad >= 12, "{pad}px");
}

/// The download is said in words for people: what it is for and how big, and nothing of where it comes from.
#[test]
fn the_download_is_said_in_plain_words() {
    let line = DEFAULT_MIND.split_once("pub const BEFORE_NEXT: &str =").expect("the line").1.split_once(';').unwrap().0.trim().trim_matches('"');
    assert_eq!(line, "This also downloads Hermes, the assistant that uses it (about 3 GB).");
    for jargon in ["GitHub", "Python", "package index", "model", "provider"] {
        assert!(!line.contains(jargon), "{jargon}");
    }
}
