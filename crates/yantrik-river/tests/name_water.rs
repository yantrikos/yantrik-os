//! The water of the name in light, measured against the sketch (`docs/become/name-in-light.png`, 100 % still, 1280 by 800;
//! `name_against.py` puts ours beside it): the whole name mirrored and crisp, the thin line where the water begins, the
//! colour of the ground, and a long name's thin strokes. The sketch's numbers are in the comments, measured on its own pixels.
use yantrik_river::written::{Cover, Writing, Written};
use yantrik_river::*;

const W: usize = 1280;
const H: usize = 800;
/// The water begins here (0.60 of the height); the sketch squashes the mirror to 0.42.
const WATER: usize = H * 6 / 10;
const SQUASH: f32 = 0.42;

struct Pic(Vec<u8>);

impl Pic {
    fn rgb(&self, x: usize, y: usize) -> [f32; 3] {
        let i = (y * W + x) * 4;
        [self.0[i] as f32, self.0[i + 1] as f32, self.0[i + 2] as f32]
    }
    fn lum(&self, x: usize, y: usize) -> f32 {
        self.rgb(x, y).iter().sum::<f32>() / 3.0
    }
    fn mean(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> [f32; 3] {
        let mut s = [0.0; 3];
        for y in y0..y1 {
            for x in x0..x1 {
                (0..3).for_each(|i| s[i] += self.rgb(x, y)[i]);
            }
        }
        let n = ((x1 - x0) * (y1 - y0)) as f32;
        [s[0] / n, s[1] / n, s[2] / n]
    }
}

fn writing(name: &str) -> (Writing, yantrik_written::Cover) {
    let c = yantrik_written::Shaper::new().cover(name, W, H).unwrap();
    (Writing::new(Written::new(&Cover { w: c.w, h: c.h, data: &c.data, per_width: c.per_width }, 11).unwrap()), c)
}

fn draw(w: &Writing, t: f32) -> Pic {
    let day = Day { now: 900.0, flow: [0.3; 96], moments: vec![] };
    let mut out = vec![0; W * H * 4];
    River::new(W, H, 20_000).draw_scene(&Stage::new(Scene::written(w.written().clone())), &day, Eye::on(900.0), t, &mut out);
    Pic(out)
}

fn whole(name: &str) -> (Pic, yantrik_written::Cover) {
    let (mut w, c) = writing(name);
    w.set_share(1.0);
    w.advance(3.0);
    (draw(&w, 90.0), c)
}

/// Where a cover's pixel is on the picture.
fn place(c: &yantrik_written::Cover, x: usize, y: usize) -> (f32, f32) {
    let k = W as f32 / c.per_width;
    (W as f32 / 2.0 + (x as f32 + 0.5 - c.w as f32 / 2.0) * k, H as f32 * 0.37 + (y as f32 + 0.5 - c.h as f32 / 2.0) * k)
}

/// The picture's row of the mirror of the row `y`.
fn mirror(y: f32) -> f32 {
    WATER as f32 + (WATER as f32 - y) * SQUASH
}

#[test]
fn the_reflection_is_the_whole_name_mirrored_to_about_half_its_height_and_gone_before_the_text() {
    let (p, c) = whole("Maya");
    // The ink's top and bottom rows on the picture.
    let rows: Vec<usize> = (0..c.h).filter(|&y| c.data[y * c.w..(y + 1) * c.w].iter().any(|&b| b > 127)).collect();
    let (top, bottom) = (place(&c, 0, rows[0]).1, place(&c, 0, *rows.last().unwrap()).1);
    let (from, to) = (mirror(bottom), mirror(top));
    // The sketch: the mirror runs from the descender's to the top of the M, 497 to 620 of 800.
    let ground = p.lum(20, to as usize + 8);
    let lit: Vec<bool> = (from as usize..=to as usize).map(|y| (300..980).any(|x| p.lum(x, y) > ground + 30.0)).collect();
    let low = lit.iter().rposition(|&l| l).unwrap() as f32 + from;
    assert!(low > to - 12.0, "the top of the M is in the mirror: it reaches {low}, it should reach {to}");
    assert!(lit.iter().filter(|&&l| l).count() as f32 > lit.len() as f32 * 0.8, "no gaps down the mirrored height: {lit:?}");
    // M's top corners: the left stem's top and the right stem's top, mirrored, are lit.
    let (mx0, mx1) = (0..c.w).filter(|&x| c.data[rows[0] * c.w + x] > 127).fold((c.w, 0), |(a, b), x| (a.min(x), b.max(x)));
    for x in [mx0, mx1] {
        let (px, _) = place(&c, x, rows[0]);
        let near: f32 = (-6..=6).flat_map(|dx| (-6..=0).map(move |dy| (dx, dy))).map(|(dx, dy)| p.lum((px as i32 + dx) as usize, (to as i32 + dy) as usize)).fold(0.0, f32::max);
        assert!(near > ground + 30.0, "M's corner at {px} is mirrored: {near} on {ground}");
    }
    // Nothing of it below 82 % of the height.
    let deep = (H * 82 / 100..H * 90 / 100).flat_map(|y| (300..980).step_by(2).map(move |x| (x, y))).map(|(x, y)| p.lum(x, y)).fold(0.0, f32::max);
    assert!(deep < ground + 6.0, "nothing by 82 %: {deep} on {ground}");
}

#[test]
fn the_reflection_is_crisp_letters_and_dimmer_than_the_name() {
    let (p, _) = whole("Maya");
    // Edge contrast down the mirror, the mean step from one pixel to the next: the sketch 3.10, a blurred smear 0.4.
    let (y0, y1) = (490, 620);
    let mut sum = 0.0;
    for y in y0..y1 {
        for x in 300..979 {
            sum += (p.lum(x + 1, y) - p.lum(x, y)).abs();
        }
    }
    let edge = sum / ((y1 - y0) * 679) as f32;
    assert!(edge >= 1.55, "edge contrast at least half the sketch's 3.10: {edge}");
    // Dimmer than the name: its brightest places stay under the name's mean brightness on the letters, and it is not dim
    // to nothing (the sketch's brightest is 190 of 255 where the name is 245).
    let peak = |y0: usize, y1: usize| (y0..y1).flat_map(|y| (300..980).map(move |x| (x, y))).map(|(x, y)| p.lum(x, y)).fold(0.0, f32::max);
    let (name, mirror) = (peak(130, 340), peak(WATER + 10, 640));
    assert!(mirror < name * 0.85 && mirror > name * 0.30, "dimmer than the name: {mirror} of {name}");
    // And it fades downwards: the upper half of the mirror carries more than the lower.
    let mean = |a: usize, b: usize| p.mean(300, a, 980, b)[1];
    assert!(mean(500, 560) > mean(560, 620) * 1.15, "fading downwards: {} then {}", mean(500, 560), mean(560, 620));
}

#[test]
fn the_waterline_is_one_thin_blue_line_brightest_in_the_middle_and_comes_with_the_first_letter() {
    let (p, _) = whole("Maya");
    // The sketch, row 480: 69 in the middle on 33 a few rows away; at the left end 33 on 26. Blue.
    let excess = |p: &Pic, x: usize| p.lum(x, WATER) - (p.lum(x, WATER - 9) + p.lum(x, WATER + 9)) / 2.0;
    let mid = excess(&p, W / 2);
    assert!(mid >= 14.0, "a line in the middle: {mid}");
    let [r, _, b] = p.rgb(W / 2, WATER);
    assert!(b > r + 20.0, "blue: {r} {b}");
    assert!(excess(&p, 60) < mid * 0.4 && excess(&p, W - 60) < mid * 0.4, "fading out at both ends: {} {} of {mid}", excess(&p, 60), excess(&p, W - 60));
    // Thin: two rows away from it there is next to nothing of it.
    assert!(p.lum(W / 2, WATER - 4) < p.lum(W / 2, WATER) - 0.7 * mid || p.lum(W / 2, WATER - 4) - p.lum(W / 2, WATER - 9) < 0.35 * mid, "thin");
    // Not before the first letter.
    let (w0, _) = writing("Maya");
    let none = draw(&w0, 3.0);
    assert!(excess(&none, W / 2).abs() < 3.0, "no line at 0: {}", excess(&none, W / 2));
    let (mut w1, _) = writing("Maya");
    w1.set_share(0.04);
    assert!(excess(&draw(&w1, 3.0), W / 2) >= 10.0, "a line with the first letter");
}

#[test]
fn the_ground_is_as_blue_as_the_sketchs() {
    let (p, _) = whole("Maya");
    // Mean colour of the four corners (60 by 60 each) and of the area under the letters (the band below the water's reach):
    // the sketch's are 14.2 20.9 35.0 and 18.6 26.4 43.6.
    let corners: Vec<[f32; 3]> = [(0, 0), (W - 60, 0), (0, H - 60), (W - 60, H - 60)].iter().map(|&(x, y)| p.mean(x, y, x + 60, y + 60)).collect();
    let c: Vec<f32> = (0..3).map(|i| corners.iter().map(|v| v[i]).sum::<f32>() / 4.0).collect();
    let under = p.mean(320, 744, 960, 792);
    for (i, (want_c, want_u)) in [(14.2, 18.6), (20.9, 26.4), (35.0, 43.6)].into_iter().enumerate() {
        assert!((c[i] - want_c).abs() <= 4.0, "corners {c:?}");
        assert!((under[i] - want_u).abs() <= 4.0, "under the letters {under:?}");
    }
}
