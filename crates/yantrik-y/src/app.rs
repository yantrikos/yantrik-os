//! What the program does: the press, the surfaces it opens, the ask.

use super::*;

/// The line an unreachable shell is told in.
const NO_SHELL: &str = "I couldn't reach the desktop to ask.";
/// The note under a bubble that has not been asked yet.
const FIRST_NOTE: &str = "Ask, or pick one.";

/// What is left of the idle time since `last`, or `None` when the bubble has been idle for [`IDLE_FOR`].
fn idle_left(last: Instant, now: Instant) -> Option<Duration> {
    IDLE_FOR
        .checked_sub(now.saturating_duration_since(last))
        .filter(|left| !left.is_zero())
}

/// The least an output of unknown size can be: far enough to hold the window and a bubble.
fn extent_of(w: &Located, origin: (i32, i32)) -> (u32, u32) {
    let right = (w.x - origin.0).max(0) as u32 + w.width;
    let bottom = (w.y - origin.1).max(0) as u32 + w.height;
    (right.max(BUBBLE.0), bottom.max(BUBBLE.1))
}

impl App {
    /// An event from the compositor's locator.
    pub(crate) fn on_locator(&mut self, event: zl::Event) {
        let steps = match event {
            zl::Event::Armed => {
                info(format_args!("locate: armed (Super+Y)"));
                // A new press closes whatever the last one opened.
                self.close_bubble();
                self.close_line("a new press");
                self.pending_line = None;
                self.landing = None;
                let steps = self
                    .flow
                    .armed(yantrik_ipc_transport::privacy::is_private());
                self.press = self.press.wrapping_add(1);
                let press = self.press;
                let _ = self.loop_handle.insert_source(
                    Timer::from_duration(ANSWER_WITHIN),
                    move |_, _, app| {
                        if app.press == press {
                            let steps = app.flow.timed_out();
                            app.run(steps);
                        }
                        TimeoutAction::Drop
                    },
                );
                steps
            }
            zl::Event::Refused { reason } => {
                // Version 2: Super+Y was refused. It names no window; say so in one line.
                info(format_args!("locate: refused, reason {reason:?}"));
                let virtual_keyboard =
                    matches!(reason, WEnum::Value(zl::RefusalReason::VirtualKeyboard));
                let busy = self.drag.alive() || self.landing.is_some();
                match refusal::decide(virtual_keyboard, busy) {
                    refusal::Refusal::Say(line) => self.show_line(line),
                    refusal::Refusal::After(line) => {
                        info(format_args!(
                            "locate: refused during a drag or landing, its line comes after"
                        ));
                        self.pending_line = Some(line);
                    }
                    refusal::Refusal::Nothing => {}
                }
                return;
            }
            zl::Event::Window {
                serial,
                id,
                app_id,
                title,
                x,
                y,
                width,
                height,
                flags,
            } => {
                let raw = match flags {
                    WEnum::Value(f) => f.bits(),
                    WEnum::Unknown(u) => u,
                };
                // An unknown bit is not "not private": anything but zero is held back.
                let private = raw != 0;
                let located = Located {
                    id,
                    app: app_id,
                    title,
                    x,
                    y,
                    width,
                    height,
                    private,
                };
                info(format_args!(
                    "locate: window {id} app={} {}x{} private={}{}",
                    if located.app.is_empty() {
                        "(none)"
                    } else {
                        &located.app
                    },
                    located.width,
                    located.height,
                    private || located.app.is_empty(),
                    if located.app.is_empty() {
                        " (no app id)"
                    } else {
                        ""
                    }
                ));
                if serial & drag::SERIAL_BIT != 0 {
                    // The answer to an `at` of the drag, not to a press of the key.
                    self.drag_answer(serial, Some(located), drag::NoneKind::Other);
                    self.draw_drag();
                    return;
                }
                self.flow.window(serial, located)
            }
            zl::Event::None { serial, reason } => {
                info(format_args!("locate: none, reason {reason:?}"));
                if serial & drag::SERIAL_BIT != 0 {
                    let kind = match reason {
                        WEnum::Value(zl::NoneReason::Locked) => drag::NoneKind::Locked,
                        WEnum::Value(zl::NoneReason::NotPhysical) => drag::NoneKind::NotPhysical,
                        _ => drag::NoneKind::Other,
                    };
                    self.drag_answer(serial, None, kind);
                    self.draw_drag();
                    return;
                }
                self.flow.none(serial)
            }
            zl::Event::Picture {
                id,
                fd,
                width,
                height,
                stride,
            } => match read_picture(fd, width, height, stride) {
                Some(p) => {
                    info(format_args!(
                        "locate: picture received for window {id} {width}x{height}"
                    ));
                    self.flow.picture(id, p)
                }
                None => {
                    info(format_args!("locate: picture for window {id} unreadable"));
                    self.flow.capture_failed(id, CaptureFailure::Other)
                }
            },
            zl::Event::CaptureFailed { id, reason } => {
                let code = match reason {
                    WEnum::Value(r) => r as u32,
                    WEnum::Unknown(u) => u,
                };
                info(format_args!(
                    "locate: capture failed for window {id}, code {code}"
                ));
                self.flow
                    .capture_failed(id, CaptureFailure::from_code(code))
            }
        };
        self.run(steps);
    }

