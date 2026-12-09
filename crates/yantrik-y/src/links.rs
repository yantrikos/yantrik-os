//! A link pressed in the bubble's answer (#1499). The answer is the model's words, so nothing opens
//! but on the person's press, and then not here: the shell reads the address as the Lens does and
//! opens it, or refuses (`ask_about_window_open_link`). This only carries the press to it, off the
//! UI thread.

use slint::ComponentHandle;

use crate::{BubbleView, ReplyActions};

/// Call `open` with the address of each link pressed in the view's answer.
pub fn wire(view: &BubbleView, open: impl Fn(String) + 'static) {
    view.global::<ReplyActions>()
        .on_open_link(move |url| open(url.to_string()));
}

/// The press, on a thread of its own: the shell's answer is dropped unless it is a refusal, which
/// is logged (the line is on the person's own terminal, never in the bubble).
pub fn open_by_the_shell(url: String) {
    let _ = std::thread::Builder::new()
        .name("open-link".into())
        .spawn(move || {
            if let Err(why) = crate::shell::open_link(&url) {
                eprintln!("yantrik-y: a link was not opened: {why}");
            }
        });
}
