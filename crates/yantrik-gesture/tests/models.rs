//! Needs `--features models`: the shipped models load, find nothing in an empty room, and (when
//! pointed at photographs) find a hand and read it.

#![cfg(feature = "models")]

use yantrik_gesture::engine::{anchors, model_dir, Frame, Runtime, Tracker};

fn blank(w: usize, h: usize, v: u8) -> Frame {
    Frame {
        w,
        h,
        rgb: vec![v; w * h * 3],
    }
}

#[test]
fn anchors_are_blazepalms() {
    assert_eq!(anchors().len(), 2016);
}

#[test]
fn an_empty_room_has_no_hands() {
    let mut t =
        Tracker::load_with(Runtime::Tract, &model_dir(), 1).expect("the shipped models load");
    for v in [0u8, 128, 255] {
        assert!(t.track(&blank(320, 240, v)).unwrap().is_empty());
    }
    // Noise too.
    let mut f = blank(320, 240, 0);
    let mut x = 0x2545F4914F6CDD1Du64;
    for b in f.rgb.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x >> 56) as u8;
    }
    assert!(t.track(&f).unwrap().is_empty());
}

/// Photographs are not in the repository (their licence is not ours to grant). Point
/// `YANTRIK_GESTURE_TEST_IMAGES` at a folder holding `pointing_up.jpg` and `victory.jpg`
/// (MediaPipe's test pictures) to run this.
#[test]
fn a_photographed_hand_is_found_and_read() {
    let Some(dir) = std::env::var_os("YANTRIK_GESTURE_TEST_IMAGES") else {
        eprintln!("skipped: YANTRIK_GESTURE_TEST_IMAGES is not set");
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut t = Tracker::load_with(Runtime::Tract, &model_dir(), 1).unwrap();
    let cl = yantrik_gesture::Classifier::new(Default::default());
    let f = yantrik_gesture::engine::load_frame(&dir.join("pointing_up.jpg"), 320, 240).unwrap();
    let hands = t.track(&f).unwrap();
    assert_eq!(hands.len(), 1);
    assert!(
        cl.describe(&hands[0]).ends_with("pose Point"),
        "{}",
        cl.describe(&hands[0])
    );
    let f = yantrik_gesture::engine::load_frame(&dir.join("victory.jpg"), 320, 240).unwrap();
    t.rois_clear_for_test();
    let hands = t.track(&f).unwrap();
    assert_eq!(hands.len(), 1);
    assert!(
        cl.describe(&hands[0]).contains("[Ext, Ext, Curl, Curl]"),
        "{}",
        cl.describe(&hands[0])
    );
}
