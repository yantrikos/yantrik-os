//! Today's river, to the pixel: the pictures below were hashed from the code before the light could change shape.
use yantrik_river::*;

pub fn hash(p: &[u8]) -> u64 {
    p.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

pub fn day() -> Day {
    let mut flow = [0.1f32; 96];
    for (q, f) in flow.iter_mut().enumerate() {
        *f += 0.8 * (-((q as f32 / 4.0 - 10.5) / 1.5).powi(2)).exp();
    }
    let m = |h: f32, kind, waits| Moment { at: h * 60.0, kind, waits };
    Day { now: 900.0, flow, moments: vec![m(10.0, Kind::Meeting, false), m(13.8, Kind::Promise, true), m(15.0, Kind::Made, false)] }
}

#[test]
fn today_s_river_is_the_same_to_the_pixel() {
    let d = day();
    let mut r = River::new(320, 200, 12_000);
    let mut out = vec![0; 320 * 200 * 4];
    let mut got = vec![];
    for (hour, dist, t) in [(15.0f32, 4.6f32, 4.0f32), (11.0, 4.6, 5.0), (13.8, 3.4, 6.0)] {
        let eye = Eye { distance: dist, ..Eye::on(hour * 60.0) };
        r.draw(&d, eye, t, &mut out);
        got.push(hash(&out));
        r.draw_scene(&Stage::new(Scene::river()), &d, eye, t, &mut out);
        assert_eq!(hash(&out), *got.last().unwrap(), "through a form it is the same");
    }
    println!("{got:?}");
    assert_eq!(got, GOLD);
}
const GOLD: [u64; 3] = [1813290955273169153, 2667673021193404387, 32975245958462528];
