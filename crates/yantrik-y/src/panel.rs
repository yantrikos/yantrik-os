//! One layer-shell surface drawn by one Slint window onto `wl_shm`, with Slint's software
//! renderer. The seed, the grey line and the bubble are each a `Panel`.
//!
//! A frame is a fresh buffer of the surface's size, drawn whole and attached, and the buffer it
//! replaces is destroyed: these surfaces are small and change a few times in all, so there is no
//! pool of buffers to keep and no partial repaint to get wrong.

use std::rc::Rc;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
};
use slint::platform::{Platform, WindowAdapter};
use smithay_client_toolkit::{
    compositor::CompositorState,
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface},
        WaylandSurface,
    },
    shm::{raw::RawPool, Shm},
};
use wayland_client::{
    protocol::{wl_buffer, wl_output, wl_shm},
    QueueHandle,
};

use crate::App;

/// One pixel as the compositor takes it: wl_shm ARGB8888, little-endian (B, G, R, A),
/// premultiplied, so Slint paints straight into the shared buffer.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Bgra {
    b: u8,
    g: u8,
    r: u8,
    a: u8,
}

impl TargetPixel for Bgra {
    fn blend(&mut self, c: PremultipliedRgbaColor) {
        let k = (u8::MAX - c.alpha) as u16;
        self.r = (self.r as u16 * k / 255) as u8 + c.red;
        self.g = (self.g as u16 * k / 255) as u8 + c.green;
        self.b = (self.b as u16 * k / 255) as u8 + c.blue;
        self.a = (self.a as u16 + c.alpha as u16 - (self.a as u16 * c.alpha as u16) / 255) as u8;
    }
    fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Bgra { b, g, r, a: 255 }
    }
    fn background() -> Self {
        Bgra::default()
    }
}

/// Hands Slint the windows made up front, in order: the platform has no windowing system of its
/// own, so there is nothing for Slint to open, find or load.
pub struct Windows(pub std::cell::RefCell<std::collections::VecDeque<Rc<MinimalSoftwareWindow>>>);

impl Platform for Windows {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let w = self
            .0
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| slint::PlatformError::Other("no more windows were made".into()))?;
        Ok(w)
    }
}

/// The largest surface drawn, each side: a configure past it is the compositor's mistake.
pub const MOST: u32 = 4096;

pub struct Panel {
    pub layer: LayerSurface,
    pub window: Rc<MinimalSoftwareWindow>,
    /// The size the compositor configured, once it has.
    pub size: Option<(u32, u32)>,
    shown: Option<wl_buffer::WlBuffer>,
    namespace: &'static str,
    layer_name: &'static str,
}

/// Where a panel goes and how it behaves.
pub struct Placement {
    pub namespace: &'static str,
    pub layer: Layer,
    pub anchor: Anchor,
    /// top, right, bottom, left
    pub margin: (i32, i32, i32, i32),
    pub size: (u32, u32),
    pub keyboard: KeyboardInteractivity,
    /// The exclusive zone: 0 keeps clear of other surfaces' zones, -1 ignores them.
    pub zone: i32,
    /// Whether the pointer reaches it. A surface that takes no input leaves it to the window below.
    pub takes_pointer: bool,
}

fn layer_name(l: Layer) -> &'static str {
    match l {
        Layer::Background => "background",
        Layer::Bottom => "bottom",
        Layer::Top => "top",
        Layer::Overlay => "overlay",
        _ => "other",
    }
}

/// The width of the dock's Show-desktop strip (`desk` in `grounded_dock.slint`), which is
/// `Theme.dock-desk-strip` in `yantrik-design-tokens/slint/theme.slint`. A Rust copy: the tokens
/// are Slint-only. The grey line keeps clear of it.
pub const DESK_STRIP: i32 = 12;

/// How far the grey line is from the bottom edge.
pub const LINE_BOTTOM: i32 = 10;

/// The widest the line panel grows, and the room its text keeps on both sides.
pub const LINE_MOST_W: u32 = 300;
const LINE_PAD: u32 = 14;
/// The width one character of the 14 px interface face is given: wide, so a line is never clipped.
const LINE_CHAR_W: u32 = 8;
/// One text row's height, and the room above and below the rows. Two rows fill the bottom band
/// (64 px, less [`LINE_BOTTOM`]).
const LINE_ROW_H: u32 = 20;
const LINE_ROOM: u32 = 14;

/// The line panel's size for its text: as wide as the text needs, up to [`LINE_MOST_W`]; longer
/// text wraps to two rows and the panel grows to hold them. `None` when it needs more than two.
pub fn line_size_for(text: &str) -> Option<(u32, u32)> {
    let chars = text.chars().count() as u32;
    let one = chars * LINE_CHAR_W + 2 * LINE_PAD;
    if one <= LINE_MOST_W {
        return Some((one.max(120), LINE_ROW_H + LINE_ROOM + 10));
    }
    let per_row = (LINE_MOST_W - 2 * LINE_PAD) / LINE_CHAR_W;
    // Words wrap, so a row is a little short of full: ask for a row's worth of slack.
    let rows = (chars + per_row / 8).div_ceil(per_row);
    (rows <= 2).then_some((LINE_MOST_W, 2 * LINE_ROW_H + LINE_ROOM))
}

