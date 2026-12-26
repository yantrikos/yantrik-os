//! `install <folder> [name] [w h]`: an install of about 90 seconds played through the installer's own light (#1989, #1990), and
//! twelve stills of it by time on one page (`sheet.ppm`, with the time and the percentage of each in `labels.txt`), so that the
//! pauses and the jumps are seen as they are met.
//!
//! The pace is the one #1990 measured: 20 % at 10 s, 55 % at 50 s, 75 % at 60 s, 93 % at 65 s, 100 % at 90 s, the installer's
//! percentage going up by whole numbers between those points. Everything else is `Light`, exactly as the installer's thread
//! calls it, twelve pictures a second.
use std::io::Write;
use yantrik_install_light::arrange::TITLE_AT;
use yantrik_install_light::{Light, FRAMES_A_SECOND};

/// The installer's percentage at `t` seconds: straight lines between the points of the pace, whole numbers.
fn percent(t: f32) -> i32 {
    const AT: [(f32, f32); 7] = [(0.0, 0.0), (10.0, 20.0), (50.0, 55.0), (60.0, 75.0), (65.0, 93.0), (90.0, 100.0), (1e9, 100.0)];
    let k = AT.windows(2).position(|p| t < p[1].0).unwrap_or(AT.len() - 2);
    let (a, b) = (AT[k], AT[k + 1]);
    (a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0)) as i32
}

fn write(path: String, w: usize, h: usize, rgb: &[u8]) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    f.write_all(rgb).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let folder = a.first().cloned().unwrap_or_else(|| "out".into());
    let typed = a.get(1).cloned().unwrap_or_else(|| "Maya".into());
    let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h) = (n(2, 1280), n(3, 800));
    // Where the pauses and the jumps are: just before and just after the turns of the pace, the swell and the end.
    let times = [4.0f32, 10.0, 25.0, 45.0, 50.0, 55.0, 60.0, 64.0, 68.0, 80.0, 90.0, 93.0];
    std::fs::create_dir_all(&folder).unwrap();
    let mut light = Light::new(&typed, w, h, false);
    let (mut stills, mut labels) = (vec![], vec![]);
    let dt = 1.0 / FRAMES_A_SECOND;
    let last = times[times.len() - 1];
    let mut k = 0usize;
    loop {
        let t = k as f32 * dt;
        let p = percent(t);
        let picture = light.frame(dt, p, false);
        if let Some(i) = times.iter().position(|&s| (t - s).abs() < dt / 2.0) {
            let rgb: Vec<u8> = picture.chunks_exact(4).flat_map(|c| [c[0], c[1], c[2]]).collect();
            // The line under the name is the screen's text, not the picture's: said here beside the still.
            labels.push(format!("{:>2} s  {}%  written {:.0}%  {}  {}", times[i] as i32, p, light.written() * 100.0, light.title(), light.line()));
            write(format!("{folder}/{i:02}-{:03}s.ppm", t.round() as i32), w, h, &rgb);
            stills.push(rgb);
        }
        k += 1;
        if t > last {
            break;
        }
    }
    let (tw, th) = (w / 3, h / 3);
    let mut sheet = vec![255u8; tw * 4 * th * 3 * 3];
    for (i, p) in stills.iter().enumerate() {
        let (ox, oy) = ((i % 4) * tw, (i / 4) * th);
        for y in 0..th {
            for x in 0..tw {
                for c in 0..3 {
                    let mut sum = 0u32;
                    for dy in 0..3 {
                        for dx in 0..3 {
                            sum += p[((y * 3 + dy) * w + x * 3 + dx) * 3 + c] as u32;
                        }
                    }
                    sheet[((oy + y) * tw * 4 + ox + x) * 3 + c] = (sum / 9) as u8;
                }
            }
        }
    }
    // Where the words begin (round 5): a thin magenta line at 0.80 of the height on each still, the screen's text is under it.
    for i in 0..stills.len() {
        let (ox, oy) = ((i % 4) * tw, (i / 4) * th);
        let y = oy + (TITLE_AT * th as f32) as usize;
        for x in 0..tw {
            sheet[(y * tw * 4 + ox + x) * 3..][..3].copy_from_slice(&[255, 0, 200]);
        }
    }
    write(format!("{folder}/sheet.ppm"), tw * 4, th * 3, &sheet);
    std::fs::write(format!("{folder}/labels.txt"), labels.join("\n")).unwrap();
    println!("{folder}: {} stills, sheet.ppm and labels.txt", stills.len());
}
