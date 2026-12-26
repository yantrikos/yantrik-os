//! `cargo run --release -p yantrik-resident --example measure`: how much of one core the picture costs while it moves
//! (24 a second for the river while travelling, 10 while it drifts; a land, a trip, is drawn 20 a second while it moves and 8 while it
//! drifts, the model's own `period_ms`; 1280 x 800), where one picture's time goes (`parts`) and while it is still. It drives the real model's drawing, with an invented day that
//! exists only in this measurement and is never in the app.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yantrik_resident::model::{Link, Model};
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_resident_wire::trip::{NothingShown, PlaceLine, ThingLine, TripShown};
use yantrik_river::{Day, Kind, Moment};

fn cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    let ticks: f64 = f.get(11).and_then(|v| v.parse().ok()).unwrap_or(0.0) + f.get(12).and_then(|v| v.parse().ok()).unwrap_or(0.0);
    ticks / 100.0
}

fn main() {
    // What the app writes to the shell is looked at only for the number of its last look: the answers carry it back.
    let look = Arc::new(AtomicU64::new(0));
    let wrote = look.clone();
    let mut m = Model::new(
        Link::Waiting,
        Arc::new(move |line: String| {
            if let Some(n) = line.split("\"look\":").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|d| d.parse().ok()) {
                wrote.store(n, Ordering::SeqCst);
            }
        }),
    );
    m.set_size(1280, 800);
    m.heard(Heard::Day(Frame {
        seq: 1,
        day: Day { now: 900.0, flow: [0.5; 96], moments: (0..12).map(|i| Moment { at: 100.0 + i as f32 * 110.0, kind: Kind::Meeting, waits: i % 4 == 0 }).collect() },
        lines: vec![String::new(); 12],
        names: (0..12).map(|i| format!("Knot {i}")).collect(),
        ends: vec![None; 12],
        carried: vec![false; 12],
        more: vec![String::new(); 12],
        opens: (0..12).collect(),
        openable: vec![true; 12],
        unreadable: vec![],
        summary: String::new(),
        reduce_motion: false,
    }));
    let run = |label: &str, fps: u32, seconds: u64, m: &mut Model| {
        let (c0, t0) = (cpu_seconds(), Instant::now());
        let mut next = Instant::now();
        while t0.elapsed() < Duration::from_secs(seconds) {
            m.advance(1.0 / fps as f32);
            m.draw();
            // The picture is handed to the window: one copy of the pixels, as the view does.
            std::hint::black_box(m.pixels().to_vec());
            next += Duration::from_micros(1_000_000 / fps as u64);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        let used = (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0;
        println!("{label}: {used:.1}% of one core ({} grains)", m.grains());
    };
    // Travelling: the person steps the eye, 24 a second. Then it only drifts, 10 a second, until a minute has passed.
    m.key("left", false);
    run("travelling, 24 a second", 24, 8, &mut m);
    m.idle_for(5.0);
    run("drifting, 10 a second", 10, 8, &mut m);
    // The light changing shape (#1985), through the real asking: the person types and presses Enter, the light gathers, and when
    // the answer is "nothing" it flows home. A flight after a flight, 24 a second, with nothing in between.
    let asked = look.clone();
    let nothing = || Heard::Nothing(NothingShown { look: asked.load(Ordering::SeqCst), seq: 1, line: "I found no dates for Goa.".into(), things: vec![] });
    let (c0, t0) = (cpu_seconds(), Instant::now());
    let (mut next, mut flights) = (Instant::now(), 0);
    while t0.elapsed() < Duration::from_secs(10) {
        if !m.flying() && !m.looking() {
            m.text("g");
            m.key("enter", false);
            m.heard(nothing());
            flights += 1;
        }
        let period = m.period_ms().unwrap_or(1000 / 24);
        m.advance(period as f32 / 1000.0);
        m.draw();
        std::hint::black_box(m.pixels().to_vec());
        next += Duration::from_millis(period);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    println!("changing shape, 24 a second: {:.1}% of one core ({} grains, {flights} asks)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0, m.grains());
    // The light becoming a place (#1985, part 1b): a trip the shell answered with (made up here, in this file only). Flights
    // from the river into the trip and back (24 a second, the picture the person travels in), then the land drifting by itself
    // (10 a second), with the names on it.
    let place = |n: &str, days, open| PlaceLine { name: n.into(), days, dates: "9 to 13 Jan".into(), home: false, open, more: 0 };
    let thing = |n: &str, kind: &str, moment, open| ThingLine { name: n.into(), kind: kind.into(), moment, open };
    let asked = look.clone();
    let answer = || {
        Heard::Trip(TripShown {
            look: asked.load(Ordering::SeqCst),
            seq: 1,
            name: "Lisbon".into(),
            sentence: "Ten days, five places.".into(),
            places: vec![place("Home", 1, 0), place("Lisbon", 5, 1), place("Sintra", 2, 2), place("Porto", 3, 3), place("Home again", 1, 4)],
            things: vec![thing("Flight", "file", 0.17, 5), thing("Packing list", "note", 0.30, 6), thing("Notes", "note", 0.42, 7), thing("Palace tickets", "file", 0.6, 8), thing("Train home", "file", 0.9, 9)],
            more_places: 0,
            more_things: 0,
        })
    };
    let (c0, t0) = (cpu_seconds(), Instant::now());
    let (mut next, mut flights) = (Instant::now(), 0);
    while t0.elapsed() < Duration::from_secs(14) {
        if !m.flying() && !m.looking() {
            if m.scene().land() > 0.0 {
                m.key("escape", false);
            } else {
                m.text("g");
                m.key("enter", false);
                m.heard(answer());
            }
            flights += 1;
        }
        let period = m.period_ms().unwrap_or(1000 / 24);
        m.advance(period as f32 / 1000.0);
        m.draw();
        std::hint::black_box(m.pixels().to_vec());
        next += Duration::from_millis(period);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    println!("flying into the trip and back, 24 a second for the river's part, 20 for the land's: {:.1}% of one core ({} grains, {flights} flights)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0, m.grains());
    while m.flying() || m.looking() {
        m.advance(0.1);
        m.draw();
    }
    if m.scene().land() == 0.0 {
        m.text("g");
        m.key("enter", false);
        m.heard(answer());
        while m.flying() || m.looking() || m.scene().land() == 0.0 {
            m.advance(0.1);
            m.draw();
        }
    }
    let on_land = m.scene().land() > 0.0;
    m.idle_for(5.0);
    run("drifting over the land, 8 a second", 8, 8, &mut m);
    println!("(the scene is a land: {on_land}; {} names on it)", m.labels().len());
    m.key("right", false);
    run("travelling along the trip, 20 a second", 20, 8, &mut m);
    m.idle_for(100.0);
    let (c0, t0) = (cpu_seconds(), Instant::now());
    std::thread::sleep(Duration::from_secs(4));
    println!("still: {:.2}% of one core (no timer, no drawing)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0);
    parts();
}

/// Where one picture's time goes, 1280 by 800 with 20 000 grains, in milliseconds of one core (the picture is drawn into a kept buffer):
/// what does not depend on the grains (the soft light at a quarter size, and developing the picture into pixels), the grains' own
/// places, and drawing them.
fn parts() {
    use yantrik_river::{Eye, River, Scene, Stage, Thing, Trip};
    let (w, h) = (1280, 800);
    let mut flow = [0.3f32; 96];
    flow[40] = 0.9;
    let day = Day { now: 900.0, flow, moments: (0..12).map(|i| Moment { at: 100.0 + i as f32 * 110.0, kind: Kind::Meeting, waits: i % 4 == 0 }).collect() };
    let trip = Trip::new(vec![1.0, 5.0, 2.0, 3.0, 1.0], vec![Thing { at: 0.2, note: true }, Thing { at: 0.5, note: false }, Thing { at: 0.7, note: true }]);
    let (land, river) = (Stage::new(Scene::trip(trip)), Stage::new(Scene::river()));
    let mut out = vec![0u8; w * h * 4];
    let each = |f: &mut dyn FnMut(usize)| {
        let (c0, n) = (cpu_seconds(), 60);
        (0..n).for_each(|i| f(i));
        (cpu_seconds() - c0) * 1000.0 / n as f64
    };
    for (what, stage) in [("land", &land), ("river", &river)] {
        let mut fixed = River::new(w, h, 1);
        let mut full = River::new(w, h, 20_000);
        let eye = Eye::on(if what == "land" { 0.0 } else { 900.0 });
        let none = each(&mut |i| fixed.draw_scene(stage, &day, eye, 4.0 + i as f32 * 0.05, &mut out));
        let all = each(&mut |i| full.draw_scene(stage, &day, eye, 4.0 + i as f32 * 0.05, &mut out));
        let wants = each(&mut |i| {
            std::hint::black_box(full.wants(stage, &day, eye, 4.0 + i as f32 * 0.05));
        });
        println!("parts, {what}: {all:.1} ms a picture = {none:.1} that no grain changes (soft light, developing) + {:.1} for the 20 000 grains, of which {wants:.1} is working out where each is", all - none);
    }
    let src = vec![7u8; w * h * 4];
    let copy = each(&mut |_| {
        std::hint::black_box(src.to_vec());
    });
    println!("parts: copying the picture to the window: {copy:.2} ms");
}
