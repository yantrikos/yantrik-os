//! `become <folder> [w h grains]`: a still every 100 ms of the river, the light gathering, a trip, and the way back, and
//! `sheet.ppm`, eight of them on one page. The trip is made up here and lives in this file only: the library draws only
//! what it is given.
use std::io::Write;
use yantrik_river::*;

const STEP: f32 = 0.1;

fn day() -> Day {
    let mut flow = [0.05f32; 96];
    for (q, f) in flow.iter_mut().enumerate() {
        let hour = q as f32 / 4.0;
        for (at, wide, much) in [(8.5f32, 0.8f32, 0.55f32), (10.5, 1.2, 0.95), (14.0, 1.6, 0.7), (17.0, 0.7, 0.4), (20.0, 1.0, 0.3)] {
            *f += much * (-((hour - at) / wide).powi(2)).exp();
        }
        *f = f.min(1.0);
    }
    let m = |hour: f32, kind, waits| Moment { at: hour * 60.0, kind, waits };
    Day {
        now: 15.0 * 60.0,
        flow,
        moments: vec![m(8.6, Kind::Mail, false), m(10.0, Kind::Meeting, false), m(11.4, Kind::Made, false), m(13.8, Kind::Promise, true), m(17.0, Kind::Meeting, false), m(19.5, Kind::Promise, false)],
    }
}

/// An invented trip, the sketch's: five places, ten days, five lanterns. It lives in this file only.
fn trip() -> Trip {
    let thing = |at, note| Thing { at, note };
    Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![thing(0.17, false), thing(0.30, true), thing(0.42, true), thing(0.60, true), thing(0.90, false)])
}

fn write(path: String, w: usize, h: usize, rgba: &[u8]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(&rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>()).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let folder = a.first().cloned().unwrap_or_else(|| "out".into());
    let (w, h, grains) = (n(1, 1280), n(2, 800), n(3, 20_000));
    std::fs::create_dir_all(&folder).unwrap();
    let (day, mut eye) = (day(), Eye::on(900.0));
    let mut river = River::new(w, h, grains);
    let mut stage = Stage::new(Scene::river());
    let mut out = vec![0; w * h * 4];
    let (mut t, mut count) = (4.0f32, 0usize);
    let mut stills: Vec<(String, Vec<u8>)> = vec![];
    let mut still = |river: &mut River, stage: &Stage, eye: Eye, t: f32, phase: &str, out: &mut Vec<u8>, count: &mut usize| {
        river.draw_scene(stage, &day, eye, t, out);
        let name = format!("{:03}-{phase}", *count);
        write(format!("{folder}/{name}.ppm"), w, h, out);
        stills.push((name, out.clone()));
        *count += 1;
    };
    // The script: (what happens at its start, how long it lasts, its name).
    let phases: [(&str, f32); 7] = [("river", 0.3), ("gather", 2.0), ("gathering", 2.0), ("trip", 2.6), ("stay", 1.0), ("back", 2.8), ("home", 0.3)];
    for (phase, seconds) in phases {
        match phase {
            "gather" => river.go(&mut stage, Scene::gathering(), &day, eye, t, 1),
            // The eye goes to the first day of the trip, and comes back to today with the river.
            "trip" => {
                eye = Eye::on(0.0);
                river.go(&mut stage, Scene::trip(trip()), &day, eye, t, 2)
            }
            "back" => {
                eye = Eye::on(900.0);
                river.back(&mut stage, &day, eye, t, 3)
            }
            _ => {}
        }
        let mut spent = 0.0;
        while spent < seconds - 1e-4 {
            still(&mut river, &stage, eye, t, phase, &mut out, &mut count);
            stage.advance(STEP);
            t += STEP;
            spent += STEP;
        }
    }
    // Eight on one page, four across, each a third of the size: the river, the light letting go, gathering, the grains rising
    // and falling into the land from the near end to the far end (three moments of it), the land at rest, coming back.
    let pick = |name: &str, k: usize| stills.iter().filter(|(n, _)| n[4..] == *name).nth(k).map(|(_, p)| p).unwrap_or_else(|| panic!("{name}"));
    let eight = [pick("river", 0), pick("gather", 8), pick("gathering", 10), pick("trip", 6), pick("trip", 13), pick("trip", 20), pick("stay", 6), pick("back", 12)];
    let (tw, th) = (w / 3, h / 3);
    let mut sheet = vec![255u8; tw * 4 * th * 2 * 4];
    for (i, p) in eight.iter().enumerate() {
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
    write(format!("{folder}/sheet.ppm"), tw * 4, th * 2, &sheet);
    // How long one picture takes while the light is in flight, and at rest.
    let mut flight = Stage::new(Scene::river());
    river.go(&mut flight, Scene::trip(trip()), &day, eye, t, 5);
    let mut time = |stage: &Stage| {
        let mut ms: Vec<f32> = (0..30).map(|i| { let s = std::time::Instant::now(); river.draw_scene(stage, &day, eye, t + i as f32 * 0.04, &mut out); s.elapsed().as_secs_f32() * 1000.0 }).collect();
        ms.sort_by(f32::total_cmp);
        ms[15]
    };
    let (f, g) = (time(&flight), time(&Stage::new(Scene::river())));
    println!("{count} stills in {folder}; {w}x{h}, {grains} grains: median {f:.1} ms in flight, {g:.1} ms at rest");
}
