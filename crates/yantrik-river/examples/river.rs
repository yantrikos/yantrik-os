//! `river <folder> [w h grains quiet]`: four pictures of an invented day, busy or quiet, and how long one takes.
use std::io::Write;
use yantrik_river::*;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h, grains) = (n(1, 1280), n(2, 800), n(3, 60_000));
    let mut flow = [0.04f32; 96];
    for (q, f) in flow.iter_mut().enumerate() {
        let hour = q as f32 / 4.0;
        for (at, wide, much) in [(8.5f32, 0.8f32, 0.55f32), (10.5, 1.2, 0.95), (14.0, 1.6, 0.7), (17.0, 0.7, 0.4), (20.0, 1.0, 0.3)] {
            *f += much * (-((hour - at) / wide).powi(2)).exp();
        }
        *f = f.min(1.0) * if n(4, 0) == 1 { 0.12 } else { 1.0 };
    }
    let m = |hour: f32, kind, waits| Moment { at: hour * 60.0, kind, waits };
    let day = Day {
        now: 15.0 * 60.0,
        flow,
        moments: vec![
            m(8.6, Kind::Mail, false),
            m(10.0, Kind::Meeting, false),
            m(11.4, Kind::Made, false),
            m(13.8, Kind::Promise, true),
            m(17.0, Kind::Meeting, false),
            m(19.5, Kind::Promise, false),
        ],
    };
    let mut river = River::new(w, h, grains);
    let mut out = vec![0; w * h * 4];
    for (i, hour) in [15.0f32, 11.0, 13.8, 18.0].into_iter().enumerate() {
        let mut eye = Eye::on(hour * 60.0);
        if i == 2 {
            eye.distance = 3.4;
        }
        river.draw(&day, eye, 4.0 + i as f32, &mut out);
        let mut f = std::fs::File::create(format!("{}/river{i}.ppm", a[0])).unwrap();
        write!(f, "P6\n{w} {h}\n255\n").unwrap();
        f.write_all(&out.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<_>>()).unwrap();
    }
    let mut times: Vec<f32> = (0..60)
        .map(|i| {
            let t = std::time::Instant::now();
            river.draw(&day, Eye::on(900.0 - i as f32), i as f32 / 30.0, &mut out);
            t.elapsed().as_secs_f32() * 1000.0
        })
        .collect();
    times.sort_by(f32::total_cmp);
    println!("{w}x{h}, {grains} grains: median {:.1} ms, slowest {:.1} ms", times[30], times[59]);
}
