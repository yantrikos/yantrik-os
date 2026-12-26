//! The light can change shape (#1985, part 1): every rule, without a window. The trips here are made up, in this file only.
use yantrik_river::*;

const W: usize = 320;
const H: usize = 200;
const N: usize = 6_000;

fn day() -> Day {
    let mut flow = [0.1f32; 96];
    for (q, f) in flow.iter_mut().enumerate() {
        *f += 0.8 * (-((q as f32 / 4.0 - 10.5) / 1.5).powi(2)).exp();
    }
    let m = |h: f32, kind, waits| Moment { at: h * 60.0, kind, waits };
    Day { now: 900.0, flow, moments: vec![m(10.0, Kind::Meeting, false), m(13.8, Kind::Promise, true)] }
}

fn eye() -> Eye {
    Eye::on(900.0)
}

fn trip() -> Scene {
    Scene::trip(Trip::new(vec![1.0, 4.0, 2.0, 1.0], vec![Thing { at: 0.2, note: true }, Thing { at: 0.7, note: false }]))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    vec![("river", Scene::river()), ("gathering", Scene::gathering()), ("trip", trip()), ("edges", Scene::edges())]
}

fn picture(r: &mut River, s: &Stage, t: f32) -> Vec<u8> {
    let mut out = vec![0; W * H * 4];
    r.draw_scene(s, &day(), eye(), t, &mut out);
    out
}

fn light(p: &[u8]) -> u64 {
    p.chunks_exact(4).map(|c| c[0] as u64 + c[1] as u64 + c[2] as u64).sum()
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
}

fn spread(a: &[Want], b: &[Want]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (0..3).map(|i| (a.at[i] - b.at[i]).abs()).fold(0.0, f32::max)).fold(0.0, f32::max)
}

/// A flight from `a` to `b`, stepped at 24 a second, calling `each` with the stage after every step.
fn fly(r: &mut River, a: &Scene, b: &Scene, seed: u32, mut each: impl FnMut(&River, &Stage, f32)) -> Stage {
    let mut s = Stage::new(a.clone());
    r.go(&mut s, b.clone(), &day(), eye(), 5.0, seed);
    let mut t = 5.0;
    let mut steps = 0;
    while s.moving() {
        s.advance(1.0 / 24.0);
        t += 1.0 / 24.0;
        steps += 1;
        each(r, &s, t);
    }
    assert!(a == b || steps >= 38, "a flight of {steps} steps");
    s
}

#[test]
fn the_river_drawn_through_a_form_is_today_s_picture() {
    let d = day();
    let mut r = River::new(W, H, 12_000);
    let mut today = vec![0; W * H * 4];
    let mut through = vec![0; W * H * 4];
    let stage = Stage::new(Scene::river());
    for (at, dist, t) in [(900.0f32, 4.6f32, 4.0f32), (660.0, 4.6, 5.0), (828.0, 3.4, 6.0)] {
        let eye = Eye { distance: dist, ..Eye::on(at) };
        r.draw(&d, eye, t, &mut today);
        r.draw_scene(&stage, &d, eye, t, &mut through);
        assert_eq!(today, through);
    }
}

#[test]
fn a_flight_starts_as_the_river_and_ends_as_the_scene() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::river());
    r.go(&mut s, trip(), &day(), eye(), 5.0, 1);
    let first = picture(&mut r, &s, 5.0);
    assert_eq!(first, picture(&mut r, &Stage::new(Scene::river()), 5.0), "no step taken: still the river");
    let end = fly(&mut r, &Scene::river(), &trip(), 1, |_, _, _| {});
    assert!(!end.moving());
    assert_eq!(end.progress(), 1.0);
    let rest = Stage::new(trip());
    let t = 5.0 + 3.0;
    let at_rest = picture(&mut r, &rest, t);
    let landed = picture(&mut r, &end, t);
    assert_eq!(at_rest, landed, "settled is exactly the scene at rest");
    assert_ne!(at_rest, first);
    assert!(light(&at_rest) > 0);
}

#[test]
fn it_takes_between_one_point_six_and_two_point_four_seconds() {
    let mut r = River::new(W, H, 500);
    for (_, a) in scenes() {
        for (_, b) in scenes() {
            let mut s = Stage::new(a.clone());
            r.go(&mut s, b.clone(), &day(), eye(), 5.0, 3);
            if !s.moving() {
                continue;
            }
            let mut n = 0.0;
            while s.moving() {
                s.advance(0.01);
                n += 0.01;
            }
            assert!((1.59..=2.41).contains(&n), "{n}");
        }
    }
}

