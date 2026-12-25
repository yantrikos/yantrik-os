use crate::reader::{Dropped, Heard, Reader};
use crate::{MAX_KNOTS, MAX_LINE};

fn day(extra: &str) -> String {
    let flow = vec!["0.5"; 96].join(",");
    format!(r#"{{"v":1,"say":"day","seq":1,"now":600.0,"flow":[{flow}],"knots":[{{"at":540.0,"kind":"meeting","waits":false,"line":"Standup","open":7}}],"unreadable":[],"summary":"1 on record for today."{extra}}}"#)
}

fn all(input: &[u8]) -> Vec<Heard> {
    let mut r = Reader::new(input);
    let mut out = vec![];
    loop {
        let h = r.next_heard();
        let done = h == Heard::Closed;
        out.push(h);
        if done {
            return out;
        }
    }
}

#[test]
fn a_good_line_is_a_day_and_the_end_of_the_pipe_is_closed() {
    let v = all(format!("{}\n", day("")).as_bytes());
    assert_eq!(v.len(), 2);
    let Heard::Day(f) = &v[0] else { panic!("{:?}", v[0]) };
    assert_eq!((f.seq, f.opens.clone(), f.lines.clone()), (1, vec![7], vec!["Standup".to_string()]));
    assert_eq!(f.day.moments[0].kind, yantrik_river::Kind::Meeting);
    assert_eq!(f.day.flow[0], 0.5);
    assert_eq!(v[1], Heard::Closed);
}

#[test]
fn a_line_with_no_newline_at_the_end_is_still_read() {
    assert!(matches!(all(day("").as_bytes())[0], Heard::Day(_)));
}

#[test]
fn a_line_that_cannot_be_read_is_dropped_and_said_and_the_next_one_is_read() {
    let input = format!("not json\n{}\n", day(""));
    let v = all(input.as_bytes());
    assert_eq!(v[0], Heard::Dropped(Dropped::Unreadable));
    assert!(matches!(v[1], Heard::Day(_)));
}

#[test]
fn a_line_over_sixty_four_kilobytes_is_dropped_whole_and_the_next_is_read() {
    let mut input = vec![b'a'; MAX_LINE + 1];
    input.push(b'\n');
    input.extend_from_slice(day("").as_bytes());
    input.push(b'\n');
    let v = all(&input);
    assert_eq!(v[0], Heard::Dropped(Dropped::TooLong));
    assert!(matches!(v[1], Heard::Day(_)));
}

#[test]
fn a_line_of_exactly_the_bound_is_not_too_long() {
    let mut input = vec![b' '; MAX_LINE - day("").len()];
    input.extend_from_slice(day("").as_bytes());
    input.push(b'\n');
    assert_eq!(input.len() - 1, MAX_LINE);
    assert!(matches!(all(&input)[0], Heard::Day(_)));
}

#[test]
fn more_than_two_hundred_knots_is_dropped() {
    let knot = r#"{"at":1.0,"kind":"made","waits":false,"line":"x","open":1}"#;
    let knots = vec![knot; MAX_KNOTS + 1].join(",");
    let flow = vec!["0"; 96].join(",");
    let l = format!(r#"{{"v":1,"say":"day","seq":1,"now":1.0,"flow":[{flow}],"knots":[{knots}],"unreadable":[],"summary":""}}"#);
    assert_eq!(all(l.as_bytes())[0], Heard::Dropped(Dropped::TooManyKnots));
}

#[test]
fn a_flow_that_is_not_ninety_six_quarters_is_dropped() {
    let l = day("").replace(&vec!["0.5"; 96].join(","), "0.5,0.5");
    assert_eq!(all(l.as_bytes())[0], Heard::Dropped(Dropped::Shape));
}

#[test]
fn a_kind_or_a_version_it_does_not_know_is_dropped() {
    assert_eq!(all(day("").replace("meeting", "party").as_bytes())[0], Heard::Dropped(Dropped::Shape));
    assert_eq!(all(day("").replace("\"v\":1", "\"v\":2").as_bytes())[0], Heard::Dropped(Dropped::Version));
}

#[test]
fn a_knot_outside_the_day_or_a_time_that_is_not_a_number_is_dropped() {
    assert_eq!(all(day("").replace("540.0", "1440.0").as_bytes())[0], Heard::Dropped(Dropped::Shape));
    assert_eq!(all(day("").replace("540.0", "-1.0").as_bytes())[0], Heard::Dropped(Dropped::Shape));
    assert_eq!(all(day("").replace("\"now\":600.0", "\"now\":2000.0").as_bytes())[0], Heard::Dropped(Dropped::Shape));
}

#[test]
fn flow_values_are_held_between_zero_and_one() {
    let l = day("").replace("0.5,0.5", "9.0,-3.0");
    let Heard::Day(f) = &all(l.as_bytes())[0] else { panic!() };
    assert_eq!((f.day.flow[0], f.day.flow[1]), (1.0, 0.0));
}

#[test]
fn a_day_that_is_older_than_the_last_is_dropped() {
    let a = day("");
    let b = day("").replace("\"seq\":1", "\"seq\":2");
    let input = format!("{b}\n{a}\n");
    let v = all(input.as_bytes());
    assert!(matches!(v[0], Heard::Day(_)));
    assert_eq!(v[1], Heard::Dropped(Dropped::Stale));
}

#[test]
fn private_is_heard_and_a_private_line_carries_nothing_else() {
    let v = all(br#"{"v":1,"say":"private"}"#);
    assert_eq!(v[0], Heard::Private);
    let v = all(br#"{"v":1,"say":"private","knots":[]}"#);
    assert_eq!(v[0], Heard::Dropped(Dropped::Shape), "a line that says private and carries more is not trusted");
}

#[test]
fn text_that_is_not_utf8_is_dropped_not_a_crash() {
    assert_eq!(all(b"\xff\xfe\n")[0], Heard::Dropped(Dropped::Unreadable));
}

#[test]
fn the_open_line_names_a_day_and_a_knot() {
    assert_eq!(crate::host::Handed::line(3, 9), "open 3 9\n");
}

#[test]
fn reduce_motion_is_read_and_is_off_when_the_line_does_not_say() {
    let Heard::Day(f) = &all(day("").as_bytes())[0] else { panic!() };
    assert!(!f.reduce_motion);
    let Heard::Day(f) = &all(day(r#","calm":true"#).as_bytes())[0] else { panic!() };
    assert!(f.reduce_motion);
}

#[test]
fn a_knot_is_openable_unless_the_line_says_it_is_not() {
    let Heard::Day(f) = &all(day("").as_bytes())[0] else { panic!() };
    assert_eq!(f.openable, vec![true]);
    let Heard::Day(f) = &all(day("").replace("\"open\":7", "\"open\":7,\"openable\":false").as_bytes())[0] else { panic!() };
    assert_eq!(f.openable, vec![false]);
}
