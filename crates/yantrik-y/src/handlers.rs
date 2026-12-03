//! The Wayland trait plumbing: dispatch, layer surfaces, seat, outputs.

use super::*;

impl Dispatch<ZyantrikWindowLocatorV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &ZyantrikWindowLocatorV1,
        event: zl::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        app.on_locator(event);
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        let is = |p: &Option<Panel>| {
            p.as_ref()
                .is_some_and(|p| p.layer.wl_surface() == layer.wl_surface())
        };
        if is(&self.seed) {
            self.seed = None;
        }
        if is(&self.line) {
            self.close_line("the compositor closed it");
        }
        if self
            .drag
            .overlay()
            .is_some_and(|p| p.layer.wl_surface() == layer.wl_surface())
        {
            // The compositor took the overlay away: the drag is over.
            self.end_drag(drag::Why::Error);
        }
        if self
            .landing
            .as_ref()
            .is_some_and(|l| l.panel.layer.wl_surface() == layer.wl_surface())
        {
            self.landing = None;
        }
        if self
            .bubble
            .as_ref()
            .is_some_and(|b| b.panel.layer.wl_surface() == layer.wl_surface())
        {
            self.close_bubble();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let same = |p: &Panel| p.layer.wl_surface() == layer.wl_surface();
        let (shm, qh) = (&self.shm, qh);
        let size = |fallback: (u32, u32)| match configure.new_size {
            (w, h) if w > 0 && h > 0 && w <= panel::MOST && h <= panel::MOST => (w, h),
            _ => fallback,
        };
        if let Some(p) = self.seed.as_mut().filter(|p| same(p)) {
            p.size = Some(size((SEED, SEED)));
            p.draw(shm, qh);
        } else if let Some(p) = self.line.as_mut().filter(|p| same(p)) {
            p.size = Some(size(LINE));
            let first = !p.is_drawn();
            p.draw(shm, qh);
            if first {
                // Once more shortly after, in case the first frame was not the final one.
                let generation = self.line_gen;
                let _ = self.loop_handle.insert_source(
                    Timer::from_duration(Duration::from_millis(80)),
                    move |_, _, app| {
                        app.redraw_line(generation);
                        TimeoutAction::Drop
                    },
                );
            }
        } else if let Some(b) = self.bubble.as_mut().filter(|b| same(&b.panel)) {
            b.panel.size = Some(size((BUBBLE.0, b.fit.height)));
            self.refresh_bubble();
        } else if let Some(p) = self.drag.overlay_mut().filter(|p| same(p)) {
            // Stretched to the output: a size is the compositor's, and none is not drawn.
            p.size = match configure.new_size {
                (w, h) if w > 0 && h > 0 && w <= panel::MOST && h <= panel::MOST => Some((w, h)),
                _ => None,
            };
            self.draw_drag();
        } else if let Some(l) = self.landing.as_mut().filter(|l| same(&l.panel)) {
            l.panel.size = Some((motion::LAND, motion::LAND));
            l.panel.draw(shm, qh);
        }
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
    }
    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
    }
    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event, keys::Phase::Press);
    }
    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event, keys::Phase::Repeat);
    }
    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.key(&event, keys::Phase::Release);
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.mods = keys::Mods {
            ctrl: modifiers.ctrl,
            alt: modifiers.alt,
            shift: modifiers.shift,
        };
    }
    fn update_repeat_info(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: RepeatInfo,
    ) {
    }
    fn update_keymap(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: Keymap<'_>,
    ) {
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            self.pointer_event(event);
        }
        self.drain_ui();
        self.refresh_bubble();
        self.draw_drag();
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self.seats.get_keyboard(qh, &seat, None).ok();
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            // A plain pointer: a cursor theme would be read from the person's folder.
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            if let Some(k) = self.keyboard.take() {
                k.release();
            }
        }
        if capability == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
            // No pointer, no drag: the overlay must not outlive the button it was up for.
            if self.drag.holding() {
                self.end_drag(drag::Why::Error);
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        // Where the seed is, for the drag's coordinates.
        if self
            .seed
            .as_ref()
            .is_some_and(|p| p.layer.wl_surface() == surface)
        {
            self.seed_output = Some(output.clone());
        }
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    registry_handlers![OutputState, SeatState];
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_registry!(App);
wayland_client::delegate_noop!(App: ignore wl_buffer::WlBuffer);
wayland_client::delegate_noop!(App: ignore wl_region::WlRegion);

#[cfg(test)]
mod tests {
    #[test]
    fn the_environment_is_cut_to_what_is_needed() {
        for kept in ["WAYLAND_SOCKET", "XDG_RUNTIME_DIR"] {
            assert!(super::keeps(kept), "{kept}");
        }
        for gone in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_DATA_DIRS",
            "FONTCONFIG_FILE",
            "XCURSOR_PATH",
            "LD_PRELOAD",
            "SLINT_BACKEND",
            "PATH",
        ] {
            assert!(!super::keeps(gone), "{gone}");
        }
    }
}
