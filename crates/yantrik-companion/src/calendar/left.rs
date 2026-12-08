//! A push to Google is something leaving this machine (#1557): the shell is told, and counts it.

/// What `left_today` names the place as: "1 event, to Google Calendar".
pub const GOOGLE: &str = "Google Calendar";

/// Tell the shell one event was pushed to Google. `remote_id` is only for the log line of a failure.
pub fn to_google(remote_id: &str) -> Result<(), String> {
    yantrik_companion_tools::app_act::tell_the_shell_it_left("calendar", "push_to_google", GOOGLE).map_err(|e| format!("{e} (event {remote_id})"))
}

/// Whether the companion made this call on an app (`record_made` from the shell's own process): see
/// `yantrik_companion_tools::app_act::was_own_call`.
pub fn was_own_call(app: &str, action: &str, args_sha: &str) -> bool {
    yantrik_companion_tools::app_act::was_own_call(app, action, args_sha)
}
