//! The film (`become --film <folder> --records <file>`): sixty seconds of stills at thirty a second, written as PNG. What happens at
//! which picture is `yantrik_river::film` (tested there); this draws it and puts the words on, with the design's own font.
//!
//! The words are the app's: the line at the bottom ("What are you planning?", the sentence as it is typed, "Looking."), the trip's
//! name large in the gold of the clock with its sentence under it, a city's name over its dates, a lantern's name, what was opened.
//! The trip is the one `yantrik-trip` finds in the records; the river is the example's own invented day (its clock only is said).
use std::io::BufWriter;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use yantrik_river::film::{self, Beat, Begin};
use yantrik_river::*;

const FONT: &[u8] = include_bytes!("../../../yantrik-design-tokens/slint/fonts/Inter-Regular.ttf");
const GOLD: [u8; 3] = [255, 194, 102];
const PALE: [u8; 3] = [214, 226, 245];

/// What the film is made of.
pub struct Material {
    /// What was said.
    pub said: String,
    /// The trip as `yantrik-trip` found it: its names, dates and things.
    pub found: yantrik_trip::Trip,
    /// The trip as the picture has it.
    pub picture: Trip,
}

/// Blend `colour` into the picture at (`x`, `y`) by `alpha`.
fn put(img: &mut [u8], w: usize, h: usize, x: i64, y: i64, colour: [u8; 3], alpha: f32) {
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 || alpha <= 0.0 {
        return;
    }
    let at = (y as usize * w + x as usize) * 4;
    for c in 0..3 {
        img[at + c] = (img[at + c] as f32 + (colour[c] as f32 - img[at + c] as f32) * alpha.min(1.0)) as u8;
    }
}

fn rect(img: &mut [u8], w: usize, h: usize, (x0, y0, x1, y1): (f32, f32, f32, f32), colour: [u8; 3], alpha: f32) {
    for y in y0.max(0.0) as i64..y1.min(h as f32) as i64 {
        for x in x0.max(0.0) as i64..x1.min(w as f32) as i64 {
            put(img, w, h, x, y, colour, alpha);
        }
    }
}

struct Words<'a> {
    font: FontRef<'a>,
    w: usize,
    h: usize,
}

impl Words<'_> {
    fn width(&self, size: f32, s: &str) -> f32 {
        let f = self.font.as_scaled(PxScale::from(size));
        s.chars().map(|c| f.h_advance(f.glyph_id(c))).sum()
    }

    /// `s` with its top at `y` and its left at `x`.
    fn draw(&self, img: &mut [u8], size: f32, x: f32, y: f32, s: &str, colour: [u8; 3], alpha: f32) {
        let f = self.font.as_scaled(PxScale::from(size));
        let mut at = x;
        for c in s.chars() {
            let id = f.glyph_id(c);
            let glyph = id.with_scale_and_position(PxScale::from(size), ab_glyph::point(at, y + f.ascent()));
            if let Some(o) = self.font.outline_glyph(glyph) {
                let b = o.px_bounds();
                o.draw(|gx, gy, cover| put(img, self.w, self.h, b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64, colour, cover * alpha));
            }
            at += f.h_advance(id);
        }
    }

    fn centred(&self, img: &mut [u8], size: f32, x: f32, y: f32, s: &str, colour: [u8; 3], alpha: f32) {
        self.draw(img, size, x - self.width(size, s) / 2.0, y, s, colour, alpha);
    }
}

/// The names on a trip at rest: a city's name over its dates under the city, a lantern's name to the right of it; the one the eye is
/// over first; none over another and none outside the picture (the app's own rules, `labels::trip_labels`, in short).
fn names(words: &Words, img: &mut [u8], m: &Material, looks: &Looks, opened: Option<usize>) {
    let (w, h) = (words.w as f32, words.h as f32);
    let mut boxes: Vec<(f32, f32, f32, f32)> = Vec::new();
    let mut place = |words: &Words, img: &mut [u8], x: f32, top: f32, lines: &[(&str, f32, [u8; 3])], left: bool| {
        let wide = lines.iter().map(|(s, size, _)| words.width(*size, s)).fold(0.0, f32::max);
        let tall: f32 = lines.iter().map(|(_, size, _)| size * 1.25).sum();
        let x0 = if left { x } else { x - wide / 2.0 }.clamp(4.0, (w - wide - 4.0).max(4.0));
        let b = (x0 - 4.0, top - 2.0, x0 + wide + 4.0, top + tall + 2.0);
        if b.1 < 0.0 || b.3 > h || boxes.iter().any(|o| b.0 < o.2 && o.0 < b.2 && b.1 < o.3 && o.1 < b.3) {
            return;
        }
        boxes.push(b);
        let mut y = top;
        for (s, size, colour) in lines {
            words.draw(img, *size, x0, y, s, *colour, 0.95);
            y += size * 1.25;
        }
    };
    let mut cities: Vec<usize> = (0..looks.cities.len().min(m.found.places.len())).collect();
    cities.sort_by(|a, b| looks.cities[*b].near.total_cmp(&looks.cities[*a].near).then(a.cmp(b)));
    for i in cities {
        let (spot, p) = (looks.cities[i], &m.found.places[i]);
        if spot.x < 0.0 || spot.x > w || spot.y < 0.0 || spot.y > h {
            continue;
        }
        let dates = yantrik_trip::say_range(p.from, p.to);
        place(words, img, spot.x, spot.y + spot.size * 0.4 + h * 0.012, &[(&p.name, h * 0.026, PALE), (&dates, h * 0.019, [150, 170, 205])], false);
    }
    let mut lamps: Vec<usize> = (0..looks.lamps.len().min(m.found.things.len())).collect();
    lamps.sort_by(|a, b| (opened == Some(*b)).cmp(&(opened == Some(*a))).then(looks.lamps[*b].near.total_cmp(&looks.lamps[*a].near)).then(a.cmp(b)));
    for k in lamps {
        let (spot, t) = (looks.lamps[k], &m.found.things[k]);
        if spot.x < 0.0 || spot.x > w || spot.y < 0.0 || spot.y > h {
            continue;
        }
        let warm = if t.kind == yantrik_trip::Kind::Note { GOLD } else { PALE };
        place(words, img, spot.x + h * 0.014, spot.y - h * 0.012, &[(&t.name, h * 0.02, warm)], true);
    }
}

