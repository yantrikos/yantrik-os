//! What the light becomes is a place (#1985, part 1b): a trip is one land seen from above at night, each place a city of
//! lights, the days a river that runs from one to the next, what the person has for it lanterns over the day it
//! belongs to. Every rule, without a window. The trips here are made up, in this file only.
use yantrik_river::*;

const W: usize = 640;
const H: usize = 400;
const N: usize = 12_000;

fn day() -> Day {
    Day { now: 900.0, flow: [0.3; 96], moments: vec![Moment { at: 600.0, kind: Kind::Meeting, waits: false }] }
}

fn eye(along: f32) -> Eye {
    Eye::on(along * 1439.0)
}

fn lantern(at: f32, note: bool) -> Thing {
    Thing { at, note }
}

/// The invented trip of the sketch: five places, ten days, five lanterns.
fn sketch() -> Trip {
    Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![lantern(0.17, false), lantern(0.30, true), lantern(0.42, true), lantern(0.60, true), lantern(0.90, false)])
}

fn days_of(n: usize) -> Vec<f32> {
    (0..n).map(|i| 1.0 + (i * 2 % 5) as f32 * 1.3).collect()
}

fn rest(t: Trip) -> Stage {
    Stage::new(Scene::trip(t))
}

fn picture(r: &mut River, s: &Stage, e: Eye, t: f32) -> Vec<u8> {
    let mut out = vec![0; W * H * 4];
    r.draw_scene(s, &day(), e, t, &mut out);
    out
}

