//! A push to Google is something leaving this machine (#1557): the shell is told, and counts it. And what
//! Take back does about the Google copy of an event it removes.

use std::sync::Mutex;

use crate::config::EmailAccountConfig;

/// What `left_today` names the place as: "1 event, to Google Calendar".
pub const GOOGLE: &str = "Google Calendar";

/// How many times the shell is asked before the push is reported as not counted.
const TRIES: u32 = 3;

/// The accounts the calendar tools were registered with, kept so that Take back can remove a Google copy
/// through the same path that pushed it.
static ACCOUNTS: Mutex<Option<(Vec<EmailAccountConfig>, Option<String>)>> = Mutex::new(None);

pub fn remember_accounts(accounts: &[EmailAccountConfig], preferred: Option<&str>) {
    *ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()) = Some((accounts.to_vec(), preferred.map(str::to_string)));
}

/// Tell the shell one event was pushed to Google (`object_id` is the event here, `remote_id` the copy there, so
/// that Take back can remove the copy). Asked up to [`TRIES`] times; `Err` says why the push is not counted.
pub fn to_google(object_id: &str, remote_id: &str) -> Result<(), String> {
    tell(TRIES, &|| yantrik_companion_tools::app_act::tell_the_shell_it_left("calendar", "push_to_google", GOOGLE, object_id, remote_id), &std::thread::sleep)
}

fn tell(tries: u32, ask: &dyn Fn() -> Result<(), String>, pause: &dyn Fn(std::time::Duration)) -> Result<(), String> {
    let mut last = String::new();
    for round in 0..tries {
        match ask() {
            Ok(()) => return Ok(()),
            Err(why) => last = why,
        }
        if round + 1 < tries {
            pause(std::time::Duration::from_millis(300 * u64::from(round + 1)));
        }
    }
    tracing::warn!(why = %last, "the shell was not told of a push to Google");
    Err(last)
}

/// The sentence the tool adds to its answer when the shell could not be told.
pub fn note(told: &Result<(), String>) -> String {
    match told {
        Ok(()) => String::new(),
        Err(why) => format!("The desktop could not be told about this copy on Google Calendar ({why}), so it is not counted in what left this machine today.\n"),
    }
}

/// Remove the Google copy `remote_id` of an event Take back removed here, with the account that pushed it.
pub fn remove_from_google(remote_id: &str) -> Result<(), String> {
    let kept = ACCOUNTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (accounts, preferred) = kept.ok_or("no Google account is connected on this desktop")?;
    let token = super::sync::token_for(&accounts, preferred.as_deref())?;
    super::delete_event(&token, None, remote_id)
}

/// Whether the companion made this call on an app (`record_made` from the shell's own process): see
/// `yantrik_companion_tools::app_act::was_own_call`.
pub fn was_own_call(app: &str, action: &str, args_sha: &str) -> bool {
    yantrik_companion_tools::app_act::was_own_call(app, action, args_sha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_lost_report_is_asked_again_and_then_said_in_the_answer() {
        let calls = Cell::new(0);
        let flaky = || { calls.set(calls.get() + 1); if calls.get() < 3 { Err("the shell did not answer".to_string()) } else { Ok(()) } };
        assert_eq!(tell(3, &flaky, &|_| {}), Ok(()));
        assert_eq!(calls.get(), 3);
        let down = || Err("the shell did not answer".to_string());
        let told = tell(3, &down, &|_| {});
        assert!(note(&told).contains("not counted in what left this machine today") && note(&told).contains("did not answer"));
        assert_eq!(note(&Ok(())), "");
    }
}