/// The index of the lantern that is a note, else the first: the paper the film opens.
fn paper_of(m: &Material) -> Option<usize> {
    (0..m.picture.things().min(m.found.things.len())).find(|k| m.picture.thing(*k).note).or(if m.picture.things() > 0 && !m.found.things.is_empty() { Some(0) } else { None })
}

fn write(path: &str, w: usize, h: usize, rgba: &[u8]) {
    let file = BufWriter::new(std::fs::File::create(path).unwrap());
    let mut enc = png::Encoder::new(file, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
    enc.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Write the film into `folder`: `0000.png` to `1799.png` (every `every`th picture only, for a quick look), and what it cost.
pub fn run(folder: &str, m: &Material, day: &Day, (w, h, grains): (usize, usize, usize), every: usize) {
    std::fs::create_dir_all(folder).unwrap();
    let words = Words { font: FontRef::try_from_slice(FONT).expect("the design's own font"), w, h };
    let mut river = River::new(w, h, grains);
    let mut stage = Stage::new(Scene::river());
    let mut out = vec![0u8; w * h * 4];
    let (letters, paper) = (m.said.chars().count(), paper_of(m));
    let paper_at = paper.map_or(0.5, |k| m.picture.lamp_at(k));
    let started = std::time::Instant::now();
    let mut written = 0;
    for frame in 0..film::FRAMES {
        let t = 4.0 + frame as f32 / film::FPS as f32;
        let shot = film::shot(frame, letters, paper_at);
        let on_the_trip = matches!(shot.beat, Beat::Flight | Beat::Settled | Beat::Travel | Beat::Paper);
        let eye = if on_the_trip { Eye::on(shot.along * 1439.0) } else { Eye::on(day.now) };
        match shot.begin {
            Some(Begin::Gathering) => river.go(&mut stage, Scene::gathering(), day, eye, t, 1),
            Some(Begin::Trip) => river.go(&mut stage, Scene::trip(m.picture.clone()), day, Eye::on(0.0), t, 2),
            Some(Begin::Back) => river.back(&mut stage, day, eye, t, 3),
            None => {}
        }
        if frame % every == 0 {
            river.draw_scene(&stage, day, eye, t, &mut out);
            let (fw, fh) = (w as f32, h as f32);
            let line = |img: &mut [u8], s: &str, colour: [u8; 3]| {
                let (x0, y0, x1, y1) = (fw * 0.18, fh * 0.90, fw * 0.82, fh * 0.96);
                rect(img, w, h, (x0, y0, x1, y1), [8, 14, 28], 0.78);
                words.draw(img, fh * 0.026, x0 + fh * 0.02, y0 + (y1 - y0 - fh * 0.026) / 2.0 - fh * 0.004, s, colour, 1.0);
            };
            match shot.beat {
                Beat::River | Beat::Home | Beat::Rest => {
                    let (hh, mm) = ((day.now / 60.0) as u32, (day.now % 60.0) as u32);
                    words.draw(&mut out, fh * 0.05, fw * 0.04, fh * 0.06, &format!("{hh:02}:{mm:02}"), GOLD, 0.95);
                }
                Beat::Sentence => {
                    let typed: String = m.said.chars().take(shot.typed).collect();
                    if typed.is_empty() {
                        line(&mut out, "What are you planning?", [140, 156, 190]);
                    } else {
                        let caret = if (frame / 15) % 2 == 0 { "|" } else { "" };
                        line(&mut out, &format!("{typed}{caret}"), PALE);
                    }
                }
                Beat::Gathering => line(&mut out, "Looking.", [140, 156, 190]),
                Beat::Flight => {}
                Beat::Settled | Beat::Travel | Beat::Paper => {
                    words.draw(&mut out, fh * 0.07, fw * 0.04, fh * 0.05, &m.found.name, GOLD, 0.97);
                    words.draw(&mut out, fh * 0.024, fw * 0.04, fh * 0.14, &m.found.sentence, PALE, 0.9);
                    let looks = m.picture.looks(w, h, eye, t);
                    names(&words, &mut out, m, &looks, paper.filter(|_| shot.opened));
                    if let (true, Some(k)) = (shot.opened, paper) {
                        line(&mut out, &format!("Opening {}", m.found.things[k].name), GOLD);
                    }
                }
            }
            write(&format!("{folder}/{frame:04}.png"), w, h, &out);
            written += 1;
        }
        stage.advance(1.0 / film::FPS as f32);
    }
    println!("{written} stills of {} in {folder}; {w}x{h}, {grains} grains; {:.1} s", film::FRAMES, started.elapsed().as_secs_f32());
}