    pub(crate) fn run(&mut self, steps: Vec<Step>) {
        for step in steps {
            match step {
                Step::AskFocused(serial) => {
                    info(format_args!("locate: asked which window is focused"));
                    self.locator.focused(serial)
                }
                Step::Capture(id) => {
                    info(format_args!("locate: capture asked for window {id}"));
                    let (w, h) = flow::picture_ask();
                    self.locator.capture(id, w, h);
                }
                Step::Refuse(line) | Step::Nothing(line) => {
                    info(format_args!("locate: line shown: {line}"));
                    self.open_line(line)
                }
                Step::Bubble(located, picture, gesture) => {
                    self.open_bubble(located, picture, gesture)
                }
            }
        }
        let _ = self.conn.flush();
    }

    /// Show a line now: the one way a line is opened from anywhere (a refusal, a landing, a step).
    pub(crate) fn show_line(&mut self, line: &str) {
        self.open_line(line);
        let _ = self.conn.flush();
    }

    /// Close the grey line, and say why (a fixed reason, never its text).
    pub(crate) fn close_line(&mut self, why: &str) {
        if self.line.take().is_some() {
            self.line_gen += 1;
            info(format_args!("line: closed, {why}"));
        }
    }

    /// Draw the line again after its first frame, so a first frame committed before its text and
    /// size were settled cannot be what stays on screen.
    pub(crate) fn redraw_line(&mut self, generation: u64) {
        if self.line_gen != generation {
            return;
        }
        if let Some(p) = self.line.as_mut() {
            p.draw(&self.shm, &self.qh);
            info(format_args!("line: redrawn after its first frame"));
            let _ = self.conn.flush();
        }
    }

    /// The grey line, bottom-right above the seed, for three seconds.
    pub(crate) fn open_line(&mut self, line: &str) {
        // One line at a time: an earlier one is closed first, and its timer no longer counts.
        self.close_line("replaced by a new line");
        // Sized to its text; one that would not fit in two rows is cut to what does.
        let (line, size) = match panel::line_size_for(line) {
            Some(size) => (line.to_string(), size),
            None => {
                let cut: String = line.chars().take(56).collect();
                let size = panel::line_size_for(&cut).unwrap_or(LINE);
                (cut, size)
            }
        };
        self.line_view.set_line(line.as_str().into());
        let panel = Panel::new(
            &self.compositor,
            &self.layer_shell,
            &self.qh,
            self.windows[1].clone(),
            None,
            &panel::line_placement(size, SEED),
        );
        self.line = Some(panel);
        self.line_gen += 1;
        let generation = self.line_gen;
        info(format_args!("line: opened"));
        let _ = self
            .loop_handle
            .insert_source(Timer::from_duration(LINE_FOR), move |_, _, app| {
                if app.line_gen == generation {
                    app.close_line("its time was up");
                }
                TimeoutAction::Drop
            });
    }

