//! The drag and the landing, on the App: what the pointer starts, what the compositor's answers
//! change, and every way it ends. The rules are in [`crate::drag`] and [`crate::motion`]; this
//! is only the wiring, so the overlay (a surface of ours over the whole output) exists exactly while
//! the button is held and is dropped on every path out of it.

use super::*;
use crate::drag::{
    Drag, Hover, NoneKind, Outcome, Why, AT_EVERY, LOST_HOLD_LINE, NOT_PHYSICAL_LINE, SERIAL_BIT,
    WALLPAPER_LINE,
};
use crate::flow::{PRIVATE_LINE, PRIVATE_MODE_LINE};
use crate::motion;
use smithay_client_toolkit::seat::pointer::PointerEventKind as Kind;

/// Linux's BTN_LEFT and BTN_RIGHT.
const LEFT: u32 = 0x110;
const RIGHT: u32 = 0x111;

/// How long a `Leave` of the seed waits for the pointer to be heard from before it is an error.
const LEAVE_GRACE: Duration = Duration::from_millis(250);

/// Said when the output's size is not known: where the seed is cannot be worked out, so no drag.
const NO_PLACE: &str = "I couldn't tell where the screen is.";

/// The seed's top-left in layout coordinates: flush with the output's bottom, left of the
/// Show-desktop strip (the placement in [`panel::seed_placement`]).
pub fn seed_origin(output: (i32, i32), size: (u32, u32)) -> (i32, i32) {
    (
        output.0 + size.0 as i32 - panel::DESK_STRIP - SEED as i32,
        output.1 + size.1 as i32 - SEED as i32,
    )
}

/// What a pointer event on the seed means to the drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Begin,
    Cancel,
    Error,
    /// The seed lost the pointer: ended shortly after, unless the pointer is heard from again.
    Left,
    Move,
    Release,
    Ignore,
}

/// The one rule for seed events. Only the first left press begins; while held, a right press
/// cancels, any other press ends it as an error, and a `Leave` of the grab surface starts a
/// short grace ([`LEAVE_GRACE`]): a right press may follow on whatever surface is now under the
/// cursor, and it cancels wherever the cursor is.
pub(crate) fn act(kind: &Kind, holding: bool, alive: bool) -> Act {
    match kind {
        Kind::Press { button: LEFT, .. } if !alive => Act::Begin,
        Kind::Press { button: RIGHT, .. } if holding => Act::Cancel,
        Kind::Press { .. } if holding => Act::Error,
        Kind::Leave { .. } if holding => Act::Left,
        Kind::Motion { .. } | Kind::Enter { .. } if holding => Act::Move,
        Kind::Release { button: LEFT, .. } if holding => Act::Release,
        _ => Act::Ignore,
    }
}

/// The Y landing: a small surface of ours that carries it for [`motion::ARC`], then is dropped.
pub(crate) struct Landing {
    pub panel: Panel,
    from: (f32, f32),
    to: (f32, f32),
    start: Instant,
    ripple: bool,
    /// A line to say when it has landed.
    line: Option<&'static str>,
}

/// Where the Y was drawn for this drag: the output's and the seed's top-left, layout coordinates.
#[derive(Clone, Copy, Default)]
pub(crate) struct DragGeo {
    pub output: (i32, i32),
    pub seed: (i32, i32),
}

impl App {
    /// The output the Y is on, where it is in the layout, and its size. `None` when the compositor
    /// has not said how large it is (never a guess).
    fn seed_output_geometry(&self) -> Option<output::OutputAt> {
        if let Some(o) = &self.seed_output {
            if let Some(info) = self.outputs.info(o) {
                let mode = info.modes.iter().find(|m| m.current).map(|m| m.dimensions);
                if let Some(size) = output::logical_size(info.logical_size, mode, info.scale_factor)
                {
                    return Some((o.clone(), info.logical_position.unwrap_or((0, 0)), size));
                }
            }
        }
        match self.output_at(0, 0) {
            Some(((o, p, s), true)) => Some((o, p, s)),
            _ => None,
        }
    }

