//! Keep the native input region in step with the AppWindow clip.
//! Wayland regions are in surface coordinates, including on scaled outputs.
use slint::winit_030::WinitWindowAccessor;

#[derive(Default)]
pub struct Frame {
    #[cfg(target_os = "linux")]
    last: Option<(usize, i32, i32, i32)>,
}

#[derive(Default)]
pub struct State {
    pub maximized: bool,
    pub fullscreen: bool,
    pub tiled: bool,
}

impl Frame {
    pub fn new() -> Self {
        // Before the first software buffer. Slint writes premultiplied ARGB.
        #[cfg(target_os = "linux")]
        softbuffer::enable_wayland_alpha();
        Self::default()
    }

    pub fn sync(&mut self, window: &slint::Window, radius: f32) -> State {
        window
            .with_winit_window(|w| {
                #[cfg(target_os = "linux")]
                if let Some(state) = self.configure(w, radius) {
                    return state;
                }
                State {
                    maximized: w.is_maximized(),
                    fullscreen: w.fullscreen().is_some(),
                    tiled: false,
                }
            })
            .unwrap_or_else(|| State {
                maximized: window.is_maximized(),
                fullscreen: window.is_fullscreen(),
                tiled: false,
            })
    }

    #[cfg(target_os = "linux")]
    fn configure(
        &mut self,
        w: &slint::winit_030::winit::window::Window,
        radius: f32,
    ) -> Option<State> {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use smithay_client_toolkit::{
            compositor::{Region, SurfaceData},
            reexports::client::Proxy,
            shell::{xdg::window::Window, WaylandSurface},
        };
        let RawWindowHandle::Wayland(handle) = w.window_handle().ok()?.as_raw() else {
            return None;
        };
        let id = handle.surface.as_ptr() as usize;
        let (xdg, config) = Window::configured(id)?;
        // An edge snap can have only one tiled bit, a region all four.
        let state = State {
            maximized: config.is_maximized(),
            fullscreen: config.is_fullscreen(),
            tiled: config.is_tiled_left()
                || config.is_tiled_right()
                || config.is_tiled_top()
                || config.is_tiled_bottom(),
        };
        let size = w.inner_size().to_logical::<i32>(w.scale_factor());
        let (width, height) = (size.width, size.height);
        let r = if state.maximized || state.fullscreen || state.tiled {
            0
        } else {
            (radius.round() as i32).min(width / 2).min(height / 2)
        };
        let key = (id, width, height, r);
        if self.last != Some(key) && width > 0 && height > 0 {
            let surface = xdg.wl_surface();
            // Do not commit here. The next buffer and input region go live together.
            if r == 0 {
                surface.set_input_region(None);
            } else {
                let Some(compositor) = surface
                    .data::<SurfaceData>()
                    .and_then(|d| d.compositor.as_ref())
                else {
                    return Some(state);
                };
                let Ok(region) = Region::new(compositor) else {
                    return Some(state);
                };
                region.add(0, 0, width, height);
                for (y, n) in insets(r) {
                    for row in [y, height - 1 - y] {
                        region.subtract(0, row, n, 1);
                        region.subtract(width - n, row, n, 1);
                    }
                }
                surface.set_input_region(Some(region.wl_region()));
            }
            self.last = Some(key);
        }
        Some(state)
    }
}

// Same pixel-centre rule as the software clip. The full five-pixel resize
// strip survives up to the first visible point of each arc.
#[cfg(any(target_os = "linux", test))]
fn insets(radius: i32) -> impl Iterator<Item = (i32, i32)> {
    let r = radius as f32;
    (0..radius)
        .map(move |y| {
            let dy = r - (y as f32 + 0.5);
            (y, (r - (r * r - dy * dy).sqrt()).round() as i32)
        })
        .take_while(|&(_, n)| n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_transparent_part_of_the_resize_edges_is_removed() {
        for radius in [0, 1, 9, 18, 27, 36] {
            let mut rows = vec![0; radius as usize];
            for (y, n) in insets(radius) {
                rows[y as usize] = n;
            }
            for y in 0..radius {
                for x in 0..radius {
                    let dx = 2 * (radius - x) - 1;
                    let dy = 2 * (radius - y) - 1;
                    assert_eq!(
                        x < rows[y as usize],
                        dx * dx + dy * dy > 4 * radius * radius
                    );
                }
            }
        }
        assert_eq!(insets(18).next(), Some((0, 14)));
        assert!(!insets(18).any(|(y, n)| y == 5 && n > 5));
    }
}
