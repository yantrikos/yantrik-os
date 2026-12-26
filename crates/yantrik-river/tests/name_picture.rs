//! The name in light as a picture, measured against the sketch (`docs/become/name-in-light.png`, `name_light.py`): thin
//! letters of near-white gold on the edge, a dark ground in them, a glow that falls off quickly and then widely and faintly, the
//! water a third of what it was, and grains that can be seen. The numbers below were measured on the sketch's own stills.
use yantrik_river::written::{Cover, Writing, Written};
use yantrik_river::*;

const W: usize = 1280;
const H: usize = 800;

struct Pic {
    rgb: Vec<u8>,
}

impl Pic {
    fn lum(&self, x: usize, y: usize) -> f32 {
        let i = (y * W + x) * 4;
        (self.rgb[i] as f32 + self.rgb[i + 1] as f32 + self.rgb[i + 2] as f32) / 3.0
    }
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * W + x) * 4;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
}

fn cover() -> yantrik_written::Cover {
    yantrik_written::Shaper::new().cover("Maya", W, H).unwrap()
}

fn writing() -> Writing {
    let c = cover();
    Writing::new(Written::new(&Cover { w: c.w, h: c.h, data: &c.data, per_width: c.per_width }, 11).unwrap())
}

fn draw(w: &Writing, t: f32) -> Pic {
    let day = Day { now: 900.0, flow: [0.3; 96], moments: vec![] };
    let mut river = River::new(W, H, 20_000);
    let mut out = vec![0; W * H * 4];
    river.draw_scene(&Stage::new(Scene::written(w.written().clone())), &day, Eye::on(900.0), t, &mut out);
    Pic { rgb: out }
}

fn whole() -> Pic {
    let mut w = writing();
    w.set_share(1.0);
    w.advance(3.0);
    draw(&w, 90.0)
}

/// Where a cover's pixel is on the picture.
fn place(c: &yantrik_written::Cover, x: usize, y: usize) -> (usize, usize) {
    let k = W as f32 / c.per_width;
    ((W as f32 / 2.0 + (x as f32 + 0.5 - c.w as f32 / 2.0) * k) as usize, (H as f32 * 0.37 + (y as f32 + 0.5 - c.h as f32 / 2.0) * k) as usize)
}

#[test]
fn the_edge_is_near_white_gold_and_the_letters_are_a_line_not_a_filled_shape() {
    let (c, p) = (cover(), whole());
    let d = yantrik_written::depth(&c.data, c.w, c.h);
    // The brightest places on the letters.
    let mut on: Vec<f32> = vec![];
    // The colour of the lit pixels on the letters (a single one may be as white as it gets): their mean.
    let (mut sum, mut lit) = ([0u32; 3], 0u32);
    for y in 0..c.h {
        for x in 0..c.w {
            if c.data[y * c.w + x] > 127 {
                let (px, py) = place(&c, x, y);
                on.push(p.lum(px, py));
                if p.lum(px, py) > 200.0 {
                    let v = p.at(px, py);
                    (0..3).for_each(|i| sum[i] += v[i] as u32);
                    lit += 1;
                }
            }
        }
    }
    let best = [sum[0] / lit.max(1), sum[1] / lit.max(1), sum[2] / lit.max(1)];
    on.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let top = on[on.len() * 95 / 100];
    assert!(top > 200.0, "the edge of the letters is as bright as the sketch's (200+): {top}");
    assert!(lit > 300 && best[0] > 225 && best[1] > 210 && best[2] > 150 && best[0] >= best[2] + 10, "near white-gold: {best:?} over {lit} pixels");
    // Along the middle of a stroke it is dimmer than on its edge: a drawn line, not a filled shape.
    let (mut core, mut edge, mut nc, mut ne) = (0.0, 0.0, 0, 0);
    for y in 0..c.h {
        for x in 0..c.w {
            let (px, py) = place(&c, x, y);
            let v = p.lum(px, py);
            if d[y * c.w + x] >= 9.0 {
                core += v;
                nc += 1;
            } else if (1.0..=4.0).contains(&d[y * c.w + x]) {
                edge += v;
                ne += 1;
            }
        }
    }
    assert!(nc > 0 && ne > 0);
    assert!(core / (nc as f32) < 0.8 * edge / ne as f32, "core {} against edge {}", core / nc as f32, edge / ne as f32);
}

#[test]
fn the_ground_in_the_letters_stays_dark() {
    let (c, p) = (cover(), whole());
    // The counters of the letters (the bowl of the a): background that the outside cannot reach, deep inside.
    let (w, h) = (c.w, c.h);
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w - 1])).collect();
    while let Some(i) = stack.pop() {
        if outside[i] || c.data[i] > 127 {
            continue;
        }
        outside[i] = true;
        let (x, y) = (i % w, i / w);
        if x > 0 { stack.push(i - 1); }
        if x + 1 < w { stack.push(i + 1); }
        if y > 0 { stack.push(i - w); }
        if y + 1 < h { stack.push(i + w); }
    }
    let inv: Vec<u8> = c.data.iter().zip(&outside).map(|(&b, &o)| if b <= 127 && !o { 255 } else { 0 }).collect();
    let d = yantrik_written::depth(&inv, w, h);
    let deep: Vec<(usize, usize)> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|&(x, y)| d[y * w + x] >= 12.0).collect();
    assert!(deep.len() > 50, "the a has a counter: {}", deep.len());
    let mean = deep.iter().map(|&(x, y)| { let (px, py) = place(&c, x, y); p.lum(px, py) }).sum::<f32>() / deep.len() as f32;
    assert!(mean < 70.0, "the ground in a counter is dark (the sketch's counters read 60 to 80, the letters 200+; the old ones 170): {mean}");
}

