use super::pcm::*;

fn tone(n: usize) -> Vec<f32> {
    vec![0.5; n]
}

#[test]
fn silence_over_eighty_ms_at_the_start_and_over_a_hundred_and_fifty_at_the_end_is_taken_off() {
    let mut s = vec![0.0; 10_000];
    s.extend(tone(100));
    s.extend(vec![0.0; 20_000]);
    let t = trim(&s);
    assert_eq!(t.len(), LEAD + 100 + TAIL);
    assert!(t[..LEAD].iter().all(|x| *x == 0.0) && t[LEAD] == 0.5 && t[LEAD + 99] == 0.5);
}

#[test]
fn shorter_silence_is_left_as_it_is_and_the_sound_is_never_touched() {
    let mut s = vec![0.0; 1000];
    s.extend(tone(500));
    s.extend(vec![0.0; 2000]);
    assert_eq!(trim(&s), &s[..]);
    // a soft sound just over the threshold is sound, not silence
    let soft = vec![QUIET * 1.5; 3000];
    assert_eq!(trim(&soft), &soft[..]);
}

#[test]
fn a_sound_of_silence_alone_is_nothing() {
    assert!(trim(&vec![0.0; 50_000]).is_empty());
    assert!(trim(&[]).is_empty());
}

#[test]
fn pieces_are_joined_with_a_pause_of_a_hundred_and_fifty_ms_and_nothing_else() {
    assert_eq!(PAUSE, 3600);
    let j = join(vec![tone(10), tone(20), tone(30)]);
    assert_eq!(j.len(), 60 + 2 * PAUSE);
    assert!(j[10..10 + PAUSE].iter().all(|x| *x == 0.0));
    assert_eq!(j[10 + PAUSE], 0.5);
    assert_eq!(join(vec![tone(7)]), tone(7));
    assert!(join(vec![]).is_empty());
}

#[test]
fn sixteen_bit_output_is_little_endian_and_clamped() {
    let b = to_pcm16(&[0.0, 1.0, -1.0, 2.0, -2.0, 0.5]);
    let v: Vec<i16> = b.chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
    assert_eq!(v, [0, 32767, -32767, 32767, -32767, 16383]);
    assert_eq!(to_pcm16(&[f32::NAN]), [0, 0]);
}
