//! The desktop card's buttons are at least 32 px high (epic #1504, item 6).
//!
//! Read from the sources: the card draws every button as YButton `size: 1`, YButton's regular size
//! maps to `Theme.h-regular`, and that token is at least 32 px. (The Slint testing backend cannot
//! import the theme without this crate's build-script include paths.)

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn px(src: &str, name: &str) -> f32 {
    let line = src
        .lines()
        .find(|l| l.contains(&format!("length> {name}:")))
        .unwrap_or_else(|| panic!("no {name}"));
    line.split(':')
        .nth(1)
        .unwrap()
        .trim()
        .trim_end_matches("px;")
        .split("px")
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[test]
fn the_regular_button_is_at_least_32px_high() {
    let theme = read("crates/yantrik-design-tokens/slint/theme.slint");
    assert!(px(&theme, "h-regular") >= 32.0);
    let button = read("crates/yantrik-ui-kit/slint/y_button.slint");
    assert!(
        button.contains("root.size == 2 ? Theme.h-prominent : Theme.h-regular"),
        "size 1 is the regular height"
    );
}

#[test]
fn the_card_surfaces_use_no_compact_buttons() {
    for file in ["desktop_home.slint", "for_you.slint"] {
        let src = read(&format!("crates/yantrik-ui-slint/ui/components/{file}"));
        assert!(!src.contains("size: 0;"), "{file} draws a 28px button");
    }
}