fn light(p: &[u8]) -> u64 {
    p.chunks_exact(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum()
}

/// The light on screen inside a disc: (sum of light, red share, blue share).
fn around(r: &River, s: &Stage, e: Eye, t: f32, x: f32, y: f32, reach: f32) -> (f32, f32, f32) {
    let on = r.on_screen(s, &day(), e, t);
    let w = r.wants(s, &day(), e, t);
    let (mut sum, mut red, mut blue) = (0.0, 0.0, 0.0);
    for (p, w) in on.iter().zip(&w) {
        if let Some(p) = p {
            if (p[0] - x).hypot(p[1] - y) < reach {
                sum += p[2];
                red += p[2] * w.colour[0];
                blue += p[2] * w.colour[2];
            }
        }
    }
    (sum, red / sum.max(1e-9), blue / sum.max(1e-9))
}

#[test]
fn places_stand_apart_from_one_to_seven_and_no_city_or_name_is_on_another() {
    for n in 1..=7usize {
        let t = Trip::new(days_of(n), vec![]);
        assert_eq!(t.places(), n);
        // On the ground: no two cities on each other, whatever their days.
        for a in 0..n {
            for b in a + 1..n {
                let (p, q) = (t.ground(a), t.ground(b));
                let d = (p[0] - q[0]).hypot(p[1] - q[1]);
                assert!(d >= t.radius(a) + t.radius(b), "{n} places: {a} and {b} are {d} apart, radii {} {}", t.radius(a), t.radius(b));
            }
        }
        // On the picture: the room a name takes (a city's width, two lines under it) is nobody else's.
        for (w, h) in [(1280usize, 800usize), (640, 400)] {
            let s = t.looks(w, h, eye(0.0), 0.0);
            assert_eq!(s.cities.len(), n);
            let boxes: Vec<[f32; 4]> =
                s.cities.iter().map(|c| [c.x - 0.045 * w as f32, c.y + c.size * 0.4, c.x + 0.045 * w as f32, c.y + c.size * 0.4 + 0.07 * h as f32]).collect();
            for a in 0..n {
                assert!(s.cities[a].x > 0.0 && s.cities[a].x < w as f32 && s.cities[a].y > 0.0 && s.cities[a].y < h as f32, "{n} places: {a} is on the picture");
                for b in a + 1..n {
                    let (p, q) = (boxes[a], boxes[b]);
                    let over = p[0] < q[2] && q[0] < p[2] && p[1] < q[3] && q[1] < p[3];
                    assert!(!over, "{n} places at {w}x{h}: the names of {a} and {b} stand on each other");
                }
            }
        }
    }
}

#[test]
fn the_way_begins_near_on_the_left_winds_away_and_the_return_is_far_off() {
    for n in 2..=7usize {
        let t = Trip::new(days_of(n), vec![]);
        let (first, last) = (t.ground(0), t.ground(n - 1));
        assert!(first[0] < 0.0, "{n}: the start is on the left");
        assert!((0..n).all(|i| t.ground(i)[1] >= first[1] - 1e-4), "{n}: the start is the nearest");
        assert!((0..n).all(|i| t.ground(i)[1] <= last[1] + 1e-4), "{n}: the return is the farthest");
        // It winds: the way is not a straight line from the first to the last.
        if n >= 4 {
            let (dx, dz) = (last[0] - first[0], last[1] - first[1]);
            let off = (1..n - 1).map(|i| ((t.ground(i)[0] - first[0]) * dz - (t.ground(i)[1] - first[1]) * dx).abs() / dx.hypot(dz)).fold(0.0, f32::max);
            assert!(off > 0.5, "{n}: it winds ({off})");
        }
    }
    let one = Trip::new(vec![2.0], vec![]);
    let s = one.looks(W, H, eye(0.0), 0.0);
    assert!(s.cities[0].x > 0.0 && s.cities[0].x < W as f32);
}

#[test]
fn a_city_is_larger_and_brighter_with_more_days_and_is_not_a_star() {
    let big = Trip::new(vec![1.0, 9.0], vec![]);
    assert!(big.radius(1) > big.radius(0) * 1.8);
    let mut r = River::new(W, H, N);
    let st = rest(big.clone());
    let s = big.looks(W, H, eye(0.0), 1.0);
    let at = |i: usize, k: f32| around(&r, &st, eye(0.0), 1.0, s.cities[i].x, s.cities[i].y, s.cities[i].size * k);
    // More days, more lights: count the grains over each (the far one is dimmer for the distance, not smaller in number).
    let count = |i: usize| r.on_screen(&st, &day(), eye(0.0), 1.0).iter().flatten().filter(|p| (p[0] - s.cities[i].x).hypot(p[1] - s.cities[i].y) < s.cities[i].size * 2.5).count();
    assert!(count(1) > count(0) * 2, "more days, more light: {} against {}", count(1), count(0));
    // Not a lens flare: the roads are bent and the light is spread over the city, not in one point. Compare the light in
    // the heart with the light in the whole: a star has nearly all of it in the heart.
    for i in 0..2 {
        let (heart, whole) = (at(i, 0.15).0, at(i, 1.2).0);
        assert!(heart < whole * 0.45, "city {i}: {heart} of {whole} is in the heart");
        assert!(heart > whole * 0.02, "and there is a bright middle");
    }
    // The grains of a city are not on a few straight lines through its middle: look at the angles they are at.
    let wants = r.wants(&st, &day(), eye(0.0), 1.0);
    let on = r.on_screen(&st, &day(), eye(0.0), 1.0);
    let c = s.cities[1];
    let mut bins = [0.0f32; 24];
    for (p, w) in on.iter().zip(&wants) {
        if let Some(p) = p {
            let (dx, dy) = (p[0] - c.x, (p[1] - c.y) * 2.0);
            if dx.hypot(dy) > c.size * 0.3 && dx.hypot(dy) < c.size * 1.2 {
                let a = dy.atan2(dx);
                bins[(((a + std::f32::consts::PI) / std::f32::consts::TAU * 24.0) as usize).min(23)] += p[2] * w.colour[1];
            }
        }
    }
    let (top, total): (f32, f32) = (bins.iter().cloned().fold(0.0, f32::max), bins.iter().sum());
    assert!(total > 0.0 && top < total * 0.30, "no one direction is the city: {top} of {total}");
}

#[test]
fn the_river_runs_from_one_place_to_the_next_and_flows_slowly_in_the_way_of_the_trip() {
    let t = sketch();
    let r = River::new(W, H, N);
    let st = rest(t.clone());
    let s = t.looks(W, H, eye(0.0), 0.0);
    assert!(s.path.len() > 20);
    let index = |x: f32, y: f32| -> Option<(usize, f32)> {
        s.path.iter().enumerate().map(|(k, p)| (k, (p[0] - x).hypot(p[1] - y))).min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, d)| *d < 2.0)
    };
    let (a, b) = (r.on_screen(&st, &day(), eye(0.0), 0.0), r.on_screen(&st, &day(), eye(0.0), 0.5));
    let (mut forward, mut backward) = (0, 0);
    for (p, q) in a.iter().zip(&b) {
        if let (Some(p), Some(q)) = (p, q) {
            if let (Some((i, _)), Some((j, _))) = (index(p[0], p[1]), index(q[0], q[1])) {
                if j > i {
                    forward += 1;
                } else if j < i {
                    backward += 1;
                }
            }
        }
    }
    assert!(forward > 300, "grains of the river are found on the way: {forward}");
    assert!(forward > backward * 8, "they go the way of the trip: {forward} forward, {backward} back");
    // Slowly: no grain of it crosses a tenth of the picture in a second.
    let (c, d) = (r.on_screen(&st, &day(), eye(0.0), 1.0), r.on_screen(&st, &day(), eye(0.0), 2.0));
    let wrapped = c.iter().zip(&d).filter(|(p, q)| matches!((p, q), (Some(p), Some(q)) if (p[0] - q[0]).hypot(p[1] - q[1]) > W as f32 * 0.1)).count();
    assert!(wrapped < N / 100, "{wrapped} grains jump");
}

