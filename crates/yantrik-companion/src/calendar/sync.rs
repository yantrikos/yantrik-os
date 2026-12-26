//! Google Calendar, pulled into the machine's own calendar rather than beside it.
//!
//! The old shape was local-first into SQLite: a Google event was cached in the companion's
//! database and a local event was written there too, so the Calendar app showed neither. The sync
//! now writes through `calendar-service`, keyed on the event's id at Google, which does two
//! things at once — a synced event appears in the Calendar app like any other, and syncing the
//! same week twice edits the same file instead of storing a second copy of everything.
//!
//! With no OAuth2 account configured this is a quiet no-op, as it was before. The calendar works
//! without Google and always did; that is not the part that was broken.
//!
//! ## What this does not do
//!
//! **Events deleted at Google are not removed here.** The old code deleted a date range from its
//! cache before re-inserting, which made a remote deletion disappear and took every local event
//! in the range with it — that range delete is one of the reasons an appointment made through the
//! mind could vanish. Doing it properly needs Google's own sync tokens, so that "not in this
//! answer" can be told apart from "not in this page of this answer", and that is not built. A
//! meeting cancelled in Google's web UI stays on this machine's calendar until it is deleted here.
//!
//! **Pages.** `list_events_page` asks for 100 events and `pulled::follow_pages` follows `nextPageToken` for up to ten pages. A
//! window with a token left is not recorded as pulled, so the plain commands do not say "free" over days that may have been cut
//! short.

use crate::calendar::backend::CalendarBackend;
use crate::calendar::pulled;
use crate::calendar::stamps;
use crate::config::EmailAccountConfig;
use chrono::{Local, NaiveDate, TimeZone};
use yantrik_ipc_contracts::calendar::UpsertRemoteEventParams;

/// How many events one pull asks Google for. `list_events` does not follow the next page.
const PAGE: usize = 100;

/// What one pull did.
#[derive(Debug, Default, Clone)]
pub struct Sync {
    /// False when there is no OAuth2 account, or the last pull is still fresh.
    pub attempted: bool,
    /// Events written through to the calendar service.
    pub stored: usize,
    /// Why it did not finish, in Google's words or the service's. Absent when it did.
    pub note: Option<String>,
}

fn now_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// A fresh access token for the account the calendar is configured to use, or why there is none.
///
/// Calendar reuses the email account's tokens — same Google Cloud project — which is why an
/// account has to exist at all for any of this to happen. `preferred` is `calendar.account` from
/// the config, matched on name or address; it was read and then thrown away before, so a machine
/// with two Google accounts synced whichever happened to be first.
pub fn token_for(
    accounts: &[EmailAccountConfig],
    preferred: Option<&str>,
) -> Result<String, String> {
    let mut account = pick(accounts, preferred)
        .ok_or("no OAuth2 email account is configured, so there is no Google calendar to sync")?;

    let config_path = std::env::var("YANTRIK_CONFIG").ok().or_else(|| {
        let path = "/opt/yantrik/config.yaml";
        if std::path::Path::new(path).exists() {
            Some(path.to_string())
        } else {
            None
        }
    });

    super::get_access_token(&mut account, config_path.as_deref())
}

/// The OAuth2 account to sync with: the one named in the config, else the first there is.
fn pick(accounts: &[EmailAccountConfig], preferred: Option<&str>) -> Option<EmailAccountConfig> {
    let oauth = |a: &&EmailAccountConfig| a.auth_method.as_deref() == Some("oauth2");
    if let Some(name) = preferred {
        let lower = name.to_lowercase();
        if let Some(found) = accounts.iter().filter(oauth).find(|a| {
            a.name.to_lowercase().contains(&lower) || a.email.to_lowercase().contains(&lower)
        }) {
            return Some(found.clone());
        }
    }
    accounts.iter().find(oauth).cloned()
}

/// True when an account exists to sync with at all.
pub fn configured(accounts: &[EmailAccountConfig]) -> bool {
    accounts.iter().any(|a| a.auth_method.as_deref() == Some("oauth2"))
}

