use super::*;
use crate::Light;

#[test]
fn contrast_is_the_ratio_of_the_wcag() {
    assert!((contrast([255, 255, 255], [0, 0, 0]) - 21.0).abs() < 1e-3);
    assert!((contrast([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 1e-3, "either way round");
    assert!((contrast([119, 119, 119], [255, 255, 255]) - 4.48).abs() < 0.02, "#777 on white is the known 4.48");
}

#[test]
fn the_hex_of_a_colour_is_what_slint_is_given() {
    assert_eq!(hex([0xf4, 0xf7, 0xfb]), "#f4f7fb");
}

/// The ground behind a line of text is what the eye sees of it: the light averaged over a box as big as a word is, 24 by 14
/// pixels (a lone grain of dust, a pixel or two, is not a ground). The brightest such box on the rows from 0.70 of the height down.
fn brightest_box(rgba: &[u8], w: usize, h: usize) -> f32 {
    const BW: usize = 24;
    const BH: usize = 14;
    let first = h * 70 / 100;
    let rows = h - first;
    let lum: Vec<f32> = rgba.chunks_exact(4).skip(first * w).map(|p| luminance([p[0], p[1], p[2]])).collect();
    // Sums of each row's box, then of the boxes down the rows.
    let mut best = 0.0f32;
    let mut across = vec![0.0f32; rows * (w - BW + 1)];
    for y in 0..rows {
        let row = &lum[y * w..(y + 1) * w];
        let mut sum: f32 = row[..BW].iter().sum();
        across[y * (w - BW + 1)] = sum;
        for x in 1..=(w - BW) {
            sum += row[x + BW - 1] - row[x - 1];
            across[y * (w - BW + 1) + x] = sum;
        }
    }
    let n = w - BW + 1;
    for y in 0..=(rows - BH) {
        for x in 0..n {
            let s: f32 = (0..BH).map(|k| across[(y + k) * n + x]).sum();
            best = best.max(s / (BW * BH) as f32);
        }
    }
    best
}

/// The brightest light behind the lines under the name, over a whole install and the Installed screen that follows it, at the
/// size the light is drawn at: the lines are on rows from 0.70 of the height down, and the light may move up behind them.
fn brightest_ground(typed: &str) -> f32 {
    let (w, h) = (1280, 800);
    let mut light = Light::new(typed, w, h, false);
    let mut top = 0.0f32;
    let mut seen = |rgba: &[u8]| top = top.max(brightest_box(rgba, w, h));
    // Pictures half a second apart: the ground is the same, and the test is a fifth of the work.
    let dt = 0.5;
    for step in 0..120 {
        let percent = (step as f32 * dt * 100.0 / 40.0).min(100.0) as i32;
        seen(light.frame(dt, percent, false));
    }
    seen(light.frame(dt, 100, false));
    // And after it has failed, going back to dust.
    let mut failed = Light::new(typed, w, h, false);
    for _ in 0..40 {
        failed.frame(dt, 60, false);
    }
    for _ in 0..16 {
        seen(failed.frame(dt, 60, true));
    }
    top
}

#[test]
fn every_line_on_the_light_is_readable_on_the_brightest_ground_behind_it() {
    let ground = brightest_ground("Maya");
    eprintln!("the brightest ground behind the lines: luminance {ground:.4}");
    // The brightest ground as a grey of that luminance is the worst case for any light text.
    let worst = |c: [u8; 3]| (luminance(c) + 0.05) / (ground + 0.05);
    for (what, c) in [("ink", INK), ("dim ink", INK_DIM), ("note", INK_NOTE)] {
        let ratio = (luminance(c) + 0.05) / (ground + 0.05);
        assert!(ratio >= 4.5, "{what} {} is {ratio:.2}:1 on a ground of luminance {ground:.3}", hex(c));
        assert!(worst(c) >= 4.5);
    }
}

#[test]
fn the_ink_is_light_and_the_dim_one_is_not_brighter_than_the_ink() {
    assert!(luminance(INK) > luminance(INK_DIM));
    assert!(luminance(INK_DIM) > 0.5, "light");
    assert!(luminance(INK_NOTE) > 0.5);
}
