use super::server::serve;
use super::speak::Failed;
use super::wire::{Header, MAX_SOUND, MAX_TEXT, READY};

fn frame(turn: u64, text: &[u8]) -> Vec<u8> {
    let mut data = Header::encode(turn, text.len()).to_vec();
    data.extend(text);
    data
}

#[test]
fn one_sentence_at_a_time_and_each_answered_for_its_own_turn() {
    let mut input = frame(1, b"Hello there.");
    input.extend(frame(2, "Caf\u{e9} is open.".as_bytes()));
    input.extend(frame(3, &vec![b'a'; MAX_TEXT]));
    let mut asked = Vec::new();
    let mut out = Vec::new();
    serve(&input[..], &mut out, |text| {
        asked.push(text.len());
        Ok(vec![asked.len() as u8; 2 * asked.len()])
    })
    .unwrap();
    assert_eq!(asked, [12, 14, MAX_TEXT]);
    let mut expected = READY.to_vec();
    for turn in 1..=3u8 {
        expected.extend(Header::encode(turn as u64, 2 * turn as usize));
        expected.extend(vec![turn; 2 * turn as usize]);
    }
    assert_eq!(out, expected);
}

#[test]
fn a_frame_that_is_not_a_clean_sentence_never_reaches_the_voice() {
    let mut long = frame(1, &vec![b'a'; MAX_TEXT + 1]);
    long.truncate(Header::SIZE);
    for bad in [
        vec![1],
        frame(1, b""),
        long,
        frame(1, b"a\nb"),
        frame(1, b"a\x00b"),
        frame(1, b"a\x1bb"),
        frame(1, &[0xff, 0xfe]),
        frame(1, b"\xc2\x85"), // U+0085, a control character
        frame(2, b"Hello"),
        Header::encode(1, 5).to_vec(), // a header with no text after it
    ] {
        let mut out = Vec::new();
        assert!(serve(&bad[..], &mut out, |_| panic!("a bad frame reached the voice")).is_err(), "{bad:?}");
        assert_eq!(out, READY, "nothing is answered");
    }
}

#[test]
fn a_voice_that_says_too_much_publishes_nothing() {
    for result in [Ok(vec![0; MAX_SOUND + 2]), Ok(vec![0; 3])] {
        let mut out = Vec::new();
        assert!(serve(&frame(1, b"Hello")[..], &mut out, |_| result.clone()).is_err());
        assert_eq!(out, READY);
    }
}

#[test]
fn nothing_to_say_is_an_empty_answer_and_the_next_turn_goes_on() {
    let mut input = frame(1, b"...");
    input.extend(frame(2, b"Hi"));
    let mut calls = 0;
    let mut out = Vec::new();
    serve(&input[..], &mut out, |_| {
        calls += 1;
        Ok(if calls == 1 { vec![] } else { vec![1, 0] })
    })
    .unwrap();
    let mut expected = READY.to_vec();
    expected.extend(Header::encode(1, 0));
    expected.extend(Header::encode(2, 2));
    expected.extend([1, 0]);
    assert_eq!(out, expected);
}

#[test]
fn the_end_of_the_pipe_between_turns_ends_the_worker_quietly() {
    let mut out = Vec::new();
    assert!(serve(&b""[..], &mut out, |_| panic!()).is_ok());
    assert_eq!(out, READY);
}

#[test]
fn a_sentence_that_cannot_be_made_is_an_answer_and_the_next_sentence_is_served() {
    let mut input = frame(1, b"Hello there.");
    input.extend(frame(2, b"Fine."));
    let mut out = Vec::new();
    let served = serve(&input[..], &mut out, |text| if text.starts_with("Hello") { Err(Failed::Model) } else { Ok(vec![7, 7]) });
    assert_eq!(served, Ok(()), "a sentence that failed does not end the worker");
    let mut expected = READY.to_vec();
    expected.extend(Header::encode(1, 1));
    expected.push(0);
    expected.extend(Header::encode(2, 2));
    expected.extend([7, 7]);
    assert_eq!(out, expected);
}