/// The grey line, in the bottom-right corner beside the Show-desktop strip and inside the bottom
/// dock band (64 px), below the floor of the approval cards. On the overlay layer, because the
/// shell's desktop is kept always on top and labwc draws that above the top layer. The zone is -1:
/// with 0 the dock's own zone pushes the line up by the dock's height, and its margins would no
/// longer count from the screen's edge.
pub fn line_placement(size: (u32, u32)) -> Placement {
    Placement {
        namespace: "yantrik-y-line",
        layer: Layer::Overlay,
        anchor: Anchor::BOTTOM | Anchor::RIGHT,
        margin: (0, DESK_STRIP + 8, LINE_BOTTOM, 0),
        size,
        keyboard: KeyboardInteractivity::None,
        zone: -1,
        takes_pointer: false,
    }
}

/// The bubble. It opens only over a non-private window, never the shell, so the top layer does.
pub fn bubble_placement(margin: (i32, i32, i32, i32), size: (u32, u32)) -> Placement {
    Placement {
        namespace: "yantrik-y-bubble",
        layer: Layer::Top,
        anchor: Anchor::TOP | Anchor::LEFT,
        margin,
        size,
        // On demand, never exclusive: the person pressed the key to type here, but clicking
        // another window takes the keys back to it, and Escape puts the bubble away.
        keyboard: KeyboardInteractivity::OnDemand,
        zone: 0,
        takes_pointer: true,
    }
}

impl Panel {
    pub fn new(
        compositor: &CompositorState,
        layer_shell: &LayerShell,
        qh: &QueueHandle<App>,
        window: Rc<MinimalSoftwareWindow>,
        output: Option<&wl_output::WlOutput>,
        p: &Placement,
    ) -> Panel {
        let surface = compositor.create_surface(qh);
        let layer =
            layer_shell.create_layer_surface(qh, surface, p.layer, Some(p.namespace), output);
        layer.set_anchor(p.anchor);
        layer.set_size(p.size.0, p.size.1);
        // Never makes room. 0 also keeps clear of other surfaces' zones; -1 (the seed) sits at
        // the very corner whatever else has claimed.
        layer.set_exclusive_zone(p.zone);
        layer.set_margin(p.margin.0, p.margin.1, p.margin.2, p.margin.3);
        layer.set_keyboard_interactivity(p.keyboard);
        if !p.takes_pointer {
            let none = compositor.wl_compositor().create_region(qh, ());
            layer.wl_surface().set_input_region(Some(&none));
            none.destroy();
        }
        layer.commit();
        Panel {
            layer,
            window,
            size: None,
            shown: None,
            namespace: p.namespace,
            layer_name: layer_name(p.layer),
        }
    }

    /// Whether a frame has been put on the surface yet.
    pub fn is_drawn(&self) -> bool {
        self.shown.is_some()
    }

    /// Ask for another size (and top margin): the compositor answers with a configure of that size,
    /// and the next draw is at it.
    pub fn resize(&self, w: u32, h: u32, top: i32, left: i32) {
        self.layer.set_size(w, h);
        self.layer.set_margin(top, 0, 0, left);
        self.layer.commit();
    }

