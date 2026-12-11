use super::*;

const A: &str = "\x1b]133;A\x07";
const B: &str = "\x1b]133;B\x07";
const C: &str = "\x1b]133;C\x07";

fn parser(rows: u16, cols: u16) -> vt100::Parser<Marks> {
    vt100::Parser::new_with_callbacks(rows, cols, 100, Marks::default())
}

fn feed(p: &mut vt100::Parser<Marks>, s: &str) {
    p.process(s.as_bytes());
}

fn typed(p: &vt100::Parser<Marks>) -> Option<String> {
    p.callbacks().typed(p.screen())
}

#[test]
fn marks_are_parsed_when_the_bytes_arrive_in_pieces_and_the_grid_is_untouched() {
    let whole = format!("\x1b]7;file://box/home/a%20b\x07{A}$ {B}ls\r\n{C}out\r\n\x1b]133;D;3\x07{A}$ {B}");
    let mut one = parser(5, 40);
    feed(&mut one, &whole);
    // Every split point, down to one byte at a time, reaches the same state and the same screen.
    for step in 1..whole.len() {
        let mut p = parser(5, 40);
        for chunk in whole.as_bytes().chunks(step) {
            p.process(chunk);
        }
        assert_eq!(p.screen().contents(), one.screen().contents(), "step {step}");
        assert_eq!(p.callbacks().phase(), Phase::Typing, "step {step}");
        assert_eq!(p.callbacks().dir(), Some(std::path::Path::new("/home/a b")), "step {step}");
        assert_eq!(p.callbacks().last_status(), Some(3), "step {step}");
    }
    assert_eq!(one.screen().contents(), "$ ls\nout\n$ ");
    let ran = one.callbacks_mut().take_ran();
    assert_eq!(ran, [Ran { command: "ls".into(), dir: Some("/home/a b".into()), status: Some(3), hidden: false }]);
    assert!(one.callbacks_mut().take_ran().is_empty(), "taken once");
}

#[test]
fn a_prompt_the_person_changed_is_still_where_the_typing_starts() {
    let mut p = parser(5, 40);
    feed(&mut p, &format!("{A}$ {B}x\r\n{C}\x1b]133;D;0\x07"));
    // A longer, coloured prompt: the start is where the mark says, not where the old one ended.
    feed(&mut p, &format!("{A}\x1b[32muser@box\x1b[0m:~/src> {B}git ch"));
    assert_eq!(typed(&p).as_deref(), Some("git ch"));
    assert_eq!(p.callbacks().phase(), Phase::Typing);
}

#[test]
fn a_trailing_space_is_typed_text() {
    let mut p = parser(5, 40);
    feed(&mut p, &format!("{A}$ {B}git "));
    assert_eq!(typed(&p).as_deref(), Some("git "));
}

#[test]
fn a_line_that_wraps_is_one_line_and_a_wide_character_is_one_character() {
    let mut p = parser(5, 12);
    feed(&mut p, &format!("{A}$ {B}echo 日本語 abcdefghij"));
    assert_eq!(typed(&p).as_deref(), Some("echo 日本語 abcdefghij"));
    assert!(p.screen().cursor_position().0 >= 1, "the line did wrap");
}

#[test]
fn a_line_that_scrolled_the_screen_is_still_read_from_its_start() {
    let mut p = parser(3, 10);
    feed(&mut p, &format!("one\r\ntwo\r\n{A}$ {B}aaaaaaaabbbbbbbbbbcccccc"));
    assert_eq!(typed(&p).as_deref(), Some("aaaaaaaabbbbbbbbbbcccccc"));
}

#[test]
fn the_command_is_read_when_it_runs_and_a_prompt_with_no_end_mark_ends_it_without_a_status() {
    let mut p = parser(5, 40);
    feed(&mut p, &format!("{A}$ {B}make test\r\n{C}"));
    assert_eq!(p.callbacks().phase(), Phase::Running);
    feed(&mut p, &format!("{A}$ {B}"));
    let ran = p.callbacks_mut().take_ran();
    assert_eq!(ran.len(), 1);
    assert_eq!((ran[0].command.as_str(), ran[0].status), ("make test", None));
}

#[test]
fn an_empty_line_and_a_full_screen_program_leave_nothing() {
    let mut p = parser(5, 40);
    feed(&mut p, &format!("{A}$ {B}\r\n\x1b]133;D;0\x07{A}$ {B}"));
    assert!(p.callbacks_mut().take_ran().is_empty());
    feed(&mut p, "abc\x1b[?1049h");
    assert_eq!(typed(&p), None, "the alternate screen has the keyboard");
}

#[test]
fn a_password_style_prompt_hides_the_line() {
    let mut p = parser(5, 40);
    feed(&mut p, &format!("{A}$ {B}hunter2"));
    p.callbacks_mut().note_echo(true);
    assert_eq!(typed(&p), None);
    feed(&mut p, &format!("\r\n{C}\x1b]133;D;0\x07"));
    let ran = p.callbacks_mut().take_ran();
    assert!(ran.iter().all(|r| r.hidden), "{ran:?}");
}

#[test]
fn directories_are_decoded_and_must_be_absolute() {
    assert_eq!(dir_of("file://h/a/b%20c%C3%A9"), Some("/a/b cé".into()));
    assert_eq!(dir_of("file:///"), Some("/".into()));
    assert_eq!(dir_of("file://h/100%"), Some("/100%".into()));
    assert_eq!(dir_of("http://h/a"), None);
    assert_eq!(dir_of("file://h"), None);
}
