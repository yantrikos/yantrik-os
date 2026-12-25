//! `cargo run --release -p yantrik-resident --example measure`: how much of one core the picture costs while it moves
//! (24 a second while travelling, 10 while it drifts; 1280 x 800) and while it is still. It drives the real model's drawing, with an invented day that
//! exists only in this measurement and is never in the app.
use std::sync::Arc;
use std::time::{Duration, Instant};
use yantrik_resident::model::{Link, Model};
use yantrik_resident_wire::reader::{Frame, Heard};
use yantrik_resident::TripNames;
use yantrik_river::{Day, Kind, Moment, Thing, Trip};

fn cpu_seconds() -> f64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let after = stat.rsplit(')').next().unwrap_or("");
    let f: Vec<&str> = after.split_whitespace().collect();
    let ticks: f64 = f.get(11).and_then(|v| v.parse().ok()).unwrap_or(0.0) + f.get(12).and_then(|v| v.parse().ok()).unwrap_or(0.0);
    ticks / 100.0
}

fn main() {
    let mut m = Model::new(Link::Waiting, Arc::new(|_| {}));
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
    // The light changing shape (#1985): the scenes switched on for this measurement, a flight after a flight, 24 a second,
    // from the river to the gathering and back, with nothing in between.
    m.set_scenes(true);
    m.key("home", false);
    let (c0, t0) = (cpu_seconds(), Instant::now());
    let (mut next, mut flights) = (Instant::now(), 0);
    while t0.elapsed() < Duration::from_secs(8) {
        if !m.flying() {
            m.key(if flights % 2 == 0 { "g" } else { "b" }, false);
            flights += 1;
        }
        m.advance(1.0 / 24.0);
        m.draw();
        std::hint::black_box(m.pixels().to_vec());
        next += Duration::from_micros(1_000_000 / 24);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    println!("changing shape, 24 a second: {:.1}% of one core ({} grains, {flights} flights)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0, m.grains());
    // The light becoming a place (#1985, part 1b): a made-up trip that exists only in this measurement. Flights from the
    // river into the trip and back (24 a second, the picture the person travels in), then the land drifting by itself
    // (10 a second), with the names on it.
    let thing = |at, note| Thing { at, note };
    let trip = Trip::new(vec![1.0, 5.0, 1.6, 2.6, 1.0], vec![thing(0.17, false), thing(0.30, true), thing(0.42, true), thing(0.60, true), thing(0.90, false)]);
    let names = TripNames {
        places: ["Home", "Lisbon", "Sintra", "Porto", "Home again"].iter().map(|n| (n.to_string(), "9 to 13 Jan".to_string())).collect(),
        things: ["Flight", "Packing list", "Notes", "Palace tickets", "Train home"].iter().map(|n| n.to_string()).collect(),
    };
    m.set_trip(Some((trip, names)));
    m.key("home", false);
    let (c0, t0) = (cpu_seconds(), Instant::now());
    let (mut next, mut flights) = (Instant::now(), 0);
    while t0.elapsed() < Duration::from_secs(12) {
        if !m.flying() {
            m.key(if flights % 2 == 0 { "t" } else { "b" }, false);
            flights += 1;
        }
        m.advance(1.0 / 24.0);
        m.draw();
        std::hint::black_box(m.pixels().to_vec());
        next += Duration::from_micros(1_000_000 / 24);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    println!("flying into the trip and back, 24 a second: {:.1}% of one core ({} grains, {flights} flights)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0, m.grains());
    while m.flying() {
        m.advance(0.1);
        m.draw();
    }
    if m.scene().land() == 0.0 {
        m.key("t", false);
        while m.flying() || m.scene().land() == 0.0 {
            m.advance(0.1);
            m.draw();
        }
    }
    let on_land = m.scene().land() > 0.0;
    m.idle_for(5.0);
    run("drifting over the land, 10 a second", 10, 8, &mut m);
    println!("(the scene is a land: {on_land}; {} names on it)", m.labels().len());
    m.key("right", false);
    run("travelling along the trip, 24 a second", 24, 8, &mut m);
    m.set_scenes(false);
    m.idle_for(100.0);
    let (c0, t0) = (cpu_seconds(), Instant::now());
    std::thread::sleep(Duration::from_secs(4));
    println!("still: {:.2}% of one core (no timer, no drawing)", (cpu_seconds() - c0) / t0.elapsed().as_secs_f64() * 100.0);
}
