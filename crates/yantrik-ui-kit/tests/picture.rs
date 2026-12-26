//! `yantrik_ui_kit::picture` against Slint's real software renderer (#2004). Its own test binary: it sets Slint's platform.
#[path = "common/ways.rs"]
mod ways;

use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use ways::{drop_alpha, image, premultiply, Way};
use yantrik_ui_kit::picture::{hand_over, prepare, Prepared};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use std::rc::Rc;

#[test]
fn dropping_the_alpha_keeps_the_colour() {
    assert_eq!(drop_alpha(&[1, 2, 3, 255, 4, 5, 6, 7]), vec![1, 2, 3, 4, 5, 6]);
    assert!(drop_alpha(&[]).is_empty());
}

#[test]
fn premultiplying_scales_the_colour_by_the_alpha() {
    assert_eq!(premultiply(&[200, 100, 50, 255]), vec![200, 100, 50, 255]);
    assert_eq!(premultiply(&[200, 100, 50, 0]), vec![0, 0, 0, 0]);
    let half = premultiply(&[200, 100, 50, 128]);
    assert_eq!(half[3], 128);
    assert!((half[0] as i32 - 100).abs() <= 1 && (half[1] as i32 - 50).abs() <= 1 && (half[2] as i32 - 25).abs() <= 1, "{half:?}");
}

#[test]
fn prepared_is_opaque_only_when_every_alpha_is_255() {
    assert!(matches!(prepare(&[1, 2, 3, 255], 1, 1), Prepared::Opaque(_)));
    assert!(matches!(prepare(&[1, 2, 3, 254], 1, 1), Prepared::Straight(_)));
}

#[test]
#[should_panic(expected = "bytes of RGBA")]
fn a_wrong_length_is_not_a_black_picture() {
    prepare(&[1, 2, 3, 255, 4, 5, 6, 255], 2, 2);
}

#[test]
fn prepared_can_cross_threads() {
    fn send<T: Send>(_: &T) {}
    send(&prepare(&[1, 2, 3, 255], 1, 1));
}

#[test]
fn each_way_keeps_the_size() {
    let rgba = vec![9u8; 5 * 3 * 4];
    for way in [Way::Straight, Way::Premultiplied, Way::Opaque] {
        let size = image(&rgba, 5, 3, way).size();
        assert_eq!((size.width, size.height), (5, 3), "{way:?}");
    }
}

struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

slint::slint! {
    export component Probe inherits Window {
        in property <image> picture;
        Rectangle { background: #123456; }
        Image { width: parent.width; height: parent.height; source: root.picture; image-fit: fill; }
    }
}

/// What the real software renderer puts on a `w` x `h` window when the picture is `image`: the bytes of its buffer.
fn painted(image: Image, w: u32, h: u32) -> Vec<u8> {
    thread_local!(static WINDOW: Rc<MinimalSoftwareWindow> = {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Headless(window.clone()))).ok();
        window
    });
    let window = WINDOW.with(|w| w.clone());
    window.set_size(slint::PhysicalSize::new(w, h));
    let probe = Probe::new().unwrap();
    probe.set_picture(image);
    probe.show().unwrap();
    let mut frame = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    window.request_redraw();
    window.draw_if_needed(|r| {
        r.render(frame.make_mut_slice(), w as usize);
    });
    frame.as_bytes().to_vec()
}

fn sample(w: u32, h: u32, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut v = Vec::new();
    for y in 0..h {
        for x in 0..w {
            v.extend_from_slice(&[(x * 7 + y) as u8, (y * 5) as u8, (x * 3 + y * 11) as u8, alpha(x, y)]);
        }
    }
    v
}

#[test]
fn an_opaque_picture_is_painted_the_same_in_every_way() {
    let (w, h) = (48, 32);
    let rgba = sample(w, h, |_, _| 255);
    let straight = painted(image(&rgba, w, h, Way::Straight), w, h);
    assert_eq!(painted(image(&rgba, w, h, Way::Opaque), w, h), straight, "opaque");
    assert_eq!(painted(image(&rgba, w, h, Way::Premultiplied), w, h), straight, "premultiplied");
    assert_eq!(painted(hand_over(&rgba, w, h), w, h), straight, "hand_over");
}

#[test]
fn an_opaque_picture_is_painted_the_same_when_it_is_scaled() {
    let (w, h) = (32, 20);
    let rgba = sample(w, h, |_, _| 255);
    let straight = painted(image(&rgba, w, h, Way::Straight), 64, 40);
    assert_eq!(painted(hand_over(&rgba, w, h), 64, 40), straight);
}

#[test]
fn a_picture_with_a_see_through_corner_is_painted_as_it_was() {
    let (w, h) = (48, 32);
    let rgba = sample(w, h, |x, y| if x < 8 && y < 8 { 90 } else { 255 });
    assert!(matches!(prepare(&rgba, w, h), Prepared::Straight(_)));
    assert_eq!(painted(hand_over(&rgba, w, h), w, h), painted(image(&rgba, w, h, Way::Straight), w, h));
}