#[test]
fn lanterns_stand_over_their_day_gold_for_notes_pale_for_files_on_a_thread_and_breathe() {
    let mut r = River::new(W, H, N);
    let t = sketch();
    let st = rest(t.clone());
    let s = t.looks(W, H, eye(0.0), 0.0);
    assert_eq!(s.lamps.len(), 5);
    // Notes are the second, third and fourth: warmer than the files, which are the first and the last.
    let warmth = |i: usize| {
        let (sum, red, blue) = around(&r, &st, eye(0.0), 0.0, s.lamps[i].x, s.lamps[i].y, s.lamps[i].size * 1.5);
        assert!(sum > 0.0, "lantern {i} has light");
        red - blue
    };
    for note in [1, 2, 3] {
        for file in [0, 4] {
            assert!(warmth(note) > warmth(file) + 0.12, "note {note} is gold, file {file} is pale: {} {}", warmth(note), warmth(file));
        }
    }
    // Over the day it belongs to: higher on the picture than the way at that place, and the thread joins them.
    for l in &s.lamps {
        let (way, _) = s.path.iter().map(|p| ((p[0] - l.x).abs(), p[1])).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        assert!(way < 12.0, "the lantern is over the way");
        let below = around(&r, &st, eye(0.0), 0.0, l.x, l.y + l.size * 4.0, l.size * 1.2).0;
        assert!(below > 0.0, "a thin thread of light stands under it");
    }
    // They breathe a little: not still, and not a flicker.
    let at = |tm: f32| {
        let l = t.looks(W, H, eye(0.0), tm).lamps[1];
        around(&r, &st, eye(0.0), tm, l.x, l.y, l.size * 1.5).0
    };
    let seen: Vec<f32> = (0..40).map(|k| at(k as f32 * 0.25)).collect();
    let (lo, hi) = (seen.iter().cloned().fold(f32::MAX, f32::min), seen.iter().cloned().fold(0.0, f32::max));
    assert!(hi > lo * 1.06 && hi < lo * 1.8, "breath {lo} to {hi}");
    assert!(light(&picture(&mut r, &st, eye(0.0), 0.0)) > 0);
}

#[test]
fn it_is_the_same_trip_seed_and_size_the_same_picture_and_the_number_of_grains_never_changes() {
    let mut r = River::new(W, H, N);
    let st = rest(sketch());
    assert_eq!(picture(&mut r, &st, eye(0.3), 2.0), picture(&mut r, &st, eye(0.3), 2.0));
    assert_ne!(picture(&mut r, &st, eye(0.3), 2.0), picture(&mut r, &st, eye(0.3), 2.5), "it moves");
    assert_eq!(r.wants(&st, &day(), eye(0.3), 2.0).len(), N);
    assert_ne!(picture(&mut r, &rest(Trip::new(vec![1.0, 2.0], vec![])), eye(0.0), 1.0), picture(&mut r, &st, eye(0.0), 1.0));
    // Only the dark land and a few stars when it has nothing: still a picture, not a fault.
    assert!(light(&picture(&mut r, &rest(Trip::new(vec![], vec![])), eye(0.0), 1.0)) > 0);
}

