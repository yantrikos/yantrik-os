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
/// are Slint-only. The seed must not cover it.
pub const DESK_STRIP: i32 = 12;

/// The seed: the very bottom-right corner. On the overlay layer, because the shell's desktop is
/// kept always on top and labwc draws that above the top layer; exclusive zone -1 so it ignores
/// other surfaces' zones and sits flush with the edge.
///
/// Its right margin is the dock's Show-desktop strip, so the seed sits just left of it and that
/// corner stays clickable.
pub fn seed_placement(size: u32) -> Placement {
    Placement {
        namespace: "yantrik-y-seed",
        layer: Layer::Overlay,
        anchor: Anchor::BOTTOM | Anchor::RIGHT,
        margin: (0, DESK_STRIP, 0, 0),
        size: (size, size),
        keyboard: KeyboardInteractivity::None,
        zone: -1,
        takes_pointer: true,
    }
}

/// How far the grey line is from the bottom edge.
pub const LINE_BOTTOM: i32 = 10;

/// The widest the line panel grows (the room between the dock and the seed), and the room its text keeps on both sides.
pub const LINE_MOST_W: u32 = 300;
/// The widest it grows for a line that would not fit in two rows at [`LINE_MOST_W`] (the line
/// about remote desktop). Still left of the seed on the narrowest output the Y runs on (1024).
pub const LINE_WIDEST_W: u32 = 600;
const LINE_PAD: u32 = 14;
/// The width one character of the 14 px interface face is given: wide, so a line is never clipped.
const LINE_CHAR_W: u32 = 8;
/// One text row's height, and the room above and below the rows. Two rows fill the bottom band
/// (64 px, less [`LINE_BOTTOM`]).
const LINE_ROW_H: u32 = 20;
const LINE_ROOM: u32 = 14;

/// The line panel's size for its text: as wide as the text needs, up to [`LINE_MOST_W`]; longer
/// text wraps to two rows and the panel grows to hold them, to [`LINE_WIDEST_W`] if it must.
/// `None` when it needs more than two.
pub fn line_size_for(text: &str) -> Option<(u32, u32)> {
    let chars = text.chars().count() as u32;
    let one = chars * LINE_CHAR_W + 2 * LINE_PAD;
    if one <= LINE_MOST_W {
        return Some((one.max(120), LINE_ROW_H + LINE_ROOM + 10));
    }
    // Words wrap, so a row is a little short of full: ask for a row's worth of slack.
    [LINE_MOST_W, LINE_WIDEST_W].into_iter().find_map(|width| {
        let per_row = (width - 2 * LINE_PAD) / LINE_CHAR_W;
        let rows = (chars + per_row / 8).div_ceil(per_row);
        (rows <= 2).then_some((width, 2 * LINE_ROW_H + LINE_ROOM))
    })
}

/// The grey line, left of the seed and inside the bottom dock band (64 px), below the floor of the
/// approval cards. Overlay for the same reason as the seed. The zone is -1, like the seed's: with
/// 0 the dock's own zone pushes the line up by the dock's height, and its margins would no longer
/// count from the screen's edge.
pub fn line_placement(size: (u32, u32), seed: u32) -> Placement {
    Placement {
        namespace: "yantrik-y-line",
        layer: Layer::Overlay,
        anchor: Anchor::BOTTOM | Anchor::RIGHT,
        margin: (0, DESK_STRIP + seed as i32 + 8, LINE_BOTTOM, 0),
        size,
        keyboard: KeyboardInteractivity::None,
        zone: -1,
        takes_pointer: false,
    }
}

/// The drag's overlay: the whole output, transparent, on the overlay layer so it is over everything
/// the person drags across. It never takes the keyboard (an approval card keeps it) or the pointer (an empty input region: it only
/// draws, and a card under it stays clickable whatever state the drag is in), ignores other
/// surfaces' zones (-1: it covers the dock too), and exists only while the button is held.
pub fn drag_placement() -> Placement {
    Placement {
        namespace: "yantrik-y-drag",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        margin: (0, 0, 0, 0),
        size: (0, 0),
        keyboard: KeyboardInteractivity::None,
        zone: -1,
        takes_pointer: false,
    }
}

