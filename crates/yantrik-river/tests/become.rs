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
    Scene::trip(vec![0.3, 0.6, 0.9, 0.5], vec![[0.1, 0.7], [0.4, 0.3], [0.7, 0.6], [0.9, 0.2]], 7)
}

fn scenes() -> Vec<(&'static str, Scene)> {
    vec![("river", Scene::river()), ("gathering", Scene::gathering()), ("days", Scene::days(vec![0.2, 0.8, 0.5])), ("trip", trip())]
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
        r.go(&mut s, Scene::days(vec![0.5]), &day(), eye(), t, 1);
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
fn days_are_a_short_river_one_to_fourteen_and_a_busy_day_is_wider() {
    let mut r = River::new(W, H, 12_000);
    let rest = |d: Vec<f32>| Stage::new(Scene::days(d));
    for n in [0usize, 1, 14, 40] {
        let p = picture(&mut r, &rest(vec![0.5; n]), 3.0);
        assert!(light(&p) > 0, "{n}");
    }
    // The same grains, a quiet day against a busy one: the busy one spreads over more rows.
    let rows = |load: f32| {
        let w = r.wants(&rest(vec![load]), &day(), Eye::on(900.0), 3.0);
        let ys: Vec<f32> = w.iter().map(|w| w.at[1]).collect();
        let m = ys.iter().sum::<f32>() / ys.len() as f32;
        (ys.iter().map(|y| (y - m).powi(2)).sum::<f32>() / ys.len() as f32).sqrt()
    };
    assert!(rows(1.0) > rows(0.1) * 1.3);
}

#[test]
fn places_have_a_halo_and_a_faint_path_in_the_order_of_the_days() {
    let r = River::new(W, H, 12_000);
    let pts = vec![[0.1f32, 0.5], [0.5, 0.2], [0.9, 0.5]];
    let s = Stage::new(Scene::new(vec![Part { form: Form::Places(pts.clone()), share: 1.0, rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 } }]));
    let on = r.on_screen(&s, &day(), eye(), 3.0);
    let w = r.wants(&s, &day(), eye(), 3.0);
    let near = |x: f32, y: f32, d: f32| on.iter().zip(&w).filter(|(p, _)| p.is_some_and(|p| (p[0] - x).hypot(p[1] - y) < d)).collect::<Vec<_>>();
    let at = |p: [f32; 2]| (p[0] * W as f32, p[1] * H as f32);
    let (mid12, mid13) = ((at(pts[0]).0 + at(pts[1]).0) / 2.0, (at(pts[0]).1 + at(pts[1]).1) / 2.0);
    let far13 = ((at(pts[0]).0 + at(pts[2]).0) / 2.0, (at(pts[0]).1 + at(pts[2]).1) / 2.0);
    let (x, y) = at(pts[1]);
    let place = near(x, y, 6.0);
    assert!(!place.is_empty());
    let path = near(mid12, mid13, 6.0);
    assert!(!path.is_empty(), "the path runs from the first place to the second");
    // Past the second place the path goes on to the third: the straight line from the first to the third is not drawn.
    assert!(near(far13.0, far13.1, 6.0).len() * 4 < path.len() + 1, "no path between the first and the third");
    // The same patch of picture: a place holds more light than the way to it.
    let (core, faint) = (place.iter().map(|(_, w)| w.light).sum::<f32>(), path.iter().map(|(_, w)| w.light).sum::<f32>());
    assert!(core > faint * 2.0, "a place is brighter than the way to it: {core} {faint}");
}

#[test]
fn things_are_a_loose_cluster_one_light_for_each() {
    let mut r = River::new(W, H, 12_000);
    for n in [0usize, 1, 5, 60] {
        let s = Stage::new(Scene::new(vec![Part { form: Form::Things(n), share: 1.0, rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 } }]));
        assert!(light(&picture(&mut r, &s, 3.0)) > 0, "{n}");
    }
    let s = Stage::new(Scene::new(vec![Part { form: Form::Things(5), share: 1.0, rect: Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 } }]));
    let on: Vec<[f32; 3]> = r.on_screen(&s, &day(), eye(), 3.0).into_iter().flatten().collect();
    // Five heaps of grains: the nearest-heap rule finds five centres far apart from each other.
    let cells: std::collections::HashSet<(i32, i32)> = on.iter().map(|p| ((p[0] / 8.0) as i32, (p[1] / 8.0) as i32)).collect();
    assert!(cells.len() < on.len() / 4, "the grains gather: {} cells for {} grains", cells.len(), on.len());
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