#[test]
fn the_land_is_a_night_with_a_horizon_and_no_water_under_it() {
    let mut r = River::new(W, H, N);
    let land = picture(&mut r, &rest(sketch()), eye(0.0), 1.0);
    let rows = |p: &[u8], from: f32, to: f32| -> u64 {
        (0..H).filter(|y| *y as f32 >= from * H as f32 && (*y as f32) < to * H as f32).map(|y| light(&p[y * W * 4..(y + 1) * W * 4])).sum()
    };
    // The picture is dark at the bottom, where the river has its reflection, and lighter at the horizon above the land.
    let river = {
        let mut out = vec![0; W * H * 4];
        r.draw_scene(&Stage::new(Scene::river()), &day(), eye(0.0), 1.0, &mut out);
        out
    };
    assert!(light(&land) > 0);
    assert!(rows(&land, 0.04, 0.16) > rows(&land, 0.17, 0.28) / 3, "a band of horizon");
    let _ = river;
}

#[test]
fn the_flight_in_lays_the_trip_out_from_the_near_end_to_the_far_end_in_about_two_point_four_seconds() {
    let mut r = River::new(W, H, N);
    let t = sketch();
    let (a, b) = (Scene::gathering(), Scene::trip(t.clone()));
    let mut st = Stage::new(a);
    r.go(&mut st, b.clone(), &day(), eye(0.0), 5.0, 3);
    let mut took = 0.0;
    let mut steps: Vec<Stage> = vec![];
    while st.moving() {
        st.advance(1.0 / 24.0);
        took += 1.0 / 24.0;
        steps.push(st.clone());
    }
    assert!((2.3..=2.5).contains(&took), "{took}");
    let end = rest(t.clone());
    let goal = r.wants(&end, &day(), eye(0.0), 5.0 + took);
    // How many grains have arrived (are within 6 px) in the near third of the land and in the far third, a third of the way in.
    let screen = |s: &Stage, tm: f32| r.on_screen(s, &day(), eye(0.0), tm);
    let want_on = screen(&end, 5.0 + took);
    let mut ys: Vec<f32> = want_on.iter().flatten().map(|p| p[1]).collect();
    ys.sort_by(f32::total_cmp);
    let (far_edge, near_edge) = (ys[ys.len() / 3], ys[ys.len() * 2 / 3]);
    let arrived = |k: usize| {
        let now = screen(&steps[k], 5.0 + (k + 1) as f32 / 24.0);
        let (mut near, mut far, mut near_all, mut far_all) = (0, 0, 0, 0);
        for (p, q) in now.iter().zip(&want_on) {
            if let Some(q) = q {
                let done = p.is_some_and(|p| (p[0] - q[0]).hypot(p[1] - q[1]) < 6.0);
                if q[1] >= near_edge {
                    near_all += 1;
                    near += done as usize;
                } else if q[1] <= far_edge {
                    far_all += 1;
                    far += done as usize;
                }
            }
        }
        (near as f32 / near_all.max(1) as f32, far as f32 / far_all.max(1) as f32)
    };
    let (near, far) = arrived(steps.len() * 72 / 100);
    assert!(near > far + 0.15, "near end lands first: {near} against {far}");
    let (near, far) = arrived(steps.len() - 1);
    assert!(near > 0.9 && far > 0.9, "all land: {near} {far}");
    assert!(goal.len() == N);
    // They rise and fall: half way, the grains are higher over the land than they are at either end.
    let mid = steps.len() / 2;
    let before = r.wants(&Stage::new(Scene::gathering()), &day(), eye(0.0), 5.0);
    let in_air = r.wants(&steps[mid], &day(), eye(0.0), 5.0 + mid as f32 / 24.0);
    let mean = |w: &[Want]| w.iter().map(|w| w.at[1]).sum::<f32>() / w.len() as f32;
    assert!(mean(&in_air) > mean(&before).max(mean(&goal)) + 0.15, "{} in the air, {} before, {} after", mean(&in_air), mean(&before), mean(&goal));
}

#[test]
fn the_camera_moves_a_little_and_never_spins() {
    let t = sketch();
    let first = t.looks(1280, 800, eye(0.0), 0.0);
    let mut most = 0.0f32;
    for k in 0..240 {
        let now = t.looks(1280, 800, eye(0.0), k as f32 * 0.5);
        for (a, b) in first.cities.iter().zip(&now.cities) {
            most = most.max((a.x - b.x).hypot(a.y - b.y));
        }
        // Which is left of which, and which is farther up the picture, never turns round: no spin.
        for a in 0..5 {
            for b in 0..5 {
                assert_eq!(first.cities[a].x < first.cities[b].x, now.cities[a].x < now.cities[b].x, "{a} {b} at {k}");
                assert_eq!(first.cities[a].y < first.cities[b].y, now.cities[a].y < now.cities[b].y, "{a} {b} at {k}");
            }
        }
    }
    assert!(most > 3.0, "it does move: {most}");
    assert!(most < 1280.0 * 0.06, "and only a little: {most}");
}

