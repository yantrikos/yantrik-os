//! The one true line's buttons only get clicks if the line is declared after the full-size
//! Flickable in the home: Slint hands events to later siblings first (#1524, review of #1526).

#[test]
fn the_line_is_declared_after_the_flickable_so_its_buttons_get_the_click() {
    let home = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/components/desktop_home.slint")).unwrap();
    let flick = home.find("flick := Flickable").expect("the home has its Flickable");
    let line = home.find("line := OneTrueLine").expect("the home has the one true line");
    assert!(line > flick, "OneTrueLine must be declared after the Flickable, or the Flickable takes the press");
    assert_eq!(home.matches("line := OneTrueLine").count(), 1);
}
