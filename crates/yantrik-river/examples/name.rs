//! `name <folder> [name] [w h] [--load]`: twelve stills of the name in light, from 0 to 100 % of an install (#1989), and
//! `sheet.ppm`, the twelve on one page. With `--load` it instead says what a picture costs at the pace of the install.
//!
//! The name is shaped by `yantrik-written`, the text engine's own way, exactly as the installer does it. Nothing typed is
//! "Yantrik".
use std::io::Write;
use yantrik_river::written::{Cover, Writing, Written};
use yantrik_river::*;

fn write(path: String, w: usize, h: usize, rgba: &[u8]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(&rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>()).unwrap();
}

/// Processor seconds this process has used, all threads (Linux), else wall time is all there is.
fn cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let ticks: f64 = rest[11].parse::<f64>().ok()? + rest[12].parse::<f64>().ok()?;
    Some(ticks / 100.0)
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let load = a.iter().position(|x| x == "--load").map(|i| a.remove(i)).is_some();
    let folder = a.first().cloned().unwrap_or_else(|| "out".into());
    let typed = a.get(1).cloned().unwrap_or_default();
    let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h) = (n(2, 1280), n(3, 800));
    let cover = yantrik_written::Shaper::new().cover(&typed, w, h);
    let Some(cover) = cover else {
        eprintln!("no name in light for {typed:?}: a letter has no glyph, so there is the river and the line only");
        std::process::exit(1);
    };
    let word = Written::new(&Cover { w: cover.w, h: cover.h, data: &cover.data, per_width: cover.per_width }, 11).expect("a cover with ink");
    let day = Day { now: 900.0, flow: [0.3; 96], moments: vec![] };
    let eye = Eye::on(900.0);
    let mut river = River::new(w, h, 20_000);
    let mut out = vec![0; w * h * 4];
    if load {
        // The install's pace: twelve pictures a second, the share going up as it would over a minute.
        let (frames, mut writing) = (120usize, Writing::new(word));
        let (c0, t0) = (cpu_seconds(), std::time::Instant::now());
        for k in 0..frames {
            writing.set_share(k as f32 / frames as f32);
            writing.advance(1.0 / 12.0);
            river.draw_scene(&Stage::new(Scene::written(writing.written().clone())), &day, eye, k as f32 / 12.0, &mut out);
        }
        let wall = t0.elapsed().as_secs_f64() / frames as f64;
        match cpu_seconds().zip(c0) {
            Some((c1, c0)) => {
                let cpu = (c1 - c0) / frames as f64;
                println!("{w}x{h}: {:.1} ms a picture ({:.1} ms of processor), at 12 a second {:.1} % of one core", wall * 1000.0, cpu * 1000.0, cpu * 12.0 * 100.0);
            }
            None => println!("{w}x{h}: {:.1} ms a picture, at 12 a second {:.1} % of one core (wall time; no processor clock here)", wall * 1000.0, wall * 12.0 * 100.0),
        }
        return;
    }
    std::fs::create_dir_all(&folder).unwrap();
    let mut stills: Vec<Vec<u8>> = vec![];
    for k in 0..12 {
        let share = k as f32 / 11.0;
        let mut writing = Writing::new(word.clone());
        writing.set_share(share);
        // The last still is the name whole: after the swell and the dust.
        writing.advance(2.0);
        river.draw_scene(&Stage::new(Scene::written(writing.written().clone())), &day, eye, 3.0 + k as f32 * 8.0, &mut out);
        write(format!("{folder}/{k:02}-{:03}.ppm", (share * 100.0).round()), w, h, &out);
        stills.push(out.clone());
    }
    // Twelve on one page, four across, each a third of the size.
    let (tw, th) = (w / 3, h / 3);
    let mut sheet = vec![255u8; tw * 4 * th * 3 * 4];
    for (i, p) in stills.iter().enumerate() {
        let (ox, oy) = ((i % 4) * tw, (i / 4) * th);
        for y in 0..th {
            for x in 0..tw {
                for c in 0..3 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1), (0, 2), (1, 2), (2, 2)] {
                        sum += p[((y * 3 + dy) * w + x * 3 + dx) * 4 + c] as u32;
                    }
                    sheet[((oy + y) * tw * 4 + ox + x) * 4 + c] = (sum / 9) as u8;
                }
            }
        }
    }
    write(format!("{folder}/sheet.ppm"), tw * 4, th * 3, &sheet);
    println!("{folder}: 12 stills and sheet.ppm");
}
