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
    assert!(c.contains("slider-room: root.slider-label != \"\" ? slider-block.preferred-height : 0px;"), "the row's room is its preferred height, and nothing without one");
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
    let row_end = tail.find("slider-note").expect("the row holds its note");
    let row_src = &tail[..row_end];
    assert!(row_src.contains("YSlider"), "the row holds the slider");
    // Nothing positions the row, and it sets no height of its own: its preferred height is what
    // the popup counts, and a height it set itself would be that number, asked of itself.
    let head = &row_src[..row_src.find("if root.slider-label").expect("the row's first child")];
    for banned in ["x:", "y:", "height:", "width:"] {
        assert!(!head.contains(banned), "the row does not set `{banned}` (it is laid out by the column)");
    }
    assert!(!src[list..row].contains("height: parent.height"), "the list takes what is left by stretching, not by subtraction");
    assert!(src[list..items].contains("vertical-stretch: 1;"), "the list takes the room the row leaves");
}

const WINDOW: &str = include_str!("../slint/app_window.slint");
const SLIDER: &str = include_str!("../slint/y_slider.slint");

#[test]
fn the_windows_see_through_slider_is_the_headers_one_row_and_keeps_once_per_change() {
    let c = compact();
    // One component, one row: the header's own slider row serves the window's setting; no second slider.
    assert_eq!(c.matches("YSlider {").count(), 1, "the header has the one slider");
    assert!(c.contains("changed(v) => { if (root.window-slider) { WindowChrome.see-through-set(v); }"), "a step of a drag is a redraw");
    assert!(c.contains("released(v) => { if (root.window-slider) { WindowChrome.see-through-commit(v); } }"), "the let go is the one keep");
    // A screen reader says the percent the readout shows, not the step.
    assert!(c.contains("value-text: root.window-slider ? root.slider-readout : \"\";"));
    let s = strip(SLIDER).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(s.contains("accessible-value: root.value-text != \"\" ? root.value-text : root.shown;"));
    // The slider's release: after a pointer drag (up or cancel), and for each key, wheel click or
    // assistive-technology change (`commit` outside a drag).
    assert!(s.contains("if (!root.dragging) { root.released(next); }"));
    assert!(s.contains("PointerEventKind.up && root.dragging"));
}

#[test]
fn the_see_through_ground_is_under_everything_below_the_bar() {
    // Text drawn on the window's ground has the ground (at least the app's floor) under it: the
    // ground rectangle covers the whole of the content area, and the content is its sibling after it.
    let w = strip(WINDOW).split_whitespace().collect::<Vec<_>>().join(" ");
    let ground = w.find("if root.see-through < 1.0 : Rectangle { x: 0px; y: root.show-bar ? Theme.h-app-header : 0px; width: root.width; height: root.height - self.y;").expect("the ground covers the content area");
    let content = w.find("@children").expect("the content");
    assert!(ground < content, "the ground is drawn before (under) the app");
}

#[test]
fn a_drag_cut_short_by_the_popup_closing_is_released_once() {
    let c = compact();
    let s = strip(SLIDER).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        s.contains("public function settle() { if (root.dragging) { root.dragging = false; root.gliding = false; root.released(root.dragged); } }"),
        "settling ends the drag and releases the level in hand, and does nothing without a drag"
    );
    assert!(s.contains("property <bool> held: area.pressed; changed held => { if (!root.held) { root.settle(); } }"), "a pointer that is no longer held ends a drag still going, however the hold was lost");
    // Once: the pointer-up after a settle finds no drag to release.
    assert!(s.contains("PointerEventKind.up && root.dragging"));
}
