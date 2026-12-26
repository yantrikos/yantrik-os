use super::*;

const W: f32 = 1280.0;
const H: f32 = 800.0;

/// A word as a picture: a ring-shaped "letter" at the left and another at the right, 400 by 120 pixels of cover, 2560
/// pixels to the width of the picture.
fn cover_data() -> (usize, usize, Vec<u8>) {
    let (w, h) = (400usize, 120usize);
    let mut d = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let ring = |cx: f32| {
                let r = ((x as f32 - cx).powi(2) + (y as f32 - 60.0).powi(2)).sqrt();
                (40.0..52.0).contains(&r)
            };
            if ring(70.0) || ring(330.0) {
                d[y * w + x] = 255;
            }
        }
    }
    (w, h, d)
}

fn written() -> Written {
    let (w, h, data) = cover_data();
    Written::new(&Cover { w, h, data: &data, per_width: 2560.0 }, 7).expect("there is ink")
}

fn spots(w: &Written, t: f32) -> Vec<Spot> {
    (0..w.len()).map(|i| w.spot(i, W, H, t)).collect()
}

/// The farthest a grain that is on the picture in both has moved (one that runs off the edge to come round again is not seen).
fn far(a: &[Spot], b: &[Spot]) -> f32 {
    let on = |p: &Spot| p.x > -10.0 && p.x < W + 10.0 && p.shown > 0.5;
    a.iter().zip(b).filter(|(p, q)| on(p) && on(q)).map(|(p, q)| ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt()).fold(0.0, f32::max)
}

#[test]
fn no_ink_is_no_word_and_the_same_seed_is_the_same_grains() {
    let blank = vec![0u8; 100 * 40];
    assert_eq!(Written::new(&Cover { w: 100, h: 40, data: &blank, per_width: 2560.0 }, 1), None);
    assert_eq!(Written::new(&Cover { w: 0, h: 0, data: &[], per_width: 2560.0 }, 1), None);
    let (a, b) = (written(), written());
    assert_eq!(a, b);
    let (w, h, data) = cover_data();
    let other = Written::new(&Cover { w, h, data: &data, per_width: 2560.0 }, 8).unwrap();
    assert_ne!(a, other);
}

#[test]
fn most_grains_stand_on_the_edge_of_the_letters_and_only_a_little_dust_off_them() {
    let w = written().with_share(1.0);
    let (cw, ch) = (400.0 / 2560.0 * W, 120.0 / 2560.0 * W);
    let (cx, cy) = (W / 2.0, H * 0.37);
    let (mut edge, mut dust) = (0, 0);
    for i in 0..w.len() {
        let s = w.spot(i, W, H, 0.0);
        // The few grains of dust stand a little off the letters: within 10 pixels of the box.
        assert!(s.x >= cx - cw / 2.0 - 10.0 && s.x <= cx + cw / 2.0 + 10.0 && s.y >= cy - ch / 2.0 - 10.0 && s.y <= cy + ch / 2.0 + 10.0, "{i}: {} {}", s.x, s.y);
        // The rings are 40 to 52 cover pixels from their centre: the edges are at 40 and 52, in picture pixels half of that.
        let k = 400.0 / 2560.0 * W / 400.0;
        let r1 = ((s.x - (cx - cw / 2.0 + 70.0 * k)).powi(2) + (s.y - cy).powi(2)).sqrt() / k;
        let r2 = ((s.x - (cx - cw / 2.0 + 330.0 * k)).powi(2) + (s.y - cy).powi(2)).sqrt() / k;
        let on = |r: f32| (34.0..58.0).contains(&r);
        if !(on(r1) || on(r2)) {
            dust += 1;
            assert!((14.0..80.0).contains(&r1) || (14.0..80.0).contains(&r2), "grain {i} is far from any letter ({r1}, {r2})");
            continue;
        }
        if [r1, r2].iter().any(|r| (r - 40.0).abs() < 4.0 || (r - 52.0).abs() < 4.0) {
            edge += 1;
        }
    }
    assert!(dust as f32 <= 0.05 * w.len() as f32 && dust > 0, "{dust} grains of dust");
    assert!(edge as f32 > 0.7 * w.len() as f32, "{edge} of {} on the edge", w.len());
}