#[test]
fn the_number_of_grains_never_changes_and_none_is_lost() {
    let mut r = River::new(W, H, N);
    for (na, a) in scenes() {
        for (nb, b) in scenes() {
            fly(&mut r, &a, &b, 7, |r, s, t| {
                let w = r.wants(s, &day(), eye(), t);
                assert_eq!(w.len(), N, "{na} to {nb}");
                assert!(w.iter().all(|w| w.at.iter().chain(&w.colour).all(|v| v.is_finite()) && w.light.is_finite() && w.light >= 0.0), "{na} to {nb}");
            });
        }
    }
}

#[test]
fn no_grain_moves_more_than_a_tenth_of_the_picture_between_two_pictures() {
    let mut r = River::new(W, H, N);
    let limit = W as f32 / 10.0;
    let mut checked = 0;
    for (na, a) in scenes() {
        for (nb, b) in scenes() {
            let mut frames = vec![r.on_screen(&Stage::new(a.clone()), &day(), eye(), 5.0)];
            let mut t_end = 5.0;
            fly(&mut r, &a, &b, 11, |r, s, t| {
                frames.push(r.on_screen(s, &day(), eye(), t));
                t_end = t;
            });
            // A grain that comes in from beyond the edge of the picture is in sight only for the end of its way: the
            // rule is for the grains that are in the picture where they leave and where they settle.
            let last = r.on_screen(&Stage::new(b.clone()), &day(), eye(), t_end);
            for i in 0..N {
                if frames[0][i].is_none() || last[i].is_none() {
                    continue;
                }
                for pair in frames.windows(2) {
                    // A grain that comes round to the start of its way is dark at both ends: it is not seen to move.
                    if let (Some(x), Some(y)) = (pair[0][i], pair[1][i]) {
                        if x[2] < 0.01 || y[2] < 0.01 {
                            continue;
                        }
                        let d = ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2)).sqrt();
                        assert!(d <= limit, "{na} to {nb}: grain {i} moved {d} px");
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(checked > 100_000, "{checked} steps were looked at");
}

#[test]
fn turned_back_in_the_middle_it_ends_where_it_began_and_does_not_jump() {
    let mut r = River::new(W, H, N);
    for cut in [0.1f32, 0.5, 0.9] {
        let mut s = Stage::new(Scene::river());
        r.go(&mut s, trip(), &day(), eye(), 5.0, 2);
        let mut t = 5.0;
        assert!(s.moving(), "the flight began");
        while s.progress() < cut {
            s.advance(1.0 / 24.0);
            t += 1.0 / 24.0;
        }
        let before = r.wants(&s, &day(), eye(), t);
        r.back(&mut s, &day(), eye(), t, 9);
        let after = r.wants(&s, &day(), eye(), t);
        assert_eq!(before.len(), after.len());
        assert!(spread(&before, &after) < 1e-4, "turning back moves nothing at that instant");
        while s.moving() {
            s.advance(1.0 / 24.0);
            t += 1.0 / 24.0;
        }
        assert_eq!(picture(&mut r, &s, t), picture(&mut r, &Stage::new(Scene::river()), t), "home is the river, at the same hour");
    }
}

#[test]
fn a_new_goal_in_the_middle_starts_from_where_the_grains_are() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::river());
    r.go(&mut s, Scene::gathering(), &day(), eye(), 5.0, 2);
    let mut t = 5.0;
    for _ in 0..20 {
        s.advance(1.0 / 24.0);
        t += 1.0 / 24.0;
    }
    assert!(s.moving());
    let before = r.wants(&s, &day(), eye(), t);
    r.go(&mut s, trip(), &day(), eye(), t, 4);
    assert!(spread(&before, &r.wants(&s, &day(), eye(), t)) < 1e-4);
    while s.moving() {
        s.advance(1.0 / 24.0);
        t += 1.0 / 24.0;
    }
    assert_eq!(picture(&mut r, &s, t), picture(&mut r, &Stage::new(trip()), t));
}

#[test]
fn gathering_can_last_as_long_as_it_must_and_go_to_any_scene_from_any_moment() {
    let mut r = River::new(W, H, N);
    let g = fly(&mut r, &Scene::river(), &Scene::gathering(), 5, |_, _, _| {});
    assert!(!g.moving());
    // Ten minutes later it is still the same, turning slowly, and still a picture.
    let (a, b) = (picture(&mut r, &g, 10.0), picture(&mut r, &g, 610.0));
    assert!(light(&a) > 0 && light(&b) > 0);
    assert_ne!(a, picture(&mut r, &g, 10.4), "it turns");
    // From the middle of it, any scene, even while it is still gathering.
    for (_, to) in scenes() {
        let mut s = g.clone();
        s.advance(5.0);
        let mut t = 615.0;
        r.go(&mut s, trip(), &day(), eye(), t, 1);
        s.advance(0.4);
        t += 0.4;
        r.go(&mut s, to.clone(), &day(), eye(), t, 2);
        while s.moving() {
            s.advance(1.0 / 24.0);
            t += 1.0 / 24.0;
        }
        assert_eq!(picture(&mut r, &s, t), picture(&mut r, &Stage::new(to), t));
    }
}

#[test]
fn reduce_motion_is_one_cross_fade_of_two_hundred_milliseconds_and_no_flight() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::river());
    s.set_reduce_motion(true);
    r.go(&mut s, trip(), &day(), eye(), 5.0, 1);
    let mut n = 0.0;
    let (a, b) = (Stage::new(Scene::river()), Stage::new(trip()));
    while s.moving() {
        s.advance(0.01);
        n += 0.01;
        if !s.moving() {
            break;
        }
        let t = 5.0 + n;
        let (wa, wb) = (r.wants(&a, &day(), eye(), t), r.wants(&b, &day(), eye(), t));
        // The few grains that come round to the start of the river in these 200 ms run on instead, far out of sight.
        let mut moved = 0;
        for (i, layer) in r.layers(&s, &day(), eye(), t).iter().enumerate() {
            let [from, to] = layer;
            if let Some(f) = from {
                moved += !close(f.at, wa[i].at) as usize;
            }
            if let Some(t) = to {
                moved += !close(t.at, wb[i].at) as usize;
            }
        }
        assert!(moved * 100 < N, "the old light stays and the new is already where it will be: {moved} differ");
    }
    assert!((0.19..=0.21).contains(&n), "{n}");
    let mid = {
        let mut s = Stage::new(Scene::river());
        s.set_reduce_motion(true);
        r.go(&mut s, trip(), &day(), eye(), 5.0, 1);
        s.advance(0.1);
        picture(&mut r, &s, 5.0)
    };
    let (la, lb, lm) = (light(&picture(&mut r, &a, 5.0)), light(&picture(&mut r, &b, 5.0)), light(&mid));
    assert!(lm > la.min(lb) / 2, "a blend of the two, not a gap: {la} {lb} {lm}");
    assert_ne!(mid, picture(&mut r, &a, 5.0));
    assert_ne!(mid, picture(&mut r, &b, 5.0));
}