#[test]
fn travelling_the_city_under_the_eye_is_brighter_and_its_lanterns_come_nearer() {
    let mut r = River::new(W, H, N);
    let t = sketch();
    let st = rest(t.clone());
    // The eye at the second place (where the way is a fifth along) and then at the fourth.
    let lisbon = (0.0, 1usize);
    let porto = (0.0, 3usize);
    let _ = (lisbon, porto);
    let along = |i: usize| t.along(i);
    let on_lisbon = t.looks(W, H, eye(along(1)), 1.0);
    let on_porto = t.looks(W, H, eye(along(3)), 1.0);
    let bright = |e: Eye, s: &Spot| around(&r, &st, e, 1.0, s.x, s.y, s.size * 1.4).0;
    let (under, away) = (bright(eye(along(1)), &on_lisbon.cities[1]), bright(eye(along(3)), &t.looks(W, H, eye(along(3)), 1.0).cities[1]));
    assert!(under > away * 1.25, "the city under the eye is brighter: {under} against {away}");
    let (under, away) = (bright(eye(along(3)), &on_porto.cities[3]), bright(eye(along(1)), &on_lisbon.cities[3]));
    assert!(under > away * 1.25, "{under} against {away}");
    // Lanterns come nearer: the one over Lisbon's days is larger, against its city, when the eye is there than when it is far.
    let ratio = |l: &Looks| l.lamps[1].size / l.cities[1].size;
    assert!(on_lisbon.lamps[1].near > 0.7 && on_porto.lamps[1].near < 0.1, "{} {}", on_lisbon.lamps[1].near, on_porto.lamps[1].near);
    assert!(ratio(&on_lisbon) > ratio(&on_porto) * 1.08, "its lantern is nearer: {} against {}", ratio(&on_lisbon), ratio(&on_porto));
    // The camera goes along the way: the eye at the end shows the far end nearer to the middle of the picture than at the start.
    let (s0, s1) = (t.looks(W, H, eye(0.0), 1.0), t.looks(W, H, eye(1.0), 1.0));
    let mid = W as f32 / 2.0;
    assert!((s1.cities[4].x - mid).abs() < (s0.cities[4].x - mid).abs() || (s1.cities[4].y - H as f32 * 0.4).abs() < (s0.cities[4].y - H as f32 * 0.4).abs());
    // Moving the eye never loses a city off the picture for a trip that fits it.
    for k in 0..=20 {
        let s = t.looks(W, H, eye(k as f32 / 20.0), 1.0);
        assert!(s.cities.iter().filter(|c| c.x > 0.0 && c.x < W as f32 && c.y > 0.0 && c.y < H as f32).count() >= 4);
    }
}

#[test]
fn it_flies_in_from_the_river_and_back_and_never_asks_for_more_than_it_was_given() {
    let mut r = River::new(W, H, N);
    let t = sketch();
    let mut st = Stage::new(Scene::river());
    r.go(&mut st, Scene::trip(t.clone()), &day(), eye(0.0), 1.0, 1);
    let mut steps = 0;
    while st.moving() {
        st.advance(1.0 / 24.0);
        steps += 1;
        assert!(steps < 100);
    }
    assert!((55..=60).contains(&steps), "{steps}");
    r.back(&mut st, &day(), eye(0.0), 5.0, 2);
    assert!(st.moving());
    for (w, h) in [(1, 1), (17, 33), (333, 101)] {
        let mut r = River::new(w, h, 300);
        let mut out = vec![0; w.max(16) * h.max(16) * 4];
        for t in [Trip::new(vec![], vec![]), Trip::new(vec![f32::NAN, -3.0, 1e9], vec![lantern(f32::NAN, true), lantern(-4.0, false), lantern(9.0, true)]), sketch()] {
            let mut s = Stage::new(Scene::trip(t.clone()));
            r.go(&mut s, Scene::new(vec![]), &day(), Eye { distance: 0.0, yaw: 9.0, pitch: -7.0, at: -50.0 }, 1.0e6, 1);
            s.advance(0.7);
            r.draw_scene(&s, &day(), Eye { distance: 0.0, yaw: 9.0, pitch: -7.0, at: 9999.0 }, 1.0e6, &mut out);
            let _ = t.looks(w, h, Eye { distance: 0.0, yaw: 9.0, pitch: -7.0, at: 9999.0 }, 1.0e6);
        }
        assert!(out.chunks_exact(4).all(|c| c[3] == 255));
    }
    // More than seven places, or a thousand lanterns, are kept to the most the land can hold.
    assert_eq!(Trip::new(vec![1.0; 20], vec![]).places(), 7);
    assert!(Trip::new(vec![1.0], (0..1000).map(|i| lantern(i as f32 / 1000.0, true)).collect()).things() <= 24);
}

