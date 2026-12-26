//! `become --film <folder> --records <file.json> [--say "the Bangalore trip"] [--every N] [w h grains]`: the film, sixty seconds of
//! stills at thirty a second as PNG (`0000.png` to `1799.png`; `--every 10` writes every tenth, for a quick look): the river, the
//! sentence typed, the light gathering, the trip, the eye travelling once along it, a paper opened and home (`yantrik_river::film`).
//!
//! `become <folder> [w h grains] [--records <file.json> [--say "the Bangalore trip"]]`: a still every 100 ms of the river, the
//! light gathering, a trip, and the way back, and `sheet.ppm`, eight of them on one page.
//!
//! Without `--records` the trip is the sketch's, made up here and living in this file only: the library draws only what it is
//! given. With `--records` it is the trip `yantrik-trip` finds in those records for what was said, exactly as the desktop
//! finds it, so any trip can be photographed. The file is one JSON object:
//! `{"say": "the Bangalore trip", "today": "2027-01-01", "events": [{"title", "location", "start", "end", "all_day"}],
//!   "notes": [{"title", "text"}], "files": [{"name", "changed"}]}` (start and end as the calendar writes them).
mod film;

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

/// The trip `yantrik-trip` finds in a records file, or why there is none.
fn from_records(path: &str, say: Option<String>) -> Result<(Trip, yantrik_trip::Trip, String), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))?;
    let s = |v: &serde_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let list = |k: &str| v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let events: Vec<yantrik_trip::Event> = list("events").iter().map(|e| yantrik_trip::event_from(&s(e, "title"), &s(e, "location"), &s(e, "start"), &s(e, "end"), e.get("all_day").and_then(|b| b.as_bool()).unwrap_or(false))).collect();
    let notes: Vec<yantrik_trip::Note> = list("notes").iter().map(|n| yantrik_trip::Note { title: s(n, "title"), text: s(n, "text") }).collect();
    let files: Vec<yantrik_trip::File> = list("files").iter().map(|f| yantrik_trip::File { name: s(f, "name"), changed: f.get("changed").and_then(|c| c.as_i64()).unwrap_or(0) }).collect();
    let today = yantrik_trip::parse_day(&s(&v, "today")).ok_or("the file needs \"today\": \"YYYY-MM-DD\"")?;
    let said = say.unwrap_or_else(|| s(&v, "say"));
    match yantrik_trip::find(&said, &yantrik_trip::Records { events: &events, notes: &notes, files: &files }, today) {
        yantrik_trip::Found::Trip(t) => {
            let (days, things) = t.for_picture();
            eprintln!("{}", t.sentence);
            for p in &t.places {
                eprintln!("  {} ({} days)", p.name, p.days);
            }
            // A lantern hangs over the picture's own place (`moment_at`), not on the calendar's day.
            let things = things.into_iter().map(|(place, within, note)| Thing { at: moment_at(&days, place, within), note }).collect();
            Ok((Trip::new(days, things), t, said))
        }
        yantrik_trip::Found::NoDates(w) => Err(w.line),
        yantrik_trip::Found::NotATrip => Err("that names no trip".into()),
    }
}

fn write(path: String, w: usize, h: usize, rgba: &[u8]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(&rgba.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>()).unwrap();
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut flag = |name: &str| a.iter().position(|x| x == name).and_then(|i| (i + 1 < a.len()).then(|| { a.remove(i); a.remove(i) }));
    let (records, say, film, every) = (flag("--records"), flag("--say"), flag("--film"), flag("--every"));
    let from_file = records.is_some();
    if film.is_some() && !from_file {
        eprintln!("--film needs --records <file.json>: the film is of the person's own trip");
        std::process::exit(2);
    }
    let found = match records.map(|r| from_records(&r, say)) {
        Some(Ok(t)) => Some(t),
        Some(Err(why)) => {
            eprintln!("no trip: {why}");
            std::process::exit(1);
        }
        None => None,
    };
    let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    // With `--film` the folder is the film's, and what follows it is the size.
    let (folder, at) = match &film {
        Some(f) => (f.clone(), 0),
        None => (a.first().cloned().unwrap_or_else(|| "out".into()), 1),
    };
    let (w, h, grains) = (n(at, 1280), n(at + 1, 800), n(at + 2, 20_000));
    if let (Some(_), Some((picture, found, said))) = (&film, &found) {
        let every = every.and_then(|e| e.parse().ok()).filter(|e| *e > 0).unwrap_or(1);
        let material = film::Material { said: said.clone(), found: found.clone(), picture: picture.clone() };
        film::run(&folder, &material, &day(), (w, h, grains), every);
        return;
    }
    let the_trip = found.map_or_else(trip, |(picture, _, _)| picture);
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
                river.go(&mut stage, Scene::trip(the_trip.clone()), &day, eye, t, 2)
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
    // With a records file, a third row: the trip those records make, at rest, with the eye at the start, a third of the way, two
    // thirds, and at the end.
    let mut more: Vec<Vec<u8>> = Vec::new();
    if from_file {
        let rest = Stage::new(Scene::trip(the_trip.clone()));
        for at in [0.0f32, 0.35, 0.65, 1.0] {
            let mut p = vec![0; w * h * 4];
            river.draw_scene(&rest, &day, Eye::on(at * 1439.0), t, &mut p);
            write(format!("{folder}/records-{:03}.ppm", (at * 100.0) as u32), w, h, &p);
            more.push(p);
        }
    }
    let rows = if from_file { 3 } else { 2 };
    let eight: Vec<&Vec<u8>> = eight.into_iter().chain(more.iter()).collect();
    let (tw, th) = (w / 3, h / 3);
    let mut sheet = vec![255u8; tw * 4 * th * rows * 4];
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
    write(format!("{folder}/sheet.ppm"), tw * 4, th * rows, &sheet);
    // How long one picture takes while the light is in flight, and at rest.
    let mut flight = Stage::new(Scene::river());
    river.go(&mut flight, Scene::trip(the_trip.clone()), &day, eye, t, 5);
    let mut time = |stage: &Stage| {
        let mut ms: Vec<f32> = (0..30).map(|i| { let s = std::time::Instant::now(); river.draw_scene(stage, &day, eye, t + i as f32 * 0.04, &mut out); s.elapsed().as_secs_f32() * 1000.0 }).collect();
        ms.sort_by(f32::total_cmp);
        ms[15]
    };
    let (f, g) = (time(&flight), time(&Stage::new(Scene::river())));
    println!("{count} stills in {folder}; {w}x{h}, {grains} grains: median {f:.1} ms in flight, {g:.1} ms at rest");
}
