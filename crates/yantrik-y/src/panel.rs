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
    /// Whether the pointer reaches it. A surface that takes no input leaves it to the window below.
    pub takes_pointer: bool,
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
        // Never makes room: the seed sits over the dock's strip, the bubble over the window.
        layer.set_exclusive_zone(0);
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
        }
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
