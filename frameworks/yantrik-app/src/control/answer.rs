//! Keep the screen check outside the entire dispatch, including work left for later.
use super::*;

impl ServiceHandler for ControlRpc {
    fn service_id(&self) -> &str {
        &self.service_id
    }

    /// The transport's older entry point. Kept so the trait is satisfied for any caller that
    /// still uses it; it means "nobody said who was calling", which is exactly what `None` is.
    fn handle(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ServiceError> {
        self.handle_from(method, params, None)
    }

    fn handle_from(
        &self,
        method: &str,
        params: serde_json::Value,
        peer: Option<PeerCred>,
    ) -> Result<serde_json::Value, ServiceError> {
        let who = peer.map(Caller::from);
        let _channel = ChannelScope::enter(self.channel);
        if self.app_id == "shell" && method == "app.describe" && params["lock_only"] == true {
            return on_ui_thread(who, |reg| serde_json::json!({ "locked": reg.screen_locked() })).map_err(unanswered);
        }
        yantrik_surface::lock::answer(
            &self.app_id, method, &params, peer,
            || on_ui_thread(who, |reg| reg.locked_description()).map_err(unanswered),
            || self.answer(method, &params, who),
        )
    }
}

impl ControlRpc {
    fn answer(&self, method: &str, params: &serde_json::Value, who: Option<Caller>) -> Result<serde_json::Value, ServiceError> {
        // The agent the call arrived as, kept for the view read again after deferred work: that
        // read is a describe of the app's state, and a state that tells an agent less than the
        // person (the shell's, #475) has to know it is an agent reading, token and all.
        let token = params.get(AGENT_TOKEN).and_then(|v| v.as_str()).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let (act, by_agent, facts) = (params.get("action").and_then(|v| v.as_str()).unwrap_or_default().to_string(), token.is_some(), made::act_facts(params, who.as_ref()));
        // Nothing left over from an earlier call on this thread can be taken for this one's.
        LATER_HANDED.with(|cell| cell.borrow_mut().take());
        let answer = self.dispatch(method, params, who);
        let later = LATER_HANDED.with(|cell| cell.borrow_mut().take());
        let done = match (answer, later) {
            // The work runs here, off the UI thread, and the view beside its result is read
            // again on the UI thread once it has — under Private mode as it is then.
            (Ok(envelope), Some(later)) if matches!(method, "app.act" | "app.press") => {
                let to = ReplyTo { pid: who.map(|c| c.pid), surface: &self.app_id };
                finish_later_published(envelope, later, to, move |private| {
                    on_ui_thread(who, move |reg| {
                        let _agent = AgentTokenScope::enter(token);
                        reg.published(private)
                    })
                    .ok()
                })
            }
            (answer, _) => answer,
        };
        // On the final reply, which is when an explicit-settle action's object and key exist; `app.act` only.
        if let (Ok(reply), "app.act") = (&done, method) {
            made::after_act(&self.app_id, who, by_agent, &act, facts, reply);
        }
        done
    }
}