#[test]
fn the_glow_falls_quickly_close_by_and_widely_and_faintly_further_out() {
    let (c, p) = (cover(), whole());
    // Straight left of the left stem of the M, at the height of its middle.
    let y = place(&c, 0, c.h / 2).1;
    let x0 = (0..W).find(|&x| p.lum(x, y) > 120.0).unwrap();
    let ground = p.lum(8, 300);
    let at = |dx: usize| p.lum(x0 - dx, y) - ground;
    // The sketch's numbers over its ground (22): 60 at 4 pixels, 34 at 14, 12 at 40 and 0.4 at 110.
    assert!(at(4) > 45.0, "bright by the edge: {}", at(4));
    assert!(at(14) < 0.75 * at(4), "and quickly less: {} {}", at(4), at(14));
    assert!((4.0..24.0).contains(&at(40)), "then wide and faint: {}", at(40));
    assert!(at(110) > 0.5 && at(110) < 8.0, "and far: {}", at(110));
}

#[test]
fn single_grains_are_seen_in_the_letters() {
    let (c, p) = (cover(), whole());
    // Along the edge of the letters the light is not smooth: it is grains, with gaps between.
    let d = yantrik_written::depth(&c.data, c.w, c.h);
    let v: Vec<f32> = (0..c.h).flat_map(|y| (0..c.w).map(move |x| (x, y))).filter(|&(x, y)| (2.0..=4.0).contains(&d[y * c.w + x])).map(|(x, y)| { let (px, py) = place(&c, x, y); p.lum(px, py) }).collect();
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    let sd = (v.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt();
    assert!(sd > 0.14 * mean, "grains: mean {mean} sd {sd}");
}

#[test]
fn the_water_gives_back_less_than_the_name_broken_and_gone_before_the_text() {
    let (c, p) = (cover(), whole());
    // The name's top and the water's: the reflection of the letters is under the water line (60 % down).
    let top = (0..c.h).flat_map(|y| (0..c.w).map(move |x| (x, y))).filter(|&(x, y)| c.data[y * c.w + x] > 127).map(|(x, y)| p.lum(place(&c, x, y).0, place(&c, x, y).1)).fold(0.0f32, f32::max);
    let mut reflection = 0.0f32;
    for y in (H as f32 * 0.61) as usize..(H as f32 * 0.78) as usize {
        for x in 300..980 {
            reflection = reflection.max(p.lum(x, y));
        }
    }
    let ground = p.lum(20, (H as f32 * 0.7) as usize);
    assert!(reflection > ground + 10.0, "there is a reflection: {reflection} on {ground}");
    // Round 3: the mirror is the name's own grains, crisp (`name_water.rs`); it is dimmer than the name.
    assert!(reflection - ground < 0.85 * (top - ground), "dimmer than the name: {reflection} {top}");
    // Gone before the two lines of text (at 0.84 and 0.89 of the height).
    let low: f32 = (0..W).step_by(3).map(|x| p.lum(x, (H as f32 * 0.82) as usize)).fold(0.0, f32::max);
    let side: f32 = p.lum(20, (H as f32 * 0.82) as usize);
    assert!(low < side + 4.0, "nothing of it by the text: {low} on {side}");
    // Broken: from one column to the next, the reflection of a stem is not a straight line.
    let col = |x: usize| (H as f32 * 0.61) as usize + (0..(H as f32 * 0.17) as usize).max_by(|&a, &b| p.lum(x, (H as f32 * 0.61) as usize + a).partial_cmp(&p.lum(x, (H as f32 * 0.61) as usize + b)).unwrap()).unwrap();
    let ys: Vec<usize> = (330..420).step_by(6).map(col).collect();
    assert!(ys.iter().any(|&y| y != ys[0]), "waves: {ys:?}");
}

#[test]
fn the_band_at_the_start_is_as_dense_as_the_sketchs() {
    let w = writing();
    let p = draw(&w, 3.0);
    // The sketch's first still, over the 1280 by 800 picture: how many pixels of the middle band are as bright as grains.
    let mut bright = 0;
    let mut sum = 0.0;
    for y in 120..420 {
        for x in 0..W {
            let v = p.lum(x, y);
            if v > 60.0 {
                bright += 1;
            }
            sum += v;
        }
    }
    let area = (300 * W) as f32;
    assert!(bright as f32 / area > 0.17, "dense: {} of the band is as bright as a grain", bright as f32 / area);
    assert!(sum / area > 42.0, "{}", sum / area);
}