#[test]
fn the_same_seed_gives_the_same_picture_and_another_seed_the_same_ends() {
    let mut r = River::new(W, H, N);
    let at = |r: &mut River, seed: u32, steps: usize| {
        let mut s = Stage::new(Scene::river());
        r.go(&mut s, trip(), &day(), eye(), 5.0, seed);
        for _ in 0..steps {
            s.advance(1.0 / 24.0);
        }
        picture(r, &s, 6.0)
    };
    assert_eq!(at(&mut r, 3, 20), at(&mut r, 3, 20));
    assert_ne!(at(&mut r, 3, 20), at(&mut r, 4, 20), "the flight differs in the middle");
    assert_eq!(at(&mut r, 3, 100), at(&mut r, 4, 100), "and not at the end");
}

#[test]
fn odd_sizes_scenes_and_times_draw_without_a_fault() {
    for (w, h) in [(1, 1), (17, 33), (333, 101)] {
        let mut r = River::new(w, h, 300);
        let mut out = vec![0; r.size().0 * r.size().1 * 4];
        for (_, a) in scenes() {
            let mut s = Stage::new(a);
            r.go(&mut s, Scene::new(vec![]), &day(), Eye { distance: 0.0, yaw: 9.0, pitch: -7.0, at: -50.0 }, 1.0e6, 1);
            s.advance(0.7);
            r.draw_scene(&s, &day(), Eye { distance: 0.0, yaw: 9.0, pitch: -7.0, at: 9999.0 }, 1.0e6, &mut out);
        }
        assert!(out.chunks_exact(4).all(|c| c[3] == 255));
    }
}