    fn open_bubble(&mut self, located: Located, picture: Picture, gesture: flow::Gesture) {
        let (output, origin, size) = match self.output_at(
            located.x + located.width as i32 / 2,
            located.y + located.height as i32 / 2,
        ) {
            Some(((o, p, s), true)) => (Some(o), p, s),
            // No size was given: the window's own extent is the least the output can be.
            Some(((o, p, _), false)) => (Some(o), p, extent_of(&located, p)),
            None => (None, (0, 0), extent_of(&located, (0, 0))),
        };
        // Output-relative, as a layer surface's margins are.
        let rel = flow::Located {
            x: located.x - origin.0,
            y: located.y - origin.1,
            ..located.clone()
        };
        let (x, y) = flow::bubble_origin(&rel, BUBBLE, size);
        info(format_args!(
            "bubble: window {} at {},{} {}x{} on an output of {}x{} -> {x},{y}",
            located.id, rel.x, rel.y, located.width, located.height, size.0, size.1
        ));
        let kind = flow::kind_of(&located.app, &located.title);
        let chips = flow::suggestions(kind);
        let panel = Panel::new(
            &self.compositor,
            &self.layer_shell,
            &self.qh,
            self.windows[2].clone(),
            output.as_ref(),
            &panel::bubble_placement((y, 0, 0, x), BUBBLE),
        );
        self.wanted.fetch_add(1, Ordering::SeqCst);
        self.bubble = Some(Bubble {
            panel,
            name: names::window_label(&located),
            located,
            picture: Some(picture),
            gesture,
            answer: String::new(),
            note: FIRST_NOTE.into(),
            busy: false,
            sees: flow::Sees::Title,
            chips,
        });
        // The input takes the keys from the first one: the window is active, no modifier is held.
        let win = self.bubble_view.window();
        for ev in keys::release_modifiers() {
            win.dispatch_event(ev);
        }
        win.dispatch_event(WindowEvent::WindowActiveChanged(true));
        self.bubble_view.invoke_clear_input();
        self.bubble_view.invoke_focus_input();
        self.refresh_bubble();
        self.arm_idle();
    }

    /// The bubble was used: note when. Only the time is kept, so input adds no event source; the one
    /// idle timer, armed when the bubble opened, reads it when it fires.
    fn touch(&mut self) {
        self.last_input = Instant::now();
    }

    /// Arm the bubble's one idle timer. It closes the bubble once [`IDLE_FOR`] has passed with no
    /// input, and otherwise sleeps for what is left.
    fn arm_idle(&mut self) {
        self.last_input = Instant::now();
        self.disarm_idle();
        self.idle_timer = self
            .loop_handle
            .insert_source(Timer::from_duration(IDLE_FOR), |_, _, app| {
                match idle_left(app.last_input, Instant::now()) {
                    Some(left) if app.bubble.is_some() => TimeoutAction::ToDuration(left),
                    other => {
                        // Idle, or no bubble any more: the timer ends here.
                        app.idle_timer = None;
                        if other.is_none() && app.bubble.is_some() {
                            app.close_bubble();
                        }
                        TimeoutAction::Drop
                    }
                }
            })
            .ok();
    }

    fn disarm_idle(&mut self) {
        if let Some(token) = self.idle_timer.take() {
            self.loop_handle.remove(token);
        }
    }

    /// Put the bubble away: whatever it was waiting for is stale, and the picture leaves memory.
    pub(crate) fn close_bubble(&mut self) {
        self.disarm_idle();
        self.wanted.fetch_add(1, Ordering::SeqCst);
        self.bubble = None;
        // The words typed die with the bubble: the next one starts empty.
        self.bubble_view.invoke_clear_input();
    }

