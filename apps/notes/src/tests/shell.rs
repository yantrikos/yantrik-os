//! Notes on the app shell's frame (slice 1): no shelf above the page, no footer below it, search
//! and the commands sent up to the bar as data, and Edit/Done on the folder line.

use std::path::PathBuf;

fn ui_source() -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/app.slint");
    std::fs::read_to_string(p).expect("Notes' screen")
}

#[test]
fn the_command_shelf_and_the_saved_state_footer_are_gone() {
    let s = ui_source();
    assert!(!s.contains("height:54px"), "the 54px command shelf is still drawn");
    assert!(!s.contains("height:38px"), "the 38px saved-state footer is still drawn");
    assert!(!s.contains("Ready when you are"), "the footer's idle line is still said");
}

#[test]
fn search_and_the_actions_go_up_to_the_bar_as_data() {
    let s = ui_source();
    assert!(s.contains("header-contract:true"), "Notes opts into the bar contract");
    assert!(s.contains("header-show-search:true") && s.contains("header-search-text<=>root.query"));
    assert!(!s.contains("search:=YInput"), "a second search field is still drawn in the library");
    assert!(s.contains("header-primary:{id:\"new\""), "one primary");
    // Everything that belonged to the shelf lives in More now, by the same action ids.
    for id in ["import", "pin", "new-window", "export", "copy"] {
        assert!(s.contains(&format!("{{id:\"{id}\"")), "{id} is no longer an action");
    }
    assert!(s.contains("id:root.trashed?\"restore\":\"trash\""));
}

#[test]
fn edit_and_done_sit_on_the_folder_line() {
    let s = ui_source();
    assert!(s.contains("label:root.preview?\"Edit\":\"Done\""), "Edit becomes Done while writing");
    assert!(!s.contains("root.preview?\"Write\":\"Read\""), "the shelf's Write/Read button is back");
}

#[test]
fn the_library_is_laid_in_the_scaffold_and_a_drawer_opens_it_when_it_does_not_fit() {
    let s = ui_source();
    assert!(s.contains("frame.sidebar-panel-width"), "the library takes the width the scaffold gives it, drawer or beside");
    assert!(s.contains("frame.close-drawers()"), "Escape closes an open drawer first");
    assert!(s.contains("header-sidebar-width:frame.sidebar-width"), "the toggle aligns to the sidebar seam");
}