    /// Draw the window as it is now and put it on the surface.
    pub fn draw(&mut self, shm: &Shm, qh: &QueueHandle<App>) {
        let Some((w, h)) = self
            .size
            .filter(|(w, h)| *w > 0 && *h > 0 && *w <= MOST && *h <= MOST)
        else {
            return;
        };
        let Some(len) = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
        else {
            return;
        };
        let Ok(mut pool) = RawPool::new(len, shm) else {
            return;
        };
        let buffer = pool.create_buffer(
            0,
            w as i32,
            h as i32,
            (w * 4) as i32,
            wl_shm::Format::Argb8888,
            (),
            qh,
        );
        {
            let bytes = pool.mmap();
            if bytes.len() < len {
                buffer.destroy();
                return;
            }
            // Safety: Bgra is four u8s with alignment 1, and the mapping holds at least `len`
            // bytes, which is w * h of them (checked above).
            let pixels: &mut [Bgra] = unsafe {
                std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<Bgra>(), len / 4)
            };
            self.window.set_size(slint::PhysicalSize::new(w, h));
            self.window.request_redraw();
            slint::platform::update_timers_and_animations();
            self.window.draw_if_needed(|renderer| {
                renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
                renderer.render(pixels, w as usize);
            });
        }
        if self.shown.is_none() {
            crate::info(format_args!(
                "panel {} configured and drawn: layer {} {w}x{h}",
                self.namespace, self.layer_name
            ));
        }
        let surface = self.layer.wl_surface();
        surface.attach(Some(&buffer), 0, 0);
        surface.damage_buffer(0, 0, w as i32, h as i32);
        surface.commit();
        if let Some(old) = self.shown.replace(buffer) {
            old.destroy();
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(b) = self.shown.take() {
            b.destroy();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_on_the_overlay_and_ignores_zones() {
        let line = line_placement((200, 40));
        assert_eq!(line.layer, Layer::Overlay);
        assert_eq!(line.zone, -1, "the dock's zone must not push the line up");
    }

    /// Where a bottom-anchored surface's top edge ends up on an output `h` tall when another
    /// surface (the dock) claims `dock` pixels at the bottom. A zone of 0 or more keeps clear of
    /// other surfaces' zones (the compositor shrinks its area); -1 ignores them and counts its
    /// margins from the screen's edge.
    fn top_edge(h: i32, p: &Placement, dock: i32) -> i32 {
        let floor = if p.zone >= 0 { h - dock } else { h };
        floor - p.margin.2 - p.size.1 as i32
    }

    #[test]
    fn the_line_is_inside_the_bottom_band_whatever_the_dock_claims() {
        let (h, dock) = (768, 64);
        let line = line_placement(LINE_SIZE);
        let top = top_edge(h, &line, dock);
        assert_eq!(top, h - LINE_BOTTOM - LINE_SIZE.1 as i32);
        assert!(
            top >= h - 64,
            "line top {top} is above the bottom 64 px band"
        );
        // The mistake this guards against: with zone 0 the dock pushes it up by its own height
        // (the 541 machine test saw H-118).
        let mut pushed = line_placement(LINE_SIZE);
        pushed.zone = 0;
        assert_eq!(top_edge(h, &pushed, dock), h - 118);
        // The line ignores zones, so it is placed by nothing but its own margins.
        assert!(line.zone < 0);
    }

    const LINE_SIZE: (u32, u32) = (300, 44);

    #[test]
    fn the_longest_line_fits_in_the_bottom_band() {
        let lines = [
            crate::flow::PRIVATE_LINE,
            crate::flow::PRIVATE_MODE_LINE,
            crate::flow::NOTHING_LINE,
            crate::refusal::NOT_PHYSICAL_LINE,
            "Let go of the Y first, then I'll look.",
            "Private mode is on, so I won't look at this window.",
            "The compositor didn't answer.",
            "I couldn't tell where the screen is.",
        ];
        for l in lines {
            let (w, h) = line_size_for(l).unwrap_or_else(|| panic!("no room for {l:?}"));
            assert!(w <= 300 && w <= LINE_MOST_W, "{l:?} is over the 300 px cap");
            assert!(
                w >= l.chars().count() as u32 * LINE_CHAR_W / 2 + 2 * LINE_PAD,
                "{l:?}"
            );
            let p = line_placement((w, h));
            assert!(h as i32 + p.margin.2 <= 64, "{l:?} is over the 64 px band");
            // Inside the narrowest output the Y runs on.
            assert!(w as i32 + p.margin.1 <= 1024, "{l:?}");
        }
        // A line of about forty words' length wraps at the 300 px cap and grows to two rows.
        let long = line_size_for(&"word ".repeat(10)[..49]).unwrap();
        assert_eq!(long.0, 300, "a long line wraps at the 300 px cap");
        assert!(long.1 >= 2 * LINE_ROW_H);
        // Past one row it wraps to two and grows; past two it is refused.
        let two = "word ".repeat(80);
        assert_eq!(line_size_for(&two[..55]).map(|s| s.0), Some(LINE_MOST_W));
        assert!(line_size_for(&two[..55]).unwrap().1 >= 2 * LINE_ROW_H);
        assert_eq!(line_size_for(&two), None);
    }

    #[test]
    fn the_line_sits_in_the_bottom_band_clear_of_the_desk_strip() {
        let (line_size, h, w) = ((300u32, 44u32), 768i32, 1280i32);
        let line = line_placement(line_size);
        let top_edge = h - line.margin.2 - line_size.1 as i32;
        assert!(
            top_edge >= h - 64,
            "line top {top_edge} is above the bottom 64 px"
        );
        assert!(line.margin.2 >= 0);
        // Its right edge is left of the Show-desktop strip, and it fits on a 1280 output.
        let line_right = w - line.margin.1;
        assert!(line_right <= w - DESK_STRIP, "{line_right}");
        assert!(line_right - line_size.0 as i32 >= 0);
    }

    #[test]
    fn the_desk_strip_is_the_themes() {
        let theme = include_str!("../../yantrik-design-tokens/slint/theme.slint");
        assert!(
            theme.contains("dock-desk-strip: 12px;"),
            "the theme no longer says dock-desk-strip: 12px"
        );
        assert_eq!(DESK_STRIP, 12);
    }

    #[test]
    fn the_bubble_stays_on_top() {
        let b = bubble_placement((1, 2, 3, 4), (300, 200));
        assert_eq!(b.layer, Layer::Top);
        assert_eq!(b.zone, 0);
    }
}
