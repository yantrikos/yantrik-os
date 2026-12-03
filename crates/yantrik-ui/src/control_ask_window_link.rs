//! `ask_about_window_open_link` (#1499): a link in Y's answer, pressed by the person.
//!
//! The bubble draws a reply with the Lens's renderer, so a link in it looks and reads as one in
//! the Lens (`yantrik_ui_kit::reply::links`). Pressing it asks the shell to open it, here, and the
//! shell opens it exactly as it opens the Lens's: `open_url::normalized` (only a whole http(s)
//! address, parsed as a browser parses it, a `\` a `/`), then `open_url::open`. The answer's words
//! are a model's, so nothing is opened but on that press, and nothing else comes of it: no write
//! to the Mind and no turn. Answered to the installed `yantrik-y` only, judged as the ask is.

use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

pub(crate) const OPEN_LINK: &str = "ask_about_window_open_link";

/// Open `url` through `opener` once the shell's own reading of it says it is a web address. The
/// opener gets the normalized address, never the one the model wrote.
pub(crate) fn open_with(
    url: &str,
    opener: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    let address = crate::open_url::normalized(url)?;
    opener(&address)
}

/// The act: judge the caller, then open as the Lens does.
fn open_link(args: &serde_json::Value) -> Result<serde_json::Value, String> {
    crate::control_ask_window::caller_ok()?;
    open_with(args["url"].as_str().unwrap_or(""), crate::open_url::open)?;
    Ok(serde_json::json!({ "opened": true }))
}

pub(crate) fn actions(surface: ControlSurface) -> ControlSurface {
    surface.action(
        Action::new(
            OPEN_LINK,
            "Y Anywhere: open a link the person pressed in the bubble's answer, the way the Lens opens its own. Only a whole \
             http(s) address is opened. Answers only the installed yantrik-y",
        )
        .arg(Param::text("url").describe("The link's address")),
        open_link,
    )
}

#[cfg(test)]
#[path = "control_ask_window_link_tests.rs"]
mod tests;
