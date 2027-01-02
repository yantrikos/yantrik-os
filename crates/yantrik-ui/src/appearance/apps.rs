//! Every open app is told at once that the look changed (`app.look`), so one press changes them
//! together. An app that does not answer reads the same files a few seconds later by itself.

use std::time::{Duration, Instant};

/// The method, as the framework spells it (`frameworks/yantrik-app/src/control/look.rs`).
const METHOD: &str = "app.look";
const LIMIT: Duration = Duration::from_millis(500);

/// On a worker, never on the UI thread.
pub fn tell() {
    let open = crate::reveal::open_apps(&crate::toplevel_watch::windows().unwrap_or_default());
    for app in open {
        std::thread::spawn(move || {
            if call(app).is_err() {
                tracing::info!(app, "the look: an app did not answer; it follows by itself");
            }
        });
    }
}

fn call(app: &str) -> Result<(), String> {
    let by = Instant::now() + LIMIT;
    let dir = yantrik_ipc_transport::server::socket_dir();
    let address = crate::control_approvals::surface_address_by(&dir, app, by).ok_or("it did not answer")?;
    let left = by.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
    yantrik_ipc_transport::SyncRpcClient::new(&address)
        .with_timeout(left)
        .call(METHOD, serde_json::json!({}))
        .map(|_| ())
        .map_err(|e| e.message)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_method_is_the_frameworks() {
        assert_eq!(super::METHOD, yantrik_app_runtime::control::look::METHOD);
    }
}