    /// A pointer event on the seed. `true` when it was ours. The overlay takes no pointer (its input
    /// region is empty), so while the button is held everything arrives on the seed through its
    /// implicit grab, in the seed's own coordinates, outside it too.
    pub(crate) fn drag_pointer(&mut self, event: &PointerEvent) -> bool {
        // A right press cancels wherever the cursor is, on any surface of ours.
        if self.drag.holding() && matches!(event.kind, Kind::Press { button: RIGHT, .. }) {
            info(format_args!("drag: cancelled"));
            self.end_drag(Why::Cancelled);
            return true;
        }
        let on_seed = self
            .seed
            .as_ref()
            .is_some_and(|p| *p.layer.wl_surface() == event.surface);
        if !on_seed {
            return false;
        }
        let at = (
            self.geo.seed.0 + event.position.0.round() as i32,
            self.geo.seed.1 + event.position.1.round() as i32,
        );
        let holding = self.drag.holding();
        if holding {
            if let Some(d) = self.drag.drag_mut() {
                d.touch(Instant::now());
            }
        }
        let act = act(&event.kind, holding, self.drag.alive());
        if matches!(act, Act::Move | Act::Release) {
            self.drag_left = None;
        }
        match act {
            Act::Left => {
                info(format_args!("drag: the seed lost the pointer"));
                self.drag_left.get_or_insert_with(Instant::now);
            }
            Act::Begin => self.begin_drag(),
            Act::Cancel => {
                info(format_args!("drag: cancelled"));
                self.end_drag(Why::Cancelled);
            }
            Act::Error => {
                info(format_args!("drag: ended, the pointer was lost"));
                self.end_drag(Why::Error);
            }
            Act::Move => self.drag_to(at),
            Act::Release => {
                self.drag_to(at);
                self.release_drag();
            }
            Act::Ignore => {}
        }
        true
    }

    /// Esc during the drag cancels it. `true` when the key was the drag's.
    pub(crate) fn drag_key(&mut self, event: &KeyEvent) -> bool {
        if self.drag.holding() && event.keysym == Keysym::Escape {
            info(format_args!("drag: cancelled"));
            self.end_drag(Why::Cancelled);
            return true;
        }
        false
    }

