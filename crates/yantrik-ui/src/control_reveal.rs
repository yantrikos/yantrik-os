//! The shell's `reveal {on}` action: the same press the dock's held Y makes, for tests and for the
//! VM check (design/living/plan.md, S7). The person's own; a helper is refused.

use yantrik_app_runtime::control::{Action, App as ControlSurface, Param};

pub fn actions(surface: ControlSurface) -> ControlSurface {
    surface.action(
        Action::new(
            "reveal",
            "Dim every open window of ours except what Y wrote, changed or prepared today (`on: true`), or bring them back (`on: false`). \
             The same as holding the gold Y on the dock. Only the person may call it: an agent is refused.",
        )
        .risk("standard")
        .arg(Param::flag("on").describe("true dims, false restores")),
        |args| {
            let on = args.get("on").and_then(serde_json::Value::as_bool).ok_or("reveal needs `on`: true or false.")?;
            // The person's own, as `take_back` is: a token is not enough, a Mind View process or the companion
            // is a Mind too (`person_only`).
            if !crate::person_only::is_the_person(yantrik_app_runtime::control::agent_is_calling(), &crate::mind_view::requester_now()) {
                return Err("Only the person can dim their windows. Nothing was changed.".into());
            }
            Ok(crate::reveal::act(on))
        },
    )
}
