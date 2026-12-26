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

// ── #1985: the cost of the land came down with the stills unchanged ──

fn trip() -> Trip {
    let thing = |at, note| Thing { at, note };
    Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![thing(0.17, false), thing(0.30, true), thing(0.42, true), thing(0.60, true), thing(0.90, false)])
}

/// The land at rest and in flight, at three places of the eye, as it was drawn before it was made cheaper: not one pixel moves.
#[test]
fn the_land_is_drawn_to_the_pixel_as_it_was() {
    let d = day();
    let mut r = River::new(320, 200, 12_000);
    let mut out = vec![0; 320 * 200 * 4];
    let mut got = vec![];
    let rest = Stage::new(Scene::trip(trip()));
    for (at, t) in [(0.0f32, 4.0f32), (700.0, 5.0), (1439.0, 6.0)] {
        r.draw_scene(&rest, &d, Eye::on(at), t, &mut out);
        got.push(hash(&out));
    }
    let mut flight = Stage::new(Scene::river());
    r.go(&mut flight, Scene::trip(trip()), &d, Eye::on(0.0), 4.0, 2);
    for step in 0..30 {
        flight.advance(0.05);
        if step % 10 == 9 {
            r.draw_scene(&flight, &d, Eye::on(0.0), 4.0 + step as f32 * 0.05, &mut out);
            got.push(hash(&out));
        }
    }
    let edges = Stage::new(Scene::edges());
    r.draw_scene(&edges, &d, Eye::on(900.0), 4.0, &mut out);
    got.push(hash(&out));
    println!("{got:?}");
    assert_eq!(got, LAND_GOLD);
}
const LAND_GOLD: [u64; 7] = [363876716278443117, 14655247143431345209, 10347781247570027501, 11638808462823043967, 12261449460913466960, 3389071767892800358, 18072242093385339577];