    /// The button went down on the seed: the overlay goes up.
    fn begin_drag(&mut self) {
        if yantrik_ipc_transport::privacy::is_private() {
            self.open_line(PRIVATE_MODE_LINE);
            return;
        }
        let Some((output, origin, size)) = self.seed_output_geometry() else {
            info(format_args!("drag: the output's size is not known"));
            self.open_line(NO_PLACE);
            return;
        };
        // A new gesture closes whatever the last one opened.
        self.close_bubble();
        self.close_line("a new gesture");
        self.pending_line = None;
        self.landing = None;
        self.flow.reset();
        self.press = self.press.wrapping_add(1);
        self.geo = DragGeo {
            output: origin,
            seed: seed_origin(origin, size),
        };
        let overlay = Panel::new(
            &self.compositor,
            &self.layer_shell,
            &self.qh,
            self.windows[3].clone(),
            Some(&output),
            &panel::drag_placement(),
        );
        // Starts at the seed's own centre; the first motion moves it.
        let start = (
            self.geo.seed.0 + SEED as i32 / 2,
            self.geo.seed.1 + SEED as i32 / 2,
        );
        self.drag_cursor = start;
        self.drag_left = None;
        self.drag.begin(overlay, Drag::new(start));
        info(format_args!("drag: begun"));
        self.drag_gen += 1;
        let generation = self.drag_gen;
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(AT_EVERY), move |_, _, app| {
                    if app.drag_gen != generation || !app.drag.alive() {
                        return TimeoutAction::Drop;
                    }
                    app.drag_tick();
                    TimeoutAction::ToDuration(AT_EVERY)
                });
        if timer.is_err() {
            // Without the timer there is no ceiling and no settle: do not start.
            info(format_args!("drag: ended, the timer could not be set"));
            self.end_drag(Why::Error);
        }
    }

    /// The timer: the last position is asked about; a released drag waits for its answers.
    fn drag_tick(&mut self) {
        let now = Instant::now();
        if self.drag.holding()
            && self
                .drag_left
                .is_some_and(|t| now.duration_since(t) >= LEAVE_GRACE)
        {
            info(format_args!("drag: ended, the pointer was lost"));
            self.end_drag(Why::Error);
        } else if self.drag.stuck(now) {
            info(format_args!("drag: ended, no pointer events"));
            self.end_drag(Why::Error);
            self.open_line(LOST_HOLD_LINE);
        } else if self.drag.holding() {
            self.ask_at(now);
        } else if let Some(out) = self.drag.settle(now) {
            self.finish(out);
        }
    }

    fn drag_to(&mut self, at: (i32, i32)) {
        self.drag_cursor = at;
        self.ask_at_moved(at);
    }

    fn ask_at_moved(&mut self, at: (i32, i32)) {
        let now = Instant::now();
        if let Some(call) = self.drag.drag_mut().and_then(|d| d.moved(at, now)) {
            self.send_at(call);
        }
    }

    fn ask_at(&mut self, now: Instant) {
        if let Some(call) = self.drag.drag_mut().and_then(|d| d.poll(now)) {
            self.send_at(call);
        }
    }

    fn send_at(&mut self, call: drag::AtCall) {
        self.locator.at(call.serial, call.x, call.y);
        let _ = self.conn.flush();
    }

    /// The compositor's answer to an `at`.
    pub(crate) fn drag_answer(&mut self, serial: u32, hover: Option<Located>, none: NoneKind) {
        debug_assert!(serial & SERIAL_BIT != 0);
        let Some(d) = self.drag.drag_mut() else {
            return;
        };
        let why = match hover {
            Some(w) => {
                d.window(serial, w);
                None
            }
            None => match none {
                NoneKind::NotPhysical => d.not_physical(serial),
                NoneKind::Locked => d.none(serial, true),
                NoneKind::Other => d.none(serial, false),
            },
        };
        if let Some(why) = why {
            info(format_args!("drag: ended ({why:?})"));
            self.end_drag(why);
            return;
        }
        if !self.drag.holding() {
            // Released, and this may have been the last answer it was waiting for.
            if let Some(out) = self.drag.settle(Instant::now()) {
                self.finish(out);
            }
        }
    }

    fn release_drag(&mut self) {
        if let Some(out) = self.drag.release(Instant::now()) {
            self.finish(out);
        } else {
            info(format_args!("drag: released, waiting for the last answer"));
        }
    }

    /// Cancel, error, lock: the overlay and the drag are gone.
    pub(crate) fn end_drag(&mut self, why: Why) {
        let out = self.drag.end(why);
        self.finish(out);
    }

    /// The drag is over and the overlay is gone: land the Y, and ask if it was dropped on a window.
    fn finish(&mut self, out: Outcome) {
        let from = self.drag_cursor;
        let seed_centre = (
            self.geo.seed.0 + SEED as i32 / 2,
            self.geo.seed.1 + SEED as i32 / 2,
        );
        match out {
            Outcome::Drop(w) => {
                info(format_args!("drag: dropped on window {}", w.id));
                self.land(from, (w.x + w.width as i32, w.y), true, None);
                let private = yantrik_ipc_transport::privacy::is_private();
                let steps = self.flow.dropped(w, private);
                self.run(steps);
            }
            Outcome::Private => {
                info(format_args!("drag: dropped on a private window"));
                self.land(from, seed_centre, false, Some(PRIVATE_LINE));
            }
            Outcome::Wallpaper => {
                info(format_args!("drag: dropped on nothing"));
                self.land(from, seed_centre, false, Some(WALLPAPER_LINE));
            }
            Outcome::NotPhysical => {
                info(format_args!(
                    "drag: refused, not this computer's own pointer"
                ));
                self.land(from, seed_centre, false, Some(NOT_PHYSICAL_LINE));
            }
            Outcome::Cancel(Why::NotPhysical) => {
                info(format_args!("drag: ended, not this computer's own pointer"));
                self.land(from, seed_centre, false, Some(NOT_PHYSICAL_LINE));
            }
            Outcome::Cancel(why) => {
                info(format_args!("drag: ended ({why:?})"));
                self.land(from, seed_centre, false, None);
            }
        }
        let _ = self.conn.flush();
    }

    /// Carry the Y from `from` to `to` (layout coordinates) in one arc, on a surface of its own.
    fn land(&mut self, from: (i32, i32), to: (i32, i32), ripple: bool, line: Option<&'static str>) {
        let origin = self.geo.output;
        let half = motion::LAND as i32 / 2;
        let output = self.seed_output_geometry().map(|(o, _, _)| o);
        let panel = Panel::new(
            &self.compositor,
            &self.layer_shell,
            &self.qh,
            self.windows[4].clone(),
            output.as_ref(),
            &panel::landing_placement(from.1 - half - origin.1, from.0 - half - origin.0),
        );
        self.landing = Some(Landing {
            panel,
            from: (from.0 as f32, from.1 as f32),
            to: (to.0 as f32, to.1 as f32),
            start: Instant::now(),
            ripple,
            line,
        });
        self.land_gen += 1;
        let generation = self.land_gen;
        let _ = self.loop_handle.insert_source(
            Timer::from_duration(motion::FRAME),
            move |_, _, app| {
                if app.land_gen != generation {
                    return TimeoutAction::Drop;
                }
                if app.step_landing() {
                    TimeoutAction::ToDuration(motion::FRAME)
                } else {
                    TimeoutAction::Drop
                }
            },
        );
    }

    /// One frame of the landing. `false` once it is over and its surface is gone.
    fn step_landing(&mut self) -> bool {
        let Some(l) = self.landing.as_mut() else {
            return false;
        };
        let elapsed = l.start.elapsed();
        if motion::finished(elapsed, l.ripple) {
            // A landing with a ripple is one on a window.
            let line = crate::refusal::after_landing(l.line, self.pending_line.take(), l.ripple);
            self.landing = None;
            if let Some(line) = line {
                self.show_line(line);
            }
            let _ = self.conn.flush();
            return false;
        }
        let t = (elapsed.as_secs_f32() / motion::ARC.as_secs_f32()).min(1.0);
        let (x, y) = motion::arc(l.from, l.to, t);
        let half = motion::LAND as f32 / 2.0;
        let origin = self.geo.output;
        l.panel.move_to(
            y as i32 - half as i32 - origin.1,
            x as i32 - half as i32 - origin.0,
        );
        self.land_view
            .set_ripple(motion::ripple(elapsed).unwrap_or(-1.0));
        if l.panel.size.is_some() {
            l.panel.draw(&self.shm, &self.qh);
        }
        let _ = self.conn.flush();
        true
    }

    /// Draw the overlay as the drag is now: the Y at the cursor, the halo and its line.
    pub(crate) fn draw_drag(&mut self) {
        let Some(d) = self.drag.drag().filter(|_| self.drag.holding()) else {
            return;
        };
        let o = self.geo.output;
        let v = &self.drag_view;
        v.set_cursor_x((d.cursor.0 - o.0) as f32);
        v.set_cursor_y((d.cursor.1 - o.1) as f32);
        match &d.hover {
            Hover::Window(w) => {
                v.set_halo_on(true);
                v.set_halo_private(false);
                v.set_halo_x((w.x - o.0) as f32);
                v.set_halo_y((w.y - o.1) as f32);
                v.set_halo_w(w.width as f32);
                v.set_halo_h(w.height as f32);
            }
            // A private window's title and extent are not drawn: only the line.
            Hover::Private => {
                v.set_halo_on(false);
                v.set_halo_private(true);
            }
            Hover::Nothing => {
                v.set_halo_on(false);
                v.set_halo_private(false);
            }
        }
        v.set_label(d.hover.label().unwrap_or_default().into());
        if let Some(p) = self.drag.overlay_mut().filter(|p| p.size.is_some()) {
            p.draw(&self.shm, &self.qh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seed_is_flush_with_the_bottom_and_left_of_the_show_desktop_strip() {
        assert_eq!(seed_origin((0, 0), (1280, 768)), (1280 - 12 - 64, 768 - 64));
        // A second output to the right of the first.
        assert_eq!(
            seed_origin((1920, 0), (1280, 720)),
            (1920 + 1280 - 12 - 64, 720 - 64)
        );
        let p = panel::seed_placement(SEED);
        assert_eq!((p.margin.1, p.margin.2), (panel::DESK_STRIP, 0));
    }

    fn press(button: u32) -> Kind {
        Kind::Press {
            time: 0,
            button,
            serial: 0,
        }
    }

    #[test]
    fn leave_or_a_stray_press_while_held_ends_the_drag() {
        assert_eq!(act(&Kind::Leave { serial: 0 }, true, true), Act::Left);
        assert_eq!(act(&Kind::Leave { serial: 0 }, false, false), Act::Ignore);
        assert_eq!(act(&press(RIGHT), true, true), Act::Cancel);
        // A second left press, or the middle button, while held.
        assert_eq!(act(&press(LEFT), true, true), Act::Error);
        assert_eq!(act(&press(0x112), true, true), Act::Error);
        assert_eq!(act(&press(LEFT), false, false), Act::Begin);
        // A released drag waiting for answers is not begun over.
        assert_eq!(act(&press(LEFT), false, true), Act::Ignore);
        assert_eq!(act(&press(0x112), false, false), Act::Ignore);
    }

    /// The overlay takes no pointer: its input region is empty, so it only draws.
    #[test]
    fn the_overlay_only_draws() {
        assert!(!panel::drag_placement().takes_pointer);
    }

    /// The overlay is made in one place (the press) and dropped by the one holder, on every path:
    /// the code that ends a drag never keeps a second reference.
    #[test]
    fn every_way_out_of_a_drag_goes_through_finish() {
        let src = include_str!("gesture.rs");
        let body = |name: &str| {
            let at = src.find(name).unwrap();
            let rest = &src[at..];
            rest[..rest.find("\n    }\n").unwrap()].to_string()
        };
        assert!(body("pub(crate) fn end_drag(").contains("self.drag.end(why)"));
        assert!(body("fn release_drag(").contains("self.drag.release("));
        // No keyboard: the overlay asks for none, and nothing here sets interactivity.
        assert!(!src.contains(concat!("set_keyboard", "_interactivity")));
    }
}