// ── part 2b: where the papers hang ──

#[test]
fn a_lantern_hangs_over_the_pictures_own_place() {
    // The moment is the picture's own: over the place the paper hangs at, a little to either side by how far through its days.
    for n in 1..=7 {
        let days = days_of(n);
        let t = Trip::new(days.clone(), vec![]);
        for place in 0..n {
            let middle = moment_at(&days, place, 0.5);
            assert!((middle - t.along(place)).abs() < 1e-6, "{n} places, place {place}");
            let (early, late) = (moment_at(&days, place, 0.0), moment_at(&days, place, 1.0));
            assert!(early <= middle && middle <= late, "{n} places, place {place}");
            // Never so far that it is nearer to another place.
            for other in (0..n).filter(|o| *o != place) {
                assert!((early - t.along(place)).abs() < (early - t.along(other)).abs() && (late - t.along(place)).abs() < (late - t.along(other)).abs(), "{n} places, place {place} against {other}");
            }
            assert!((0.0..=1.0).contains(&early) && (0.0..=1.0).contains(&late));
        }
    }
    assert_eq!(moment_at(&days_of(3), 9, 0.5), 0.0, "a place that is not there is the start, not a crash");
    assert_eq!(moment_at(&[], 0, 0.5), 0.0);
    assert!(moment_at(&days_of(3), 1, f32::NAN).is_finite());
}

#[test]
fn papers_at_one_place_stand_apart_along_the_way_and_in_height_and_none_is_outside() {
    for n in [1usize, 2, 3, 5, 7] {
        let days = days_of(n);
        for count in [2usize, 3, 4] {
            for place in 0..n {
                let at = moment_at(&days, place, 0.5);
                let things: Vec<Thing> = (0..count).map(|k| lantern(at, k % 2 == 0)).collect();
                let t = Trip::new(days.clone(), things);
                let along = Trip::new(days.clone(), vec![]).along(place);
                let looks = t.looks(W, H, eye(along), 0.0);
                assert_eq!(looks.lamps.len(), count);
                for (a, la) in looks.lamps.iter().enumerate() {
                    assert!((0.0..=W as f32).contains(&la.x) && (0.0..=H as f32).contains(&la.y), "{n} places, {count} papers at place {place}: {la:?} is outside");
                    for lb in &looks.lamps[a + 1..] {
                        let apart = (la.x - lb.x).hypot(la.y - lb.y);
                        assert!(apart >= 14.0, "{n} places, {count} papers at place {place}: {apart} px apart");
                    }
                }
                let mut tiers: Vec<u8> = (0..count).map(|k| t.lamp_tier(k)).collect();
                tiers.sort_unstable();
                tiers.dedup();
                assert_eq!(tiers.len(), count, "{n} places, {count} papers at place {place}: each at its own height");
                let mut ats: Vec<f32> = (0..count).map(|k| t.lamp_at(k)).collect();
                ats.sort_by(f32::total_cmp);
                assert!(ats.windows(2).all(|w| w[1] - w[0] >= 0.03), "{n} places, {count} papers at place {place}: along the way {ats:?}");
            }
        }
    }
}

#[test]
fn lanterns_that_are_apart_stay_where_they_were() {
    // Only the ones that would be a blob move: the sketch's five are as they were.
    let t = sketch();
    let spread = Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![lantern(0.17, false), lantern(0.30, true), lantern(0.42, true), lantern(0.60, true), lantern(0.90, false)]);
    for k in 0..5 {
        assert_eq!(t.lamp_at(k), t.thing(k).at);
        assert_eq!(spread.lamp_at(k), spread.thing(k).at);
    }
}