/// The landing: a small surface that carries the Y to where it lands, for 420 ms. It takes no
/// pointer and no keyboard, so nothing under it is covered, and it is gone when it has landed.
/// `top` and `left` are output-relative (the surface is anchored to the top-left, zone -1).
pub fn landing_placement(top: i32, left: i32) -> Placement {
    Placement {
        namespace: "yantrik-y-land",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::LEFT,
        margin: (top, 0, 0, left),
        size: (crate::motion::LAND, crate::motion::LAND),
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

    /// Move a surface anchored top-left to `top`, `left` (output-relative); the next draw commits it.
    pub fn move_to(&self, top: i32, left: i32) {
        self.layer.set_margin(top, 0, 0, left);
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
    fn seed_and_line_are_on_the_overlay_and_the_seed_ignores_zones() {
        let seed = seed_placement(64);
        assert_eq!(seed.layer, Layer::Overlay);
        assert_eq!(seed.zone, -1);
        assert_eq!(
            seed.margin,
            (0, DESK_STRIP, 0, 0),
            "just left of Show desktop"
        );
        let line = line_placement((200, 40), 64);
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
        let line = line_placement(LINE_SIZE, 64);
        let top = top_edge(h, &line, dock);
        assert_eq!(top, h - LINE_BOTTOM - LINE_SIZE.1 as i32);
        assert!(
            top >= h - 64,
            "line top {top} is above the bottom 64 px band"
        );
        // The mistake this guards against: with zone 0 the dock pushes it up by its own height
        // (the 541 machine test saw H-118).
        let mut pushed = line_placement(LINE_SIZE, 64);
        pushed.zone = 0;
        assert_eq!(top_edge(h, &pushed, dock), h - 118);
        // The seed, flush with the bottom, is where its margin says whatever the dock claims.
        let seed = seed_placement(64);
        assert_eq!(top_edge(h, &seed, dock), h - 64);
        // Both surfaces ignore zones, so neither is placed by anything but its own margins.
        assert!(line.zone < 0 && seed.zone < 0);
    }

    #[test]
    fn the_drag_overlay_covers_the_output_and_takes_no_keyboard() {
        let d = drag_placement();
        assert_eq!(d.layer, Layer::Overlay);
        assert_eq!(d.zone, -1);
        assert_eq!(d.keyboard, KeyboardInteractivity::None);
        assert_eq!(d.anchor, Anchor::all());
        assert_eq!(d.size, (0, 0), "stretched to the output");
        assert_eq!(d.margin, (0, 0, 0, 0));
        assert!(
            !d.takes_pointer,
            "the overlay only draws: an empty input region"
        );
        let l = landing_placement(10, 20);
        assert!(
            !l.takes_pointer,
            "the landing never covers what is under it"
        );
        assert_eq!(l.keyboard, KeyboardInteractivity::None);
        assert_eq!(l.margin, (10, 0, 0, 20));
    }

    const LINE_SIZE: (u32, u32) = (300, 44);

    #[test]
    fn the_longest_line_fits_in_the_band_left_of_the_seed() {
        let lines = [
            crate::flow::PRIVATE_LINE,
            crate::flow::PRIVATE_MODE_LINE,
            crate::flow::NOTHING_LINE,
            crate::drag::WALLPAPER_LINE,
            crate::drag::LOST_HOLD_LINE,
            crate::drag::NOT_PHYSICAL_LINE,
            "Let go of the Y first, then I'll look.",
            "Private mode is on, so I won't look at this window.",
            "The compositor didn't answer.",
            "I couldn't tell where the screen is.",
        ];
        let seed = 64u32;
        for l in lines {
            let (w, h) = line_size_for(l).unwrap_or_else(|| panic!("no room for {l:?}"));
            let cap = if l == crate::drag::NOT_PHYSICAL_LINE {
                LINE_WIDEST_W
            } else {
                LINE_MOST_W
            };
            assert!(w <= cap, "{l:?} is over the {cap} px cap");
            assert!(
                w >= l.chars().count() as u32 * LINE_CHAR_W / 2 + 2 * LINE_PAD,
                "{l:?}"
            );
            let p = line_placement((w, h), seed);
            assert!(h as i32 + p.margin.2 <= 64, "{l:?} is over the 64 px band");
            // Left of the seed, on the narrowest output the Y runs on.
            assert!(w as i32 + p.margin.1 <= 1024, "{l:?}");
        }
        // The wallpaper line is the one that was clipped at 300 wide.
        let wall = line_size_for(crate::drag::WALLPAPER_LINE).unwrap();
        assert_eq!(wall.0, 300, "the wallpaper line wraps at the 300 px cap");
        assert!(wall.1 >= 2 * LINE_ROW_H);
        // The remote desktop line is two full rows, in the widest the panel grows.
        let remote = line_size_for(crate::drag::NOT_PHYSICAL_LINE).unwrap();
        assert_eq!(remote, (LINE_WIDEST_W, 2 * LINE_ROW_H + LINE_ROOM));
        assert_eq!(remote.1 as i32 + LINE_BOTTOM, 64, "two rows fill the band");
        // Past one row it wraps to two and grows; past two it is refused.
        let two = "word ".repeat(80);
        assert_eq!(line_size_for(&two[..55]).map(|s| s.0), Some(LINE_MOST_W));
        assert!(line_size_for(&two[..55]).unwrap().1 >= 2 * LINE_ROW_H);
        assert_eq!(line_size_for(&two), None);
    }

    #[test]
    fn the_line_sits_in_the_bottom_band_left_of_the_seed() {
        let (seed_size, line_size, h, w) = (64i32, (300u32, 44u32), 768i32, 1280i32);
        let seed = seed_placement(seed_size as u32);
        let line = line_placement(line_size, seed_size as u32);
        let top_edge = h - line.margin.2 - line_size.1 as i32;
        assert!(
            top_edge >= h - 64,
            "line top {top_edge} is above the bottom 64 px"
        );
        assert!(line.margin.2 >= 0);
        // Right edge of the line is left of the seed's left edge; both fit on a 1280 output.
        let seed_left = w - seed.margin.1 - seed_size;
        let line_right = w - line.margin.1;
        assert!(line_right <= seed_left, "{line_right} vs {seed_left}");
        assert!(line_right - line_size.0 as i32 >= 0);
        // The seed leaves the Show-desktop strip free, and is still flush with the bottom.
        assert_eq!(seed.margin.1, DESK_STRIP);
        assert_eq!(seed.margin.2, 0);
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
