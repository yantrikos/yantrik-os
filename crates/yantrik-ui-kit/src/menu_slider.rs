//! The More menu's slider row (#1578) is part of the menu's height and never inside what scrolls.
//!
//! A row inside the scrolling list was cut off in a 6-pane Terminal at 1000 x 680: the popup's
//! height and the list's scroll offset belong to the actions, so the last thing in the list was
//! half drawn and the note under it not at all. These read the source, as the kit's other layout
//! guards do (`slint_source`); the pixels are the preview scenes' and the test VM's.

use crate::slint_source::strip;

const HEADER: &str = include_str!("../slint/app_header.slint");

#[test]
fn the_popup_is_as_tall_as_its_list_and_its_slider_row_and_the_slider_does_not_scroll() {
    let src = strip(HEADER);
    let compact: String = src.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        compact.contains("height: min(root.menu-max-height, menu-items.preferred-height + self.slider-room);"),
        "the menu's height covers the list and the slider row, up to what the window leaves"
    );
    assert!(compact.contains("height: parent.height - overflow-menu.slider-room;"), "the list takes what the slider row leaves, and scrolls in it");
    // Everything in the scrolling list is an action row: the slider's controls are not inside `menu-items`.
    let items_at = src.find("menu-items := VerticalLayout").expect("the list");
    let slider_at = src.find("slider-block := VerticalLayout").expect("the pinned slider row");
    assert!(slider_at > items_at, "the slider row comes after the list");
    let between = &src[items_at..slider_at];
    assert!(!between.contains("YSlider"), "no slider inside the list");
    assert!(src[slider_at..].contains("YSlider") && src[slider_at..].contains("menu-slider-note"), "the row holds the slider and its note");
}
