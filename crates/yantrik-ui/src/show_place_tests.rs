//! What reads the source: the page server's wiring in `files_open` (#2153). No `crate::` item is used, so these run alone with `rustc --test`.

fn body<'a>(src: &'a str, from: &str) -> &'a str {
    let at = &src[src.find(from).unwrap_or_else(|| panic!("{from} is there"))..];
    &at[..at.find("\n}\n").unwrap_or(at.len())]
}

/// Only a page is served; a PDF or anything else the browser opens goes by its path, as before.
#[test]
fn only_a_page_is_served_and_the_rest_of_the_browsers_types_go_by_their_path() {
    let src = include_str!("control_files_show.rs");
    let launch = body(src, "pub(crate) fn launch(");
    let page = launch.find("is_page(&whole.name)").expect("a page is told from the rest by its name");
    let served = launch.find("the_place().show(").expect("a page is served");
    assert!(page < served);
    assert!(launch.contains("open_with::launch(&approved.action, &whole.name, &whole.full, None)"), "any other file goes by its path");
}

/// The place answers nothing while Private mode is on or the lock is asked for or up.
#[test]
fn the_place_is_shut_in_private_mode_and_by_the_lock() {
    let src = include_str!("control_files_show.rs");
    let place = body(src, "fn the_place(");
    assert!(place.contains("shut_when(") && place.contains("private_mode::is_on()") && place.contains("session_lock::lock_asked_or_up()"));
    assert!(body(src, "pub(crate) fn launch(").contains("the_place()"), "every show goes through it");
}

/// A name that spells a dot as `%2e` or hides a character is refused before the file is looked at.
#[test]
fn an_odd_name_is_refused_before_the_file_is_looked_at() {
    let src = include_str!("control_files_mind.rs");
    let verdict = body(src, "pub fn entry_verdict(");
    assert!(verdict.find("odd_name(").expect("the name is asked") < verdict.find("home_paths::stat(").unwrap());
}

/// The act's description tells the mind what a served page has not.
#[test]
fn the_act_tells_the_mind_to_put_the_data_into_the_page() {
    let src = include_str!("control_files.rs");
    let open = &src[src.find("Action::new(\"files_open\"").unwrap()..];
    let open = &open[..open.find(".action(").unwrap_or(open.len())];
    assert!(open.contains("put the data into the page"), "{open}");
    assert!(open.contains("no storage") || open.contains("cannot load its own"), "and says why");
}
