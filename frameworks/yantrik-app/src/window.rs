//! A window as the framework drives it: made, themed and given its chrome by the runner, not by
//! each app's `main` (design/app-framework-2026-10-21.md, §2.3).
//!
//! Slint generates a window's component and its globals (`ThemeMode`, `AccentPreset`,
//! `WindowChrome`) into the app's own crate, so this crate cannot name them. The app names them
//! once, with [`window!`], which implements [`Window`] at the app's site:
//!
//! ```ignore
//! slint::include_modules!();
//! yantrik_app::window!(WeatherApp);
//! ```
//!
//! That is the adapter the design holds provisional until it has compiled in two separate
//! generated UI crates in release mode; Weather and Notes are those two.

use crate::theme::ThemeSettings;

/// What the runner needs of a window. Implemented by [`window!`].
pub trait Window: slint::ComponentHandle + Sized + 'static {
    /// The window, made. The backend has been chosen before this runs.
    fn make() -> Result<Self, slint::PlatformError>;
    /// The current theme, applied to the window's generated globals.
    fn apply_theme(&self, theme: &ThemeSettings);
    /// The title bar's drag, minimize, maximize and close, wired to the compositor.
    fn connect_chrome(&self);
    /// A compositor configure can change the state without changing the size.
    fn sync_frame(&self) {}
    /// Hold Y: the window's `Reveal` global set (`on`, how many are Y's, and which). A window that
    /// does not export the global ignores it.
    fn apply_reveal(&self, _on: bool, _ids: &[String]) {}
    /// The see-through setting (#1660) drawn on the window: its `WindowChrome` global set, which
    /// the kit's window and the menu's slider read. A window whose root does not export the global
    /// ignores it.
    fn apply_see_through(&self, _view: &crate::see_through::View) {}
    /// The slider's callback, with the step it was moved to.
    fn on_see_through_set(&self, _f: Box<dyn Fn(i32)>) {}
    /// The slider let go (or one key press): the step to keep.
    fn on_see_through_commit(&self, _f: Box<dyn Fn(i32)>) {}
}

/// Implements [`Window`] for a generated root component. The root `.slint` must export the
/// kit's `ThemeMode`, `AccentPreset`, `WindowChrome` and `Reveal` globals, and `slint::include_modules!()`
/// must be in scope where this is written.
#[macro_export]
macro_rules! window {
    ($ui:ident) => {
        impl $crate::window::Window for $ui {
            fn make() -> Result<Self, $crate::slint::PlatformError> {
                $ui::new()
            }
            fn apply_theme(&self, theme: &$crate::theme::ThemeSettings) {
                use $crate::slint::ComponentHandle as _;
                self.global::<ThemeMode>().set_dark(theme.dark);
                $crate::apply_look!(self.global::<ThemeMode>(),theme.look);
                self.global::<ThemeMode>().set_icon_style(theme.icons.index());
                self.global::<AccentPreset>().set_index(theme.accent_index);
            }
            fn connect_chrome(&self) {
                $crate::window_chrome!(self);
            }
            fn sync_frame(&self) {
                use $crate::slint::ComponentHandle as _;
                self.global::<WindowChrome>().invoke_resized();
            }
            fn apply_see_through(&self, view: &$crate::see_through::View) {
                use $crate::slint::ComponentHandle as _;
                let chrome = self.global::<WindowChrome>();
                chrome.set_see_through(view.alpha);
                chrome.set_see_through_step(view.step);
                chrome.set_see_through_max(view.max_step);
                chrome.set_see_through_readout(view.readout.as_str().into());
                chrome.set_see_through_note(view.note.as_str().into());
            }
            fn on_see_through_set(&self, f: ::std::boxed::Box<dyn Fn(i32)>) {
                use $crate::slint::ComponentHandle as _;
                self.global::<WindowChrome>().on_see_through_set(f);
            }
            fn on_see_through_commit(&self, f: ::std::boxed::Box<dyn Fn(i32)>) {
                use $crate::slint::ComponentHandle as _;
                self.global::<WindowChrome>().on_see_through_commit(f);
            }
            fn apply_reveal(&self, on: bool, ids: &[String]) {
                use $crate::slint::ComponentHandle as _;
                let reveal = self.global::<Reveal>();
                reveal.set_on(on);
                reveal.set_count(ids.len() as i32);
                let ids: ::std::vec::Vec<$crate::slint::SharedString> =
                    ids.iter().map(|id| $crate::slint::SharedString::from(id.as_str())).collect();
                reveal.set_ids($crate::slint::ModelRc::new($crate::slint::VecModel::from(ids)));
            }
        }
    };
}