// ── #1985 part 2 of "say it from anywhere": the way in is one movement ──

/// Where the grains of `scene` are on a picture, those that are in sight: (x, y).
fn seen(r: &River, scene: &Scene) -> Vec<(f32, f32)> {
    r.on_screen(&Stage::new(scene.clone()), &day(), eye(), 5.0).into_iter().flatten().map(|p| (p[0], p[1])).collect()
}

#[test]
fn at_the_edges_the_grains_are_by_the_windows_edges_and_none_is_in_the_middle() {
    let r = River::new(W, H, N);
    let on = seen(&r, &Scene::edges());
    assert!(on.len() > N * 6 / 10, "most of the light is in sight ({} of {N})", on.len());
    let (w, h) = (W as f32, H as f32);
    for (x, y) in &on {
        let from_edge = x.min(w - x).min(y.min(h - y));
        assert!(from_edge <= h * 0.12, "a grain at ({x}, {y}) is {from_edge} px from the nearest edge");
    }
    // Every side has some: it comes in from all round.
    for (name, near) in [("left", on.iter().filter(|p| p.0 < w * 0.1).count()), ("right", on.iter().filter(|p| p.0 > w * 0.9).count()), ("top", on.iter().filter(|p| p.1 < h * 0.1).count()), ("bottom", on.iter().filter(|p| p.1 > h * 0.9).count())] {
        assert!(near > 100, "{name}: {near}");
    }
}

#[test]
fn the_edges_are_a_scene_of_their_own_and_not_the_river_or_a_gathering() {
    let e = Scene::edges();
    assert!(e.is_edges() && !e.is_river() && !e.is_gathering() && e.land() == 0.0);
    assert!(!Scene::river().is_edges() && !Scene::gathering().is_edges());
}

#[test]
fn a_window_opened_for_a_trip_is_the_trip_in_one_movement_of_one_point_six_seconds() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::edges());
    assert!(s.arriving() && !s.moving());
    r.go(&mut s, trip(), &day(), eye(), 5.0, 4);
    let mut seconds = 0.0;
    while s.moving() {
        s.advance(0.01);
        seconds += 0.01;
    }
    assert!((1.59..=1.62).contains(&seconds), "{seconds}");
    assert!(!s.arriving(), "it has arrived");
}

#[test]
fn if_the_answer_is_late_the_grains_gather_and_the_trip_still_comes_in_one_point_six_from_the_answer() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::edges());
    r.go(&mut s, Scene::gathering(), &day(), eye(), 5.0, 5);
    let mut t = 5.0;
    for _ in 0..12 {
        s.advance(1.0 / 24.0);
        t += 1.0 / 24.0;
    }
    assert!(s.moving() && s.arriving(), "still on its way in");
    let before = r.wants(&s, &day(), eye(), t);
    r.go(&mut s, trip(), &day(), eye(), t, 6);
    assert!(spread(&before, &r.wants(&s, &day(), eye(), t)) < 1e-4, "the answer moves nothing at that instant");
    let mut seconds = 0.0;
    while s.moving() {
        s.advance(0.01);
        seconds += 0.01;
    }
    assert!((1.59..=1.62).contains(&seconds), "{seconds}");
}

#[test]
fn the_river_is_the_river_after_a_trip_that_came_in_from_the_edges_too() {
    let mut r = River::new(W, H, N);
    let mut s = Stage::new(Scene::edges());
    r.go(&mut s, trip(), &day(), eye(), 5.0, 7);
    let mut t = 5.0;
    while s.moving() {
        s.advance(1.0 / 24.0);
        t += 1.0 / 24.0;
    }
    r.back(&mut s, &day(), eye(), t, 8);
    let mut seconds = 0.0;
    while s.moving() {
        s.advance(0.01);
        seconds += 0.01;
    }
    // Back from a trip is the trip's own way (2.4 s): the quick way in is only for the way in.
    assert!((2.3..=2.5).contains(&seconds), "{seconds}");
    assert!(!s.arriving());
}
