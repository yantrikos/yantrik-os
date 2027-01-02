//! The see-through slider of every window (#1660): the setting drawn on each window, the slider's
//! callback, and an app that holds the setting in its model kept in step with it.

use super::Core;
use crate::app::App;
use crate::window::Window as _;

impl<A: App> Core<A> {
    /// The setting as the windows are shown it.
    pub(crate) fn see_through_view(&self) -> crate::see_through::View {
        self.see_through.borrow().view()
    }

    /// The first window's slider wired, for a harness that does not run the runner's `hear_window`.
    pub fn hear_primary_see_through(&self) {
        if let Some(ui) = self.primary() {
            self.hear_see_through(&ui);
        }
    }

    /// The slider of `ui`, wired to this core, and the setting drawn on it. Once per window. A
    /// Mind's window (`Boot::for_mind`) is never see-through and gets neither.
    pub(super) fn hear_see_through(&self, ui: &A::Ui) {
        if self.see_through.borrow().for_mind {
            return;
        }
        let core = self.me.clone();
        ui.on_see_through_set(Box::new(move |step| {
            if let Some(core) = core.upgrade() {
                core.slider_moved(step);
                crate::runner::drain_on_ui_thread();
            }
        }));
        let core = self.me.clone();
        ui.on_see_through_commit(Box::new(move |step| {
            if let Some(core) = core.upgrade() {
                core.slider_let_go(step);
                crate::runner::drain_on_ui_thread();
            }
        }));
        ui.apply_see_through(&self.see_through_view());
    }

    /// The slider is being moved to `step`: the windows follow, nothing is kept. One per step of a
    /// drag, and each is a redraw, not a write.
    fn slider_moved(&self, step: i32) {
        let percent = {
            let mut st = self.see_through.borrow_mut();
            let p = crate::see_through::percent_of(step, st.min);
            st.preview = Some(p);
            p
        };
        let _ = percent;
        self.show_see_through();
    }

    /// The hand let go (or a key was pressed once) at `step`: kept, once. An app that holds the
    /// setting in its model takes it as one command (it keeps it as it always did, and the windows
    /// follow in `sync_see_through`); every other app's is kept here.
    fn slider_let_go(&self, step: i32) {
        let percent = crate::see_through::percent_of(step, self.see_through.borrow().min);
        self.see_through.borrow_mut().preview = None;
        match A::see_through_command(percent) {
            Some(command) if percent != self.see_through_percent() => self.run(command),
            Some(_) => self.show_see_through(),
            None => self.set_see_through(percent),
        }
    }

    /// Set it for this app: kept, and drawn on every window. What a Mind's `set_opacity` of an app
    /// without a model of its own reaches too.
    pub fn set_see_through(&self, percent: i64) {
        if self.see_through.borrow().for_mind {
            return;
        }
        if self.see_through.borrow_mut().set(percent) {
            self.show_see_through();
        }
    }

    /// The setting this app is at now.
    pub fn see_through_percent(&self) -> i64 {
        self.see_through.borrow().percent()
    }

    /// An app that holds the setting in its model: when the model says something else than the
    /// windows show, the windows (and the file) follow it.
    pub(super) fn sync_see_through(&self) {
        if self.see_through.borrow().for_mind {
            return;
        }
        let Some(percent) = A::see_through_in_model(&self.model.borrow()) else { return };
        // Only a difference is a choice: an app that starts at the default has chosen nothing.
        if percent != self.see_through_percent() {
            self.set_see_through(percent);
        }
    }

    /// Settings > Appearance set it for every window: the ones nobody set by hand follow.
    pub(super) fn see_through_for_all(&self, kept: Option<i64>) {
        {
            let mut st = self.see_through.borrow_mut();
            if st.for_mind {
                return;
            }
            st.default = crate::see_through::default_for(kept);
            if st.kept.is_none() {
                A::see_through_default(&mut self.model.borrow_mut(), st.percent());
            }
        }
        self.show_see_through();
        self.render_all();
    }

    pub(super) fn show_see_through(&self) {
        let view = self.see_through_view();
        for id in self.windows_open() {
            if let Some(ui) = self.window(id) {
                ui.apply_see_through(&view);
            }
        }
    }
}
