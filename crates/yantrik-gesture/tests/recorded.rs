//! The recorded set: each stream yields exactly its expected gesture sequence (repeats of
//! `point` collapsed), and ordinary typing yields nothing.

use yantrik_gesture::stream::{self, Step};
use yantrik_gesture::synth;
use yantrik_gesture::{Classifier, Config, Gesture};

pub fn run(steps: &[Step]) -> Vec<Gesture> {
    let mut c = Classifier::new(Config::default());
    let mut out = Vec::new();
    for s in steps {
        out.extend(c.update(s.t, &s.to_hands().unwrap()));
    }
    // The trailing frames with no hand end any drag.
    out.extend(c.update(steps.last().map_or(0, |s| s.t) + 1000, &[]));
    out
}

/// `point` and drag moves repeat every frame; the sequence is what changes.
fn names(gs: &[Gesture]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for g in gs {
        let n = match g.p {
            Some(yantrik_gesture::Phase::Move) => continue,
            _ => g.g.name().to_string(),
        };
        if v.last() != Some(&n) {
            v.push(n);
        }
    }
    v
}

#[test]
fn every_recorded_stream_yields_its_gestures() {
    for (name, steps, want) in synth::recorded_set() {
        let got = names(&run(&steps));
        assert_eq!(got, want, "stream {name}");
    }
}

#[test]
fn the_committed_streams_are_what_the_generator_makes() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/streams");
    for (name, steps, want) in synth::recorded_set() {
        let path = dir.join(format!("{name}.jsonl"));
        let on_disk = stream::read(std::io::BufReader::new(
            std::fs::File::open(&path).unwrap_or_else(|e| {
                panic!(
                    "{}: {e}; run `yantrik-gesture gen-streams tests/streams`",
                    path.display()
                )
            }),
        ))
        .unwrap();
        assert_eq!(on_disk.len(), steps.len(), "{name}: length");
        for (a, b) in on_disk.iter().zip(&steps) {
            assert_eq!(a.t, b.t);
            for (ha, hb) in a.hands.iter().zip(&b.hands) {
                for (pa, pb) in ha.iter().zip(hb) {
                    for k in 0..3 {
                        assert!(
                            (pa[k] - pb[k]).abs() < 1e-5,
                            "{name}: drifted from the committed stream"
                        );
                    }
                }
            }
        }
        let expect = std::fs::read_to_string(dir.join(format!("{name}.expect"))).unwrap();
        assert_eq!(
            expect.split_whitespace().collect::<Vec<_>>(),
            want,
            "{name}: expectation file"
        );
        assert_eq!(
            names(&run(&on_disk)),
            want,
            "{name}: replay of the committed file"
        );
    }
}

#[test]
fn point_and_pinch_say_where() {
    let set = synth::recorded_set();
    let pinch = &set.iter().find(|s| s.0 == "pinch").unwrap().1;
    let gs = run(pinch);
    let p = gs.iter().find(|g| g.g.name() == "pinch").unwrap();
    // The hand was at (0.42, 0.61) of the screen: the fingers' own spot, within a finger's width.
    assert!((p.x.unwrap() - 0.42).abs() < 0.08, "x {:?}", p.x);
    assert!((p.y.unwrap() - 0.61).abs() < 0.12, "y {:?}", p.y);
    let swipe = &set.iter().find(|s| s.0 == "swipe_left").unwrap().1;
    assert!(run(swipe).iter().any(|g| g.g.name() == "swipe_left"));
}

#[test]
fn typing_makes_no_gestures() {
    // Ten minutes of synthetic typing in front of the camera, one or two hands, many seeds.
    let mut total = 0;
    for seed in 1..=30u64 {
        let steps = synth::typing(20_000, seed * 7919, seed % 2 == 0);
        let gs = run(&steps);
        assert!(
            gs.is_empty(),
            "seed {seed}: {:?}",
            gs.iter().map(|g| (g.g.name(), g.t)).collect::<Vec<_>>()
        );
        total += steps.len();
    }
    assert!(total > 15_000);
}

#[test]
fn a_hand_that_flickers_away_does_not_click() {
    // Pose seen for two frames only: below the debounce, nothing.
    let tr = synth::Track::new(vec![
        (0, synth::Spec::fist(0.5, 0.5)),
        (200, synth::Spec::fist(0.5, 0.5)),
        (210, synth::Spec::pinch(0.5, 0.5)),
        (270, synth::Spec::pinch(0.5, 0.5)),
        (280, synth::Spec::fist(0.5, 0.5)),
        (800, synth::Spec::fist(0.5, 0.5)),
    ]);
    let gs = run(&synth::render(&[tr], 900, 5, 0.002));
    assert!(gs.is_empty(), "{gs:?}");
}
