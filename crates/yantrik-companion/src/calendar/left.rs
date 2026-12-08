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
    delete_copy(&token, remote_id, GOOGLE_DELETE_WITHIN)
}

/// How long Take back waits for Google to delete a copy: it is the person waiting on a press.
const GOOGLE_DELETE_WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

/// DELETE the copy `remote_id` on the primary calendar, bounded in time. A copy Google says is already gone
/// (404, 410) is removed.
fn delete_copy(token: &str, remote_id: &str, within: std::time::Duration) -> Result<(), String> {
    let url = format!("{}/calendars/primary/events/{}", super::CALENDAR_API, remote_id);
    let agent = ureq::AgentBuilder::new().timeout(within).build();
    removed_or_why(agent.delete(&url).set("Authorization", &format!("Bearer {token}")).call().map(|_| ()))
}

fn removed_or_why(result: Result<(), ureq::Error>) -> Result<(), String> {
    match result {
        Ok(()) | Err(ureq::Error::Status(404 | 410, _)) => Ok(()),
        Err(e) => Err(format!("Delete event failed: {e}")),
    }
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
    fn a_copy_google_says_is_already_gone_counts_as_removed() {
        let gone = |code| removed_or_why(Err(ureq::Error::Status(code, ureq::Response::new(code, "x", "").unwrap())));
        assert_eq!((gone(404), gone(410)), (Ok(()), Ok(())));
        assert!(gone(500).is_err() && gone(403).is_err());
        assert_eq!(removed_or_why(Ok(())), Ok(()));
    }

    #[test]
    fn a_google_that_does_not_answer_is_given_up_on() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let started = std::time::Instant::now();
        let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_millis(300)).build();
        assert!(removed_or_why(agent.delete(&url).call().map(|_| ())).is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "it did not wait for ever");
    }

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