    /// Set the bubble's view from its state and draw it.
    pub(crate) fn refresh_bubble(&mut self) {
        let Some(b) = self.bubble.as_mut() else {
            return;
        };
        let v = &self.bubble_view;
        v.set_scope(flow::scope_line(&b.name, b.sees).into());
        v.set_suggestions(ModelRc::new(VecModel::from(
            b.chips
                .iter()
                .map(|c| (*c).into())
                .collect::<Vec<slint::SharedString>>(),
        )));
        v.set_answer(markdown::plain(&b.answer).into());
        v.set_note(b.note.clone().into());
        v.set_busy(b.busy);
        if b.panel.size.is_some() {
            b.panel.draw(&self.shm, &self.qh);
        }
    }

    /// Ask the shell, as the person typed or chose. One ask at a time: a new one makes the old stale.
    pub(crate) fn submit(&mut self, question: String) {
        let question = ask::clip(question.trim());
        let Some(b) = self.bubble.as_mut().filter(|_| !question.is_empty()) else {
            return;
        };
        let Some(dir) = self.runtime.clone() else {
            b.note = "There's no private place to put the picture, so I won't ask.".into();
            self.refresh_bubble();
            return;
        };
        // Private mode may have turned on since the press: no ask, and the picture goes.
        if let Err(why) = ask::allowed(yantrik_ipc_transport::privacy::is_private()) {
            self.close_bubble();
            self.open_line(why);
            return;
        }
        let Some(b) = self.bubble.as_mut() else {
            return;
        };
        let generation = self.wanted.fetch_add(1, Ordering::SeqCst) + 1;
        b.answer.clear();
        b.note.clear();
        b.busy = true;
        b.sees = flow::Sees::Title;
        ask::start(
            ask::Ask {
                generation,
                question,
                app: b.located.app.clone(),
                title: b.located.title.clone(),
                picture: b.picture.clone(),
                gesture: b.gesture,
                dir,
            },
            self.wanted.clone(),
            self.tx.clone(),
        );
        self.bubble_view.invoke_clear_input();
        self.refresh_bubble();
        self.touch();
    }

    pub(crate) fn on_msg(&mut self, msg: ask::Msg) {
        let current = self.wanted.load(Ordering::SeqCst);
        let Some(b) = self.bubble.as_mut() else {
            return;
        };
        match msg {
            ask::Msg::Reading(g, r) if g == current => {
                b.answer = r.text;
                b.note = r.note;
                b.busy = !r.done;
            }
            ask::Msg::Sees(g, sees) if g == current => b.sees = sees,
            ask::Msg::Failed(g, why) if g == current => {
                debug(format_args!("ask failed: {why}"));
                b.busy = false;
                b.note = if why.is_empty() { NO_SHELL.into() } else { why };
            }
            _ => return,
        }
        self.refresh_bubble();
    }

    /// Run what the bubble's buttons asked for, after Slint has been given the event.
    pub(crate) fn drain_ui(&mut self) {
        loop {
            let Some(ev) = self.events.borrow_mut().pop_front() else {
                break;
            };
            match ev {
                Ui::Close => self.close_bubble(),
                // The words the input held when Enter was pressed.
                Ui::Submit(question) => self.submit(question),
                Ui::Chip(i) => {
                    if let Some(chip) = self.bubble.as_ref().and_then(|b| b.chips.get(i).copied()) {
                        self.submit(chip.to_string());
                    }
                }
            }
        }
    }

