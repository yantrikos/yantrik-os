//! The preview mode (debug builds, or `--features preview`): `YANTRIK_SWITCHER_PREVIEW=dir`
//! renders a synthetic four-window session off-screen, writes a still and prints frame times. It
//! never touches real windows or the compositor.

use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use super::{fill, model, Bgra, Rails, Session, SwitcherView, APPEAR, DESIGN, GLIDE_SCALE, STIFFNESS};

/// A window's picture for the preview: a title bar, a sidebar and a few lines, in one hue, at
/// `w` x `h` (premultiplied, opaque).
fn sample_picture(w: u32, h: u32, hue: [u8; 3]) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let px = buf.make_mut_slice();
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let mut c = [(hue[0] as f32 * (0.35 + 0.3 * v)) as u8, (hue[1] as f32 * (0.35 + 0.3 * v)) as u8, (hue[2] as f32 * (0.35 + 0.3 * v)) as u8];
            if y < h / 14 {
                c = [24, 32, 46];
            } else if u < 0.2 {
                c = [20, 28, 40];
            } else if (y * 20 / h) % 3 == 1 && u > 0.26 && u < 0.26 + 0.5 * (1.0 - ((y * 20 / h) % 7) as f32 / 9.0) && y > h / 6 {
                c = [235, 240, 248];
            }
            px[(y * w + x) as usize] = Rgba8Pixel { r: c[0], g: c[1], b: c[2], a: 255 };
        }
    }
    Image::from_rgba8_premultiplied(buf)
}

/// Render a four-window session at 1280x800 off-screen, write `four-windows.ppm` into `dir`, and
/// print what each kind of frame costs: the first (cold) one, a snapped selection with its
/// pictures cached, and a half-size glide frame. The times are of this machine and this build.
pub fn run(window: &Rc<MinimalSoftwareWindow>, view: &SwitcherView, dir: &std::path::Path) {
    let (w, h) = (DESIGN.0 as u32, DESIGN.1 as u32);
    // 14:30 on the session's clock; Notes was in use 4 minutes ago, the terminal an hour and a
    // half ago, the browser has no known time, and the editor was last used the day before.
    let mut s = Session::new(1, 14.0 * 60.0 + 30.0);
    let win = |id: u32, app: &str, title: &str, idle: u32| model::Window {
        id,
        app_id: app.into(),
        title: title.into(),
        workspace: "Workspace 1".into(),
        current_workspace: true,
        minimized: false,
        focused_at_start: id == 1,
        idle_ms: idle,
    };
    s.windows = vec![
        win(1, "yantrik-notes", "Garden irrigation plan", 4 * 60_000),
        win(2, "yantrik-terminal", "Terminal", 90 * 60_000),
        win(3, "chromium", "Aster Valley weather - Chromium", 0),
        win(4, "yantrik-editor", "handover.md - Editor", 17 * 3_600_000),
    ];
    s.pictures.insert(1, (sample_picture(640, 400, [70, 120, 190]), (640, 400)));
    s.pictures.insert(2, (sample_picture(640, 360, [60, 150, 110]), (640, 360)));
    s.pictures.insert(3, (sample_picture(640, 400, [190, 120, 70]), (640, 400)));
    s.pictures.insert(4, (sample_picture(500, 400, [150, 100, 180]), (500, 400)));
    s.selected = Some(1);
    s.shown = true;
    s.place_springs();
    window.set_size(slint::PhysicalSize::new(w, h));
    let mut rails = Rails::default();
    let mut pixels = vec![Bgra::default(); (w * h) as usize];
    let mut render = |s: &mut Session, w: u32, h: u32, gliding: bool, pixels: &mut Vec<Bgra>| -> f64 {
        let t = std::time::Instant::now();
        fill(view, s, w, h, gliding, &mut rails);
        window.set_size(slint::PhysicalSize::new(w, h));
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            r.render(pixels, w as usize);
        });
        t.elapsed().as_secs_f64() * 1000.0
    };
    let cold = render(&mut s, w, h, false, &mut pixels);
    // Selection moves to window 2 (a snap: the list is laid out and painted once).
    let mut snaps = Vec::new();
    for k in 0..24 {
        let id = (k % 4 + 1) as u32;
        s.shown = false;
        s.select(id);
        s.caption_t = f32::MAX;
        snaps.push(render(&mut s, w, h, false, &mut pixels));
    }
    // The front card the picture of, then the still we keep: window 1 selected again.
    s.select(1);
    render(&mut s, w, h, false, &mut pixels);
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in &pixels {
        ppm.extend_from_slice(&[p.r, p.g, p.b]);
    }
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join("four-windows.ppm");
    match std::fs::write(&path, ppm) {
        Ok(()) => println!("wrote {}", path.display()),
        Err(e) => eprintln!("could not write {}: {e}", path.display()),
    }
    // A glide frame: half size, cards between places.
    s.shown = true;
    s.select(2);
    s.animating = true;
    let mut glides = Vec::new();
    for _ in 0..24 {
        for sp in s.springs.values_mut() {
            sp.step(0.016, STIFFNESS, APPEAR, 4);
        }
        s.marker.step(0.016);
        s.caption_t = (s.caption_t + 0.016).min(1.0);
        let mut half = vec![Bgra::default(); ((w / 2) * (h / 2)) as usize];
        glides.push(render(&mut s, w / GLIDE_SCALE, h / GLIDE_SCALE, true, &mut half));
    }
    let stats = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        (v[0], v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1])
    };
    let (a, b, c, d) = stats(&mut snaps);
    println!("cold full frame (first, fonts warm): {cold:.2} ms");
    println!("snapped selection, full {w}x{h}, whole repaint, n=24: min {a:.2} median {b:.2} p95 {c:.2} max {d:.2} ms");
    let (a, b, c, d) = stats(&mut glides);
    println!("glide frame, {}x{} (half), n=24: min {a:.2} median {b:.2} p95 {c:.2} max {d:.2} ms", w / 2, h / 2);
}