#[test]
fn the_turn_of_a_grain_follows_the_way_of_the_hand_left_to_right() {
    let w = written().with_share(1.0);
    let mut left = vec![];
    let mut right = vec![];
    for i in 0..w.len() {
        let s = w.spot(i, W, H, 0.0);
        (if s.x < W / 2.0 { &mut left } else { &mut right }).push(w.turn(i));
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    assert!(mean(&right) - mean(&left) > 0.4, "{} {}", mean(&left), mean(&right));
    assert!((0..w.len()).all(|i| (0.0..1.0).contains(&w.turn(i))));
    // A front and a tail: the turns are spread, not one step.
    let l = w.len();
    let mut some: Vec<f32> = (0..l).filter(|&i| w.spot(i, W, H, 0.0).x < W / 2.0).map(|i| w.turn(i)).collect();
    some.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert!(some[some.len() * 9 / 10] - some[some.len() / 10] > 0.05);
}

#[test]
fn at_nothing_only_the_band_and_at_the_end_every_grain_rests_and_nothing_moves() {
    let w = written();
    assert!(spots(&w.with_share(0.0), 3.0).iter().all(|s| s.settled == 0.0 && s.fresh == 0.0));
    let end = w.with_share(1.0);
    let (a, b) = (spots(&end, 3.0), spots(&end, 9.0));
    assert!(a.iter().all(|s| s.settled == 1.0 && s.fresh == 0.0), "everything at rest and nothing warm");
    assert_eq!(a, b, "nothing moves at 100 %");
}

#[test]
fn the_letters_come_up_from_left_to_right_as_far_as_the_share() {
    let w = written();
    let at = |share: f32| -> (f32, f32) {
        let s = spots(&w.with_share(share), 5.0);
        let (mut l, mut r) = (vec![], vec![]);
        let end = spots(&w.with_share(1.0), 5.0);
        for (p, e) in s.iter().zip(&end) {
            (if e.x < W / 2.0 { &mut l } else { &mut r }).push(p.settled);
        }
        (l.iter().sum::<f32>() / l.len() as f32, r.iter().sum::<f32>() / r.len() as f32)
    };
    let (l, r) = at(0.38);
    assert!(l > 0.5 && r < 0.05, "at 38 % the left stands ({l}) and the right is still dust ({r})");
    let (l, r) = at(0.74);
    assert!(l > 0.99 && r > 0.1 && r < 0.9, "{l} {r}");
    // Never ahead of the install: a share of 10 % cannot have more than that written.
    let done = spots(&w.with_share(0.10), 5.0).iter().filter(|s| s.settled > 0.999).count() as f32 / w.len() as f32;
    assert!(done <= 0.10, "{done}");
}

#[test]
fn going_from_one_share_to_a_later_one_never_jumps() {
    let w = written();
    for (a, eps, bound) in [(0.0, 0.002, 90.0), (0.2, 0.002, 90.0), (0.5, 0.002, 90.0), (0.9, 0.002, 90.0), (0.995, 0.005, 450.0), (0.2, 0.0002, 9.0), (0.5, 0.0002, 9.0)] {
        let d = far(&spots(&w.with_share(a), 4.0), &spots(&w.with_share(a + eps), 4.0));
        assert!(d <= bound, "share {a} to {}: a grain jumped {d} px", a + eps);
    }
    // And from the last of the front to the end.
    let d = far(&spots(&w.with_share(0.9999), 4.0), &spots(&w.with_share(1.0), 4.0));
    assert!(d < 12.0, "the last step to 100 % jumped {d} px");
}

#[test]
fn a_share_that_stands_still_leaves_the_letters_still_and_the_band_moving() {
    let w = written().with_share(0.5);
    let (a, b) = (spots(&w, 10.0), spots(&w, 10.5));
    let (mut rest, mut band, mut band_moved) = (0, 0, 0);
    for (p, q) in a.iter().zip(&b) {
        if p.settled == 1.0 && q.settled == 1.0 {
            rest += 1;
            assert_eq!((p.x, p.y), (q.x, q.y), "a settled grain does not move");
        }
        if p.settled == 0.0 {
            band += 1;
            if (p.x - q.x).abs() + (p.y - q.y).abs() > 1.0 {
                band_moved += 1;
            }
        }
    }
    assert!(rest > 100 && band > 100);
    assert!(band_moved as f32 > 0.9 * band as f32, "{band_moved} of {band}");
}

#[test]
fn time_alone_never_makes_a_grain_jump() {
    let w = written().with_share(0.4);
    let d = far(&spots(&w, 20.0), &spots(&w, 20.0 + 1.0 / 12.0));
    assert!(d < 40.0, "a twelfth of a second moved a grain {d} px");
}

#[test]
fn a_smaller_share_than_before_is_ignored_and_nonsense_too() {
    let mut s = Writing::new(written());
    s.set_share(0.5);
    s.set_share(0.3);
    assert_eq!(s.share(), 0.5);
    s.set_share(f32::NAN);
    assert_eq!(s.share(), 0.5);
    s.set_share(7.0);
    assert_eq!(s.share(), 1.0);
    s.set_share(-1.0);
    assert_eq!(s.share(), 1.0);
    assert_eq!(s.written().share(), 1.0);
}

#[test]
fn back_to_dust_in_one_point_two_seconds_from_any_share() {
    for share in [0.1, 0.5, 1.0] {
        let mut s = Writing::new(written());
        s.set_share(share);
        s.fail();
        let before = spots(s.written(), 5.0);
        let mut last = before.iter().map(|p| p.settled).sum::<f32>();
        let mut prev = before;
        for _ in 0..12 {
            s.advance(0.1);
            let now = spots(s.written(), 5.0);
            let sum = now.iter().map(|p| p.settled).sum::<f32>();
            assert!(sum <= last + 1e-3, "the light only goes back");
            assert!(far(&prev, &now) < 220.0, "no jump on the way back");
            last = sum;
            prev = now;
        }
        assert!(prev.iter().all(|p| p.settled == 0.0 && p.fresh == 0.0), "from {share}: all dust after 1.2 s");
        // And a share handed in during the error is not taken until it is started again.
        s.set_share(0.9);
        assert_eq!(s.written().share(), share, "the share it failed at stays");
        s.restart();
        s.set_share(0.2);
        assert_eq!(s.share(), 0.2);
    }
}

#[test]
fn reduce_motion_fades_the_letters_in_from_left_to_right_with_no_flight() {
    let w = written().with_reduce_motion(true);
    let all = |share: f32, t: f32| spots(&w.with_share(share), t);
    let end = spots(&written().with_share(1.0), 0.0);
    // Every grain is in its place at any share, whatever the time.
    for share in [0.0, 0.3, 0.8] {
        let (a, b) = (all(share, 1.0), all(share, 7.0));
        for ((p, q), e) in a.iter().zip(&b).zip(&end) {
            assert_eq!((p.x, p.y), (q.x, q.y));
            assert!((p.x - e.x).abs() < 1e-3 && (p.y - e.y).abs() < 1e-3, "in the letters, not in flight");
        }
    }
    // And what shows is the front of the writing: the left more than the right at 38 %.
    let s = all(0.38, 1.0);
    let mean = |left: bool| {
        let v: Vec<f32> = s.iter().zip(&end).filter(|(_, e)| (e.x < W / 2.0) == left).map(|(p, _)| p.shown).collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    assert!(mean(true) > 0.5 && mean(false) < 0.05, "{} {}", mean(true), mean(false));
    assert!(all(1.0, 1.0).iter().all(|p| p.shown == 1.0));
    assert!(all(0.0, 1.0).iter().all(|p| p.shown == 0.0));
}

#[test]
fn the_freshly_settled_glow_warm_and_then_it_is_over() {
    let w = written().with_share(0.5);
    let s = spots(&w, 1.0);
    assert!(s.iter().any(|p| p.fresh > 0.5), "something has just settled");
    assert!(s.iter().all(|p| p.fresh == 0.0 || (p.settled > 0.2)));
    assert!(s.iter().filter(|p| p.settled == 1.0).any(|p| p.fresh < 0.01), "the old letters are not warm");
}

#[test]
fn a_picture_of_it_is_the_name_coming_up_out_of_the_river() {
    use crate::{Day, Eye, River, Scene, Stage};
    let day = Day { now: 600.0, flow: [0.3; 96], moments: vec![] };
    let mut river = River::new(320, 200, 20_000);
    let mut out = vec![0u8; 320 * 200 * 4];
    let eye = Eye::on(600.0);
    let draw = |share: f32, river: &mut River, out: &mut Vec<u8>| {
        let stage = Stage::new(Scene::written(written().with_share(share)));
        river.draw_scene(&stage, &day, eye, 5.0, out);
    };
    let green = |out: &[u8], x0: usize, x1: usize, y0: usize, y1: usize| -> (u64, u8) {
        let mut sum = 0u64;
        let mut top = 0u8;
        for y in y0..y1 {
            for x in x0..x1 {
                let g = out[(y * 320 + x) * 4 + 1];
                sum += (g > 90) as u64;
                top = top.max(g);
            }
        }
        (sum, top)
    };
    // The rings stand in the middle band of the picture (37 % down); the band of dust fills the upper part before the turn.
    draw(0.0, &mut river, &mut out);
    let (dust_before, _) = green(&out, 0, 320, 0, 40);
    let (_, ring_before) = green(&out, 135, 185, 66, 82);
    draw(1.0, &mut river, &mut out);
    let (dust_after, _) = green(&out, 0, 320, 0, 40);
    let (_, ring_after) = green(&out, 135, 185, 66, 82);
    assert!(dust_after * 4 < dust_before * 3, "the band of dust is all in the letters at the end: {dust_before} -> {dust_after}");
    assert!(ring_after > 150 && ring_after > ring_before, "the letters are lit: {ring_before} -> {ring_after}");
    assert_eq!(Scene::written(written()).land(), 0.0);
    assert!(!Scene::written(written()).is_river());
}

// Round 2 (#1989).

#[test]
fn at_a_hundred_the_whole_name_comes_up_by_a_third_and_settles_a_little_above() {
    assert_eq!(bloom(0.0), 1.0);
    let peak = (0..=120).map(|k| bloom(k as f32 / 100.0)).fold(0.0f32, f32::max);
    assert!((1.28..=1.38).contains(&peak), "about a third up: {peak}");
    let at = (0..=120).map(|k| (k, bloom(k as f32 / 100.0))).find(|p| p.1 >= peak - 1e-4).unwrap().0;
    assert!(at < 60, "and early: the top is at {} s", at as f32 / 100.0);
    let end = bloom(DUST);
    assert!((1.04..=1.12).contains(&end), "settled a little above what it was: {end}");
    assert_eq!(bloom(30.0), end, "then it is still");
    assert_eq!(bloom(-1.0), 1.0);
    assert_eq!(bloom(f32::NAN), 1.0);
    // Up once, down once, no wobble.
    let v: Vec<f32> = (0..=120).map(|k| bloom(k as f32 / 100.0)).collect();
    let top = v.iter().position(|&x| x >= peak - 1e-4).unwrap();
    assert!(v[..=top].windows(2).all(|p| p[1] >= p[0] - 1e-6) && v[top..].windows(2).all(|p| p[1] <= p[0] + 1e-6));
    assert!(v.windows(2).all(|p| (p[1] - p[0]).abs() < 0.03), "it is a swell, not a jump");
}

#[test]
fn the_writing_is_whole_a_second_and_a_fifth_after_the_last_grain_and_not_before() {
    let mut w = Writing::new(written());
    w.set_share(0.99);
    w.advance(5.0);
    assert!(!w.whole() && w.lift() == 1.0, "the time before the end counts for nothing");
    w.set_share(1.0);
    assert!(!w.whole());
    w.advance(0.5);
    assert!(!w.whole() && w.lift() > 1.2, "the swell: {}", w.lift());
    w.advance(DUST - 0.5 - 0.01);
    assert!(!w.whole());
    w.advance(0.02);
    assert!(w.whole());
    assert!((w.lift() - bloom(DUST)).abs() < 1e-6);
    // An error undoes it and the next install begins again.
    w.fail();
    w.advance(0.1);
    assert!(!w.whole());
    w.restart();
    assert!(!w.whole() && w.lift() == 1.0);
}

#[test]
fn the_last_dust_sinks_into_the_water_while_the_name_comes_up() {
    let mut w = Writing::new(written());
    w.set_share(1.0);
    let n = w.written().len();
    let shown = |w: &Writing, t: f32| (0..n).filter(|&i| w.written().spot(i, W, H, t).shown > 0.5).count();
    let before = shown(&w, 3.0);
    assert_eq!(before, n, "every grain is shown at the moment of the last");
    let lowest = |w: &Writing| (0..n).map(|i| w.written().spot(i, W, H, 3.0)).filter(|s| s.shown > 0.05).map(|s| s.y).fold(0.0f32, f32::max);
    let low_before = lowest(&w);
    let mut seen = vec![];
    for _ in 0..12 {
        w.advance(0.1);
        seen.push(shown(&w, 3.0));
    }
    assert!(seen.windows(2).all(|p| p[1] <= p[0]), "dust only goes: {seen:?}");
    let after = *seen.last().unwrap();
    assert!(after >= n * 94 / 100 && after <= n * 99 / 100, "a few of a hundred: {after} of {n}");
    // They did go down, into the water, and nothing else stirred.
    let mid = (0..n).map(|i| w.written().spot(i, W, H, 3.0)).filter(|s| s.shown > 0.05).map(|s| s.y).fold(0.0f32, f32::max);
    assert!(mid <= low_before + 1.0, "what stays does not move: {mid} {low_before}");
    let written_at_rest = written().with_share(1.0);
    let spray: Vec<usize> = (0..n).filter(|&i| w.written().spot(i, W, H, 3.0).shown <= 0.5).collect();
    let mut again = Writing::new(written());
    again.set_share(1.0);
    again.advance(0.2);
    for &i in spray.iter().take(50) {
        let s = again.written().spot(i, W, H, 3.0);
        let rest = written_at_rest.spot(i, W, H, 3.0);
        assert!(s.y >= rest.y && s.shown <= 1.0, "{} {}", s.y, rest.y);
    }
    // Still, from then on: the same picture at any time.
    let a: Vec<Spot> = spots(w.written(), 3.0).into_iter().filter(|s| s.shown > 0.5).collect();
    let b: Vec<Spot> = spots(w.written(), 40.0).into_iter().filter(|s| s.shown > 0.5).collect();
    assert_eq!(far(&a, &b), 0.0);
    assert_eq!(a, b);
}

#[test]
fn the_tail_of_the_night_does_not_light_what_is_not_there() {
    // At no share is a grain's light more than the one thing it is: one number a grain, from the bloom, never above two.
    let mut w = Writing::new(written());
    w.set_share(1.0);
    w.advance(0.4);
    assert!(w.lift() <= 1.4);
}

/// A bar of ink `thick` pixels thick across a cover 300 by 100, one cover pixel to a picture pixel at 1280 wide.
fn bar(thick: usize) -> Written {
    let (w, h) = (300usize, 100usize);
    let mut d = vec![0u8; w * h];
    for y in 50 - thick / 2..50 + thick.div_ceil(2) {
        for x in 20..280 {
            d[y * w + x] = 255;
        }
    }
    Written::new(&Cover { w, h, data: &d, per_width: 1280.0 }, 3).expect("ink")
}

/// How many of a bar's points stand within `by` pixels of its middle row (the picture is 1280 wide, so a point's `dy` is in
/// widths of the picture).
fn near_middle(w: &Written, by: f32) -> f32 {
    let mid = 800.0 * 0.37;
    let on: Vec<f32> = (0..w.len()).map(|i| w.with_share(1.0).spot(i, 1280.0, 800.0, 0.0).y - mid).collect();
    on.iter().filter(|d| d.abs() <= by).count() as f32 / on.len() as f32
}

#[test]
fn a_stroke_under_three_pixels_is_one_clean_line_along_its_middle() {
    for thick in [1, 2] {
        let w = bar(thick);
        assert!(near_middle(&w, 0.75) > 0.9, "a {thick} px stroke: {} of the grains on its middle", near_middle(&w, 0.75));
    }
    // 3 and more keeps the edge line, with the ground dark between: the middle has few.
    assert!(near_middle(&bar(8), 1.0) < 0.2, "a thick stroke is two edges: {}", near_middle(&bar(8), 1.0));
}


// Round 4 (#1989): Arabic and Hebrew are written from right to left.

#[test]
fn a_name_written_from_the_right_begins_at_its_right_and_the_other_is_as_it_was() {
    let (w, h, data) = cover_data();
    let cover = Cover { w, h, data: &data, per_width: 2560.0 };
    let left_to_right = Written::new(&cover, 7).unwrap();
    assert_eq!(Written::new_in(&cover, 7, false).unwrap(), left_to_right, "as it was, to the grain");
    let right_to_left = Written::new_in(&cover, 7, true).unwrap();
    let end = spots(&right_to_left.with_share(1.0), 0.0);
    let mean_turn = |wr: &Written, right: bool| {
        let v: Vec<f32> = (0..wr.len()).filter(|&i| (end[i].x > W / 2.0) == right).map(|i| wr.turn(i)).collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    assert!(mean_turn(&left_to_right, false) < mean_turn(&left_to_right, true));
    assert!(mean_turn(&right_to_left, true) + 0.2 < mean_turn(&right_to_left, false), "the right comes first");
    // With Reduce motion the front of the fade is on the right.
    let s = spots(&right_to_left.with_reduce_motion(true).with_share(0.38), 1.0);
    let shown = |right: bool| {
        let v: Vec<f32> = s.iter().zip(&end).filter(|(_, e)| (e.x > W / 2.0) == right).map(|(p, _)| p.shown).collect();
        v.iter().sum::<f32>() / v.len() as f32
    };
    assert!(shown(true) > 0.5 && shown(false) < 0.05, "{} {}", shown(true), shown(false));
}
