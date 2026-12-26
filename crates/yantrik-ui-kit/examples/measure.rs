//! `cargo run --release -p yantrik-ui-kit --example measure [-- WIDTH HEIGHT FRAMES]` (#2004): what one full-window picture
//! costs, in milliseconds a picture, through Slint's real software renderer (`MinimalSoftwareWindow`, no window, no
//! graphics card), for each way of handing it over. A picture is "made" by the program (copied or converted from the bytes
//! a drawing leaves) and "painted" by the renderer into a buffer; the two are timed apart and together. The picture is the
//! river's kind: opaque, smooth, as large as the window unless a row says otherwise.
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel};
use slint::platform::{Platform, WindowAdapter};
use slint::Rgb8Pixel;
use std::rc::Rc;
use std::time::Instant;
use yantrik_ui_kit::picture::hand_over;

#[path = "../tests/common/ways.rs"]
mod ways;
use ways::{image, Way};

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

slint::slint! {
    // What is around the picture in Resident and in the installer: a gradient for legibility, a clock, a sentence; and under
    // it, the installer's glow (a full-window radial gradient, installer.slint) when `glow` is set.
    export component Scene inherits Window {
        in property <image> picture;
        in property <bool> above;
        in property <bool> glow;
        if root.glow: Rectangle {
            width: 100%; height: 100%;
            background: @radial-gradient(circle, #e8a33d11 0%, #0b0d1200 55%);
        }
        Image { width: parent.width; height: parent.height; source: root.picture; image-fit: fill; }
        if root.above: Rectangle {
            y: parent.height - 220px; height: 220px; width: parent.width;
            background: @linear-gradient(180deg, #00000000, #000000cc);
        }
        if root.above: Text { x: 48px; y: 40px; text: "14:32"; font-size: 64px; color: #f4efe6; }
        if root.above: Text { x: 48px; y: parent.height - 120px; text: "Three things today, the first at ten"; font-size: 28px; color: #f4efe6; }
    }
}

fn river(w: u32, h: u32, phase: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, t) = (x as f32 / w as f32, y as f32 / h as f32);
            let wave = ((u * 9.0 + phase as f32 * 0.05).sin() * 0.5 + 0.5) * (1.0 - (t - 0.5).abs() * 1.6).max(0.0);
            v.extend_from_slice(&[(10.0 + 200.0 * wave) as u8, (14.0 + 150.0 * wave) as u8, (30.0 + 90.0 * wave) as u8, 255]);
        }
    }
    v
}

struct Row {
    label: String,
    make: f64,
    paint: f64,
}

/// One picture handed over `frames` times and painted into a `W x H` buffer of pixels `P` each time, as the app does it
/// (a new picture every frame, so the renderer repaints all of it).
fn run<P: TargetPixel + Default + Clone>(window: &Rc<MinimalSoftwareWindow>, scene: &Scene, source: &[u8], (pw, ph): (u32, u32), way: Option<Way>, frames: u32, size: (u32, u32)) -> (f64, f64) {
    let mut target = vec![P::default(); (size.0 * size.1) as usize];
    let (mut make, mut paint) = (0.0, 0.0);
    for f in 0..frames + 3 {
        let t0 = Instant::now();
        let picture = match way {
            Some(way) => image(source, pw, ph, way),
            None => hand_over(source, pw, ph),
        };
        let t1 = Instant::now();
        scene.set_picture(picture);
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut target, size.0 as usize);
        });
        let t2 = Instant::now();
        if f >= 3 {
            make += (t1 - t0).as_secs_f64();
            paint += (t2 - t1).as_secs_f64();
        }
    }
    std::hint::black_box(&target);
    (make * 1000.0 / frames as f64, paint * 1000.0 / frames as f64)
}

fn main() {
    let arg = |i: usize, d: u32| std::env::args().nth(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h, frames) = (arg(1, 1280), arg(2, 800), arg(3, 60));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    window.set_size(slint::PhysicalSize::new(w, h));
    let scene = Scene::new().unwrap();
    scene.show().unwrap();
    let full = river(w, h, 0);
    let half = river(w / 2, h / 2, 0);
    let ways = [
        ("from_rgba8 (today)", Some(Way::Straight)),
        ("from_rgba8_premultiplied", Some(Way::Premultiplied)),
        ("from_rgb8", Some(Way::Opaque)),
        ("picture::hand_over", None),
    ];
    println!("{w} x {h}, {frames} pictures a row, milliseconds a picture: make = bytes to Image, paint = Slint's software renderer\n");
    let mut rows: Vec<(String, Vec<Row>)> = Vec::new();
    for (scenery, above, glow) in [
        ("picture alone", false, false),
        ("picture, gradient and two texts above", true, false),
        ("installer's light: glow under, picture, two texts (as it was)", true, true),
        ("installer's light: picture, two texts (glow not drawn)", true, false),
    ] {
        scene.set_above(above);
        scene.set_glow(glow);
        for (target, which) in [("Rgb8Pixel", 0), ("PremultipliedRgbaColor", 1)] {
            for (source, dims, what) in [(&full, (w, h), "picture = window"), (&half, (w / 2, h / 2), "picture = half the window, scaled up")] {
                let mut list = Vec::new();
                for (name, way) in ways {
                    let (make, paint) = match which {
                        0 => run::<Rgb8Pixel>(&window, &scene, source, dims, way, frames, (w, h)),
                        _ => run::<PremultipliedRgbaColor>(&window, &scene, source, dims, way, frames, (w, h)),
                    };
                    list.push(Row { label: name.to_string(), make, paint });
                }
                rows.push((format!("{scenery} | target {target} | {what}"), list));
            }
        }
    }
    for (title, list) in rows {
        println!("{title}");
        for r in list {
            println!("    {:<26} make {:6.2}  paint {:6.2}  together {:6.2}", r.label, r.make, r.paint, r.make + r.paint);
        }
    }
    // Not here: the compositor's own share (the shell hands the buffer over; pixman or the GPU blits it) and the copy of
    // the window's buffer to the screen. This is only the renderer, which the issue named as the one to look at first.
}
