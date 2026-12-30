use super::*;
use std::process::Command;
use std::time::{Duration, Instant};

fn stand_in(body: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", body]);
    cmd
}

const LIMIT: Duration = Duration::from_secs(20);

#[test]
fn header_carries_the_turn_and_the_count_and_nothing_else() {
    let bytes = Header::encode(7, 300);
    assert_eq!(Header::decode(bytes, 7, 0..=300), Ok(300));
    assert_eq!(Header::decode(bytes, 8, 0..=300), Err(Error::Stale));
    assert_eq!(Header::decode(bytes, 7, 0..=299), Err(Error::Invalid));
    assert_eq!(Header::decode(Header::encode(1, 0), 1, 1..=5), Err(Error::Invalid));
}

#[test]
fn the_greeting_is_whatever_the_caller_asks_for() {
    assert!(Pipe::spawn(stand_in("printf AB01"), "t", b"AB01", || true, LIMIT).is_ok());
    assert_eq!(
        Pipe::spawn(stand_in("printf AB02"), "t", b"AB01", || true, LIMIT).err(),
        Some(Error::Invalid)
    );
    assert_eq!(
        Pipe::spawn(stand_in("exit 1"), "t", b"AB01", || true, LIMIT).err(),
        Some(Error::Stopped)
    );
}

#[test]
fn one_absolute_deadline_ends_a_silent_child_and_retires_it() {
    let mut pipe = Pipe::spawn(stand_in("printf AB01; exec /bin/sleep 30"), "t", b"AB01", || true, LIMIT).unwrap();
    let start = Instant::now();
    let result = pipe.request(
        || true,
        Duration::from_millis(150),
        || Ok(()),
        |io, turn, sent| {
            io.write(&Header::encode(turn, 0), sent)?;
            let mut h = [0; Header::SIZE];
            io.read(&mut h)
        },
    );
    assert_eq!(result, Err(Error::Timeout));
    assert!(start.elapsed() < Duration::from_secs(5));
    assert!(pipe.child.is_none(), "a turn that lost its framing retires the child");
    assert_eq!(pipe.request(|| true, LIMIT, || Ok(()), |_, _, _| Ok(())), Err(Error::Stopped));
}

#[test]
fn a_cancel_before_the_first_byte_keeps_the_child() {
    let mut pipe = Pipe::spawn(stand_in("printf AB01; exec /bin/sleep 30"), "t", b"AB01", || true, LIMIT).unwrap();
    assert_eq!(
        pipe.request(|| false, LIMIT, || Ok(()), |_, _, _| Ok(())),
        Err(Error::Cancelled)
    );
    assert!(pipe.child.is_some());
    assert_eq!(
        pipe.request(|| true, LIMIT, || Err(Error::Invalid), |_, _, _| Ok(())),
        Err(Error::Invalid)
    );
    assert!(pipe.child.is_some(), "a refusal before the first byte keeps the child too");
}