    /// A key for the bubble's input: Escape closes it, and everything else goes into Slint's
    /// window, which edits the real input and calls `submit` on Enter.
    pub(crate) fn key(&mut self, event: &KeyEvent, phase: keys::Phase) {
        if self.drag_key(event) || self.bubble.is_none() {
            return;
        }
        self.touch();
        if event.keysym == Keysym::Escape {
            if phase == keys::Phase::Press {
                self.close_bubble();
            }
            return;
        }
        // Enter is a press, not a repeat: held down it would ask again.
        if phase == keys::Phase::Repeat && matches!(event.keysym, Keysym::Return | Keysym::KP_Enter)
        {
            return;
        }
        let typed = self.bubble_view.get_draft().chars().count();
        if keys::dropped_at_cap(
            phase,
            event.keysym,
            event.utf8.as_deref(),
            self.mods,
            typed,
            ask::MOST_TYPED,
        ) {
            return;
        }
        let win = self.bubble_view.window();
        for ev in keys::events(phase, event.keysym, event.utf8.as_deref(), self.mods) {
            win.dispatch_event(ev);
        }
        self.drain_ui();
        self.refresh_bubble();
    }

    pub(crate) fn pointer_event(&mut self, event: &PointerEvent) {
        // Linux's BTN_LEFT: the only button that presses anything here.
        const LEFT: u32 = 0x110;
        // The seed and the drag's overlay are the drag's; the bubble is the bubble's.
        if self.drag_pointer(event) {
            return;
        }
        if !self
            .bubble
            .as_ref()
            .is_some_and(|b| *b.panel.layer.wl_surface() == event.surface)
        {
            return;
        }
        self.touch();
        let Some(b) = self.bubble.as_ref() else {
            return;
        };
        let position =
            slint::LogicalPosition::new(event.position.0 as f32, event.position.1 as f32);
        let ev = match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                WindowEvent::PointerMoved { position }
            }
            PointerEventKind::Leave { .. } => WindowEvent::PointerExited,
            PointerEventKind::Press { button: LEFT, .. } => WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            },
            PointerEventKind::Release { button: LEFT, .. } => WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            },
            PointerEventKind::Axis { vertical, .. } => WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                // Wayland counts down as positive; Slint counts the content moving down.
                delta_y: -(vertical.absolute as f32),
            },
            _ => return,
        };
        b.panel.window.dispatch_event(ev);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_runs_out_after_idle_for_without_input() {
        let t0 = Instant::now();
        assert_eq!(idle_left(t0, t0), Some(IDLE_FOR));
        assert_eq!(
            idle_left(t0, t0 + Duration::from_secs(60)),
            Some(IDLE_FOR - Duration::from_secs(60))
        );
        assert_eq!(idle_left(t0, t0 + IDLE_FOR), None);
        // Input moves `last` forward, and the time left starts over.
        let later = t0 + Duration::from_secs(170);
        assert_eq!(
            idle_left(later, t0 + IDLE_FOR),
            Some(Duration::from_secs(170))
        );
    }

    /// Input only records a time: any number of `touch()` calls adds no event source, and the one
    /// timer is armed (and removed) in the open and close paths alone.
    #[test]
    fn touching_adds_no_event_source() {
        let src = include_str!("app.rs");
        let body = |name: &str| {
            let at = src.find(name).unwrap();
            let rest = &src[at..];
            let end = rest.find("\n    }\n").unwrap();
            rest[..end].to_string()
        };
        assert!(!body("fn touch(").contains("insert_source"));
        assert!(body("fn open_bubble(").contains("arm_idle()"));
        assert!(body("fn close_bubble(").contains("disarm_idle()"));
        assert_eq!(
            src.matches(concat!("Timer::from_duration(", "IDLE_FOR)"))
                .count(),
            1
        );
    }

    /// No surface of this program takes the keyboard exclusively (the bubble is on demand, the
    /// seed and the line take none): a grab would send what the person types in their own windows
    /// to the bubble.
    #[test]
    fn nothing_here_takes_the_keyboard_exclusively() {
        let needle = concat!("Exclu", "sive");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.path().extension().is_some_and(|x| x == "rs") {
                seen += 1;
                let text = std::fs::read_to_string(e.path()).unwrap();
                assert!(!text.contains(needle), "{:?}", e.path());
            }
        }
        assert!(seen >= 7, "the whole source directory was read");
        let src = include_str!("app.rs");
        assert!(src.contains("KeyboardInteractivity::OnDemand"));
    }
}
