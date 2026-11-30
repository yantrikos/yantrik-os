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
                self.line = None;
                self.line_gen += 1;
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
                self.flow.window(serial, located)
            }
            zl::Event::None { serial, reason } => {
                info(format_args!("locate: none, reason {reason:?}"));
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
                Step::Bubble(located, picture) => self.open_bubble(located, picture),
            }
        }
        let _ = self.conn.flush();
    }

    /// The grey line, bottom-right above the seed, for three seconds.
    pub(crate) fn open_line(&mut self, line: &str) {
        self.line_view.set_line(line.into());
        let panel = Panel::new(
            &self.compositor,
            &self.layer_shell,
            &self.qh,
            self.windows[1].clone(),
            None,
            &Placement {
                namespace: "yantrik-y-line",
                layer: Layer::Top,
                anchor: Anchor::BOTTOM | Anchor::RIGHT,
                margin: (0, 12, SEED as i32 + 8, 0),
                size: LINE,
                keyboard: KeyboardInteractivity::None,
                takes_pointer: false,
            },
        );
        self.line = Some(panel);
        self.line_gen += 1;
        let generation = self.line_gen;
        let _ = self
            .loop_handle
            .insert_source(Timer::from_duration(LINE_FOR), move |_, _, app| {
                if app.line_gen == generation {
                    app.line = None;
                }
                TimeoutAction::Drop
            });
    }

    fn open_bubble(&mut self, located: Located, picture: Picture) {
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
            &Placement {
                namespace: "yantrik-y-bubble",
                layer: Layer::Top,
                anchor: Anchor::TOP | Anchor::LEFT,
                margin: (y, 0, 0, x),
                size: BUBBLE,
                // On demand, never exclusive: the person pressed the key to type here, but clicking
                // another window takes the keys back to it, and Escape puts the bubble away.
                keyboard: KeyboardInteractivity::OnDemand,
                takes_pointer: true,
            },
        );
        self.wanted.fetch_add(1, Ordering::SeqCst);
        self.bubble = Some(Bubble {
            panel,
            located,
            picture: Some(picture),
            typed: String::new(),
            answer: String::new(),
            note: FIRST_NOTE.into(),
            busy: false,
            chips,
        });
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
    }

    /// Set the bubble's view from its state and draw it.
    pub(crate) fn refresh_bubble(&mut self) {
        let Some(b) = self.bubble.as_mut() else {
            return;
        };
        let v = &self.bubble_view;
        v.set_scope(flow::scope_line(&flow::app_name(&b.located.app)).into());
        v.set_suggestions(ModelRc::new(VecModel::from(
            b.chips
                .iter()
                .map(|c| (*c).into())
                .collect::<Vec<slint::SharedString>>(),
        )));
        v.set_typed(b.typed.clone().into());
        v.set_answer(b.answer.clone().into());
        v.set_note(b.note.clone().into());
        v.set_busy(b.busy);
        if b.panel.size.is_some() {
            b.panel.draw(&self.shm, &self.qh);
        }
    }

    /// Ask the shell, as the person typed or chose. One ask at a time: a new one makes the old stale.
    pub(crate) fn submit(&mut self, question: String) {
        let question = question.trim().to_string();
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
        b.typed.clear();
        b.answer.clear();
        b.note.clear();
        b.busy = true;
        ask::start(
            ask::Ask {
                generation,
                question,
                app: b.located.app.clone(),
                title: b.located.title.clone(),
                picture: b.picture.clone(),
                dir,
            },
            self.wanted.clone(),
            self.tx.clone(),
        );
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
                Ui::Submit => {
                    let q = self
                        .bubble
                        .as_ref()
                        .map(|b| b.typed.clone())
                        .unwrap_or_default();
                    self.submit(q);
                }
                Ui::Chip(i) => {
                    if let Some(chip) = self.bubble.as_ref().and_then(|b| b.chips.get(i).copied()) {
                        self.submit(chip.to_string());
                    }
                }
            }
        }
    }

    pub(crate) fn key(&mut self, event: &KeyEvent) {
        if self.bubble.is_none() {
            return;
        }
        self.touch();
        let Some(b) = self.bubble.as_mut() else {
            return;
        };
        match event.keysym {
            Keysym::Escape => {
                self.close_bubble();
                return;
            }
            Keysym::Return | Keysym::KP_Enter => {
                let q = b.typed.clone();
                self.submit(q);
                return;
            }
            Keysym::BackSpace => {
                b.typed.pop();
            }
            _ => {
                if let Some(text) = &event.utf8 {
                    ask::type_into(&mut b.typed, text);
                }
            }
        }
        self.refresh_bubble();
    }

    pub(crate) fn pointer_event(&mut self, event: &PointerEvent) {
        // Linux's BTN_LEFT: the only button that presses anything here.
        const LEFT: u32 = 0x110;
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
            _ => return,
        };
        b.panel.window.dispatch_event(ev);
    }
}

/// A picture the compositor sent: a sealed memory file of `stride * height` bytes. Read and
/// closed here; `None` for a size the protocol would never send or a short file.
fn read_picture(fd: std::os::fd::OwnedFd, width: u32, height: u32, stride: u32) -> Option<Picture> {
    use std::io::Read;
    if width == 0
        || height == 0
        || width > PICTURE_MOST
        || height > PICTURE_MOST
        || stride < width.checked_mul(4)?
        || stride > PICTURE_MOST * 4
    {
        return None;
    }
    let size = (stride as usize).checked_mul(height as usize)?;
    let mut bytes = Vec::with_capacity(size);
    std::fs::File::from(fd)
        .take(size as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() == size).then_some(Picture {
        width,
        height,
        stride,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};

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
    use std::os::fd::OwnedFd;

    fn file_with(len: usize) -> OwnedFd {
        let mut f = tempfile_in_tmp();
        f.write_all(&vec![7u8; len]).unwrap();
        f.rewind().unwrap();
        f.into()
    }

    fn tempfile_in_tmp() -> std::fs::File {
        let path = std::env::temp_dir().join(format!(
            "yantrik-y-pic-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        f
    }

    #[test]
    fn a_picture_is_read_at_its_size_and_a_wrong_one_is_refused() {
        let p = read_picture(file_with(2 * 2 * 4), 2, 2, 8).unwrap();
        assert_eq!((p.width, p.height, p.bytes.len()), (2, 2, 16));
        assert!(read_picture(file_with(8), 2, 2, 8).is_none(), "short file");
        assert!(read_picture(file_with(16), 0, 2, 8).is_none());
        assert!(
            read_picture(file_with(16), 2, 2, 4).is_none(),
            "stride under a row"
        );
        assert!(
            read_picture(file_with(16), 4096, 2, 16384).is_none(),
            "larger than the protocol allows"
        );
    }
}
