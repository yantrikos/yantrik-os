//! The More menu's slider row (#1578) is a row of the menu's own column: the popup is as tall as
//! the list and the row together, and nothing is positioned over anything else.
//!
//! Round 2 put the row inside the scrolling list and it was cut off; round 3 pinned it with `y`
//! under a list whose height was set from the row's own preferred height, and the row was drawn
//! over the last item with an empty band above the first. These read the source, as the kit's
//! other layout guards do (`slint_source`): the list first, then the row, in one column, with no
//! absolute position and no height of the row's own to ask about. The pixels are the preview
//! scenes' and the test VM's (the sandbox has no display and no `slint-viewer`).

use crate::slint_source::strip;

const HEADER: &str = include_str!("../slint/app_header.slint");

fn compact() -> String {
    strip(HEADER).split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_popup_is_as_tall_as_its_list_and_its_slider_row() {
    let c = compact();
    assert!(
        c.contains("height: min(root.menu-max-height, menu-items.preferred-height + self.slider-room);"),
        "the menu's height covers the list and the slider row, up to what the window leaves"
    );
    assert!(c.contains("slider-room: root.menu-slider-label != \"\" ? slider-block.preferred-height : 0px;"), "the row's room is its preferred height, and nothing without one");
}

#[test]
fn the_list_then_the_row_in_one_column_with_nothing_placed_over_anything() {
    let src = strip(HEADER);
    let column = src.find("padding: 0px; spacing: 0px;").expect("the menu's column");
    let list = src[column..].find("Flickable {").expect("the list") + column;
    let items = src.find("menu-items := VerticalLayout").expect("the actions");
    let row = src.find("slider-block := VerticalLayout").expect("the slider row");
    assert!(column < list && list < items && items < row, "the column holds the list, then the row");
    assert!(!src[items..row].contains("YSlider"), "no slider inside the list");
    let tail = &src[row..];
    let row_end = tail.find("menu-slider-note").expect("the row holds its note");
    let row_src = &tail[..row_end];
    assert!(row_src.contains("YSlider"), "the row holds the slider");
    // Nothing positions the row, and it sets no height of its own: its preferred height is what
    // the popup counts, and a height it set itself would be that number, asked of itself.
    let head = &row_src[..row_src.find("if root.menu-slider-label").expect("the row's first child")];
    for banned in ["x:", "y:", "height:", "width:"] {
        assert!(!head.contains(banned), "the row does not set `{banned}` (it is laid out by the column)");
    }
    assert!(!src[list..row].contains("height: parent.height"), "the list takes what is left by stretching, not by subtraction");
    assert!(src[list..items].contains("vertical-stretch: 1;"), "the list takes the room the row leaves");
}