/// Pull `from..=to` from Google into the calendar service.
///
/// `force` skips the freshness gate, for a search that has to see what is there now rather than
/// what was there half an hour ago.
pub fn pull(
    accounts: &[EmailAccountConfig],
    preferred: Option<&str>,
    backend: &dyn CalendarBackend,
    from: NaiveDate,
    to: NaiveDate,
    force: bool,
) -> Sync {
    if !configured(accounts) {
        return Sync::default();
    }

    // The gate is by days: a pull of Tuesday does not hold back Wednesday's, and `pulled` keeps which days were covered for the
    // plain commands, which say "free" only over days that were read.
    let now = now_secs();
    let kept = pulled::path();
    let windows = kept.as_deref().map(pulled::read).unwrap_or_default();
    if !pulled::needs_pull(&windows, from, to, now, force) {
        return Sync::default();
    }

    let token = match token_for(accounts, preferred) {
        Ok(t) => t,
        Err(e) => return Sync { attempted: true, stored: 0, note: Some(e) },
    };

    let (Some(time_min), Some(time_max)) = (rfc3339_start(from), rfc3339_end(to)) else {
        return Sync {
            attempted: true,
            stored: 0,
            note: Some(format!("could not express {from}..{to} as a time range")),
        };
    };

    let listed = pulled::follow_pages(
        |page| super::list_events_page(&token, None, Some(&time_min), Some(&time_max), PAGE, None, page),
        pulled::MAX_PAGES,
    );
    let (remote, whole_window) = match listed {
        Ok(got) => got,
        Err(e) => return Sync { attempted: true, stored: 0, note: Some(e) },
    };

    let mut stored = 0usize;
    let mut refused: Vec<String> = Vec::new();
    for event in &remote {
        let Some(params) = as_upsert(event) else {
            refused.push(format!("{}: no time this calendar can keep", event.summary));
            continue;
        };
        match backend.upsert_remote(&params) {
            Ok(_) => stored += 1,
            Err(e) => refused.push(format!("{}: {}", event.summary, e)),
        }
    }

    // Only a pull that reached the service, and was the whole window, counts as done. Recording it after a failure would hold
    // the gate shut for half an hour over an outage that lasted a second; a window Google had more of (a page token left after
    // the pages followed) is not said to be read.
    if refused.is_empty() && whole_window {
        if let Some(kept) = &kept {
            if let Err(e) = pulled::write(kept, &pulled::with_pulled(windows, from, to, now)) {
                tracing::warn!(error = %e, "could not keep which days were pulled");
            }
        }
    }
    if refused.is_empty() && !whole_window {
        return Sync { attempted: true, stored, note: Some(format!("Google has more than the {} events that were read for these days, so some may be missing.", remote.len())) };
    }

    Sync {
        attempted: true,
        stored,
        note: if refused.is_empty() {
            None
        } else {
            Some(format!("{} of {} not stored: {}", refused.len(), remote.len(), refused.join("; ")))
        },
    }
}

/// One Google event as the service's upsert reads it, or `None` if its times are not times.
fn as_upsert(event: &super::CalEvent) -> Option<UpsertRemoteEventParams> {
    let (start, end) = if event.is_all_day {
        stamps::all_day_bounds(&event.start, &event.end)?
    } else {
        (stamps::to_store_stamp(&event.start)?, stamps::to_store_stamp(&event.end)?)
    };
    Some(UpsertRemoteEventParams {
        remote_id: event.id.clone(),
        title: if event.summary.trim().is_empty() { "(no title)".to_string() } else { event.summary.clone() },
        start,
        end,
        description: event.description.clone().unwrap_or_default(),
        location: event.location.clone().filter(|s| !s.is_empty()),
        is_all_day: event.is_all_day,
        attendees: Vec::new(),
    })
}

// `earliest` and `latest` rather than `single`: a local time on the night a zone shifts can be
// ambiguous or not exist at all, and a window that widens by an hour once a year is better than a
// sync that refuses to run that night.
fn rfc3339_start(day: NaiveDate) -> Option<String> {
    let naive = day.and_hms_opt(0, 0, 0)?;
    Some(Local.from_local_datetime(&naive).earliest()?.to_rfc3339())
}

fn rfc3339_end(day: NaiveDate) -> Option<String> {
    let naive = day.and_hms_opt(23, 59, 59)?;
    Some(Local.from_local_datetime(&naive).latest()?.to_rfc3339())
}
