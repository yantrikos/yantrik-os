use crate::lines::{next_line, Next};

#[test]
fn a_line_is_read_whole_and_one_over_the_bound_is_skipped_to_its_end() {
    let long = "x".repeat(5000);
    let script = format!("open 1 0\n{long}\ntrip 2 3\n{}\nlast", "y".repeat(4096));
    let mut r = script.as_bytes();
    assert_eq!(next_line(&mut r, 4096), Next::Line("open 1 0".into()));
    assert_eq!(next_line(&mut r, 4096), Next::TooLong, "5000 bytes is over 4 KB");
    assert_eq!(next_line(&mut r, 4096), Next::Line("trip 2 3".into()), "the one after it is read as ever");
    assert_eq!(next_line(&mut r, 4096), Next::Line("y".repeat(4096)), "exactly 4 KB is allowed");
    assert_eq!(next_line(&mut r, 4096), Next::Line("last".into()), "a last line with no end is a line");
    assert_eq!(next_line(&mut r, 4096), Next::Closed);
}

#[test]
fn a_line_with_no_end_that_never_stops_is_never_held() {
    // Ten megabytes and no newline: the reader holds nothing of it.
    let endless = "z".repeat(10 * 1024 * 1024);
    let mut r = std::io::BufReader::with_capacity(8192, endless.as_bytes());
    assert_eq!(next_line(&mut r, 4096), Next::TooLong);
    assert_eq!(next_line(&mut r, 4096), Next::Closed);
}

#[test]
fn what_is_not_text_is_read_lossily_and_means_nothing() {
    let mut r: &[u8] = b"\xff\xfe open 1 0\n";
    let Next::Line(l) = next_line(&mut r, 4096) else { panic!() };
    assert!(!l.starts_with("open"));
}
