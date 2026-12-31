//! Email service — IMAP fetch, SMTP send, SQLite cache.
//!
//! Handles OAuth2 token refresh transparently before IMAP/SMTP calls.

pub mod imap_client;
pub mod smtp_client;
pub mod db;

use crate::config::EmailAccountConfig;

const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

fn google_client_id() -> String {
    std::env::var("GOOGLE_CLIENT_ID").unwrap_or_default()
}

fn google_client_secret() -> String {
    std::env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default()
}

/// Ensure the OAuth2 access token is fresh. Refreshes in-place if expired.
///
/// If the token is expired or will expire within 5 minutes, refreshes it
/// and optionally updates the config file on disk.
pub fn ensure_fresh_token(account: &mut EmailAccountConfig, config_path: Option<&str>) -> Result<(), String> {
    if account.auth_method.as_deref() != Some("oauth2") {
        return Ok(());
    }

    let expiry = account.oauth_token_expiry.unwrap_or(0.0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();

    // Token still fresh — skip refresh
    if now < expiry - 300.0 {
        return Ok(());
    }

    let refresh_token = account.oauth_refresh_token.as_deref().unwrap_or("");
    if refresh_token.is_empty() {
        return Err("OAuth2 token expired and no refresh token available".to_string());
    }

    tracing::info!("Refreshing OAuth2 access token for {}", account.email);

    let body = format!(
        "refresh_token={}&client_id={}&client_secret={}&grant_type=refresh_token",
        urlencoding(refresh_token),
        urlencoding(&google_client_id()),
        urlencoding(&google_client_secret()),
    );

    let resp: serde_json::Value = ureq::post(GOOGLE_TOKEN_URL)
        .set("Content-Type", "application/x-www-form-urlencoded")
        .send_string(&body)
        .map_err(|e| format!("Token refresh request failed: {}", e))?
        .into_json()
        .map_err(|e| format!("Token refresh parse failed: {}", e))?;

    let new_token = resp["access_token"].as_str()
        .ok_or("No access_token in refresh response")?
        .to_string();
    let expires_in = resp["expires_in"].as_u64().unwrap_or(3600);

    account.oauth_access_token = Some(new_token);
    account.oauth_token_expiry = Some(now + expires_in as f64);

    // Persist refreshed token to config file
    if let Some(path) = config_path {
        if let Err(e) = update_config_token(
            path,
            &account.email,
            account.oauth_access_token.as_deref().unwrap_or(""),
            account.oauth_token_expiry.unwrap_or(0.0),
        ) {
            tracing::warn!("Failed to persist refreshed token: {}", e);
        }
    }

    tracing::info!("OAuth2 token refreshed for {}, expires in {}s", account.email, expires_in);
    Ok(())
}

/// Update the OAuth token in config.yaml for a specific email account.
fn update_config_token(config_path: &str, email: &str, new_token: &str, new_expiry: f64) -> Result<(), String> {
    crate::config_file::update_locked(std::path::Path::new(config_path), |content| {
        Ok(refreshed_token(content, email, new_token, new_expiry))
    })
    .map_err(|e| format!("Could not save the refreshed account ({})", e.kind()))
}

fn refreshed_token(content: &str, email: &str, new_token: &str, new_expiry: f64) -> String {
    let mut in_target_account = false;
    let mut result = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();

        // A refresh must not carry into the next account in the file we just read.
        if trimmed.starts_with("- ") || (!trimmed.is_empty() && !trimmed.starts_with('#') && line == trimmed) {
            in_target_account = false;
        }
        if let Some(value) = trimmed.trim_start_matches("- ").strip_prefix("email:") {
            in_target_account = serde_yaml::from_str::<String>(value.trim()).is_ok_and(|value| value == email);
        }

        if in_target_account && trimmed.starts_with("oauth_access_token:") {
            let indent = &line[..line.len() - line.trim_start().len()];
            result.push(format!("{}oauth_access_token: {}", indent, serde_json::Value::from(new_token)));
        } else if in_target_account && trimmed.starts_with("oauth_token_expiry:") {
            let indent = &line[..line.len() - line.trim_start().len()];
            result.push(format!("{}oauth_token_expiry: {}", indent, new_expiry));
        } else {
            result.push(line.to_string());
        }
    }

    let mut text = result.join("\n");
    if content.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn urlencoding(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                String::from(b as char)
            }
            _ => format!("%{:02X}", b),
        })
        .collect()
}

/// Resolve IMAP server from provider name.
pub fn resolve_imap_server(account: &EmailAccountConfig) -> (String, u16) {
    if let Some(ref server) = account.imap_server {
        return (server.clone(), account.imap_port);
    }
    match account.provider.as_str() {
        "gmail" => ("imap.gmail.com".to_string(), 993),
        "outlook" => ("outlook.office365.com".to_string(), 993),
        "yahoo" => ("imap.mail.yahoo.com".to_string(), 993),
        _ => ("".to_string(), account.imap_port),
    }
}

/// Resolve SMTP server from provider name.
pub fn resolve_smtp_server(account: &EmailAccountConfig) -> (String, u16) {
    if let Some(ref server) = account.smtp_server {
        return (server.clone(), account.smtp_port);
    }
    match account.provider.as_str() {
        "gmail" => ("smtp.gmail.com".to_string(), 587),
        "outlook" => ("smtp.office365.com".to_string(), 587),
        "yahoo" => ("smtp.mail.yahoo.com".to_string(), 587),
        _ => ("".to_string(), account.smtp_port),
    }
}

#[cfg(test)]
mod config_write_tests {
    use super::*;

    #[test]
    fn a_later_settings_save_keeps_the_refreshed_account_and_its_neighbour() {
        let path = std::env::temp_dir().join(format!("yos-judge-refresh-{}.yaml", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        use std::io::Write;
        file.write_all(b"email:\n  accounts:\n    - email: test@example.invalid\n      name: First\n      provider: imap\n      oauth_access_token: old\n      oauth_token_expiry: 10\n    - email: next@example.invalid\n      name: Next\n      provider: imap\n      oauth_access_token: keep\n      oauth_token_expiry: 12\n").unwrap();
        drop(file);
        update_config_token(path.to_str().unwrap(), "test@example.invalid", "fresh", 20.0).unwrap();
        crate::config_file::write_judge_section(&path, &crate::CompanionConfig::default().judge).unwrap();
        let saved = crate::CompanionConfig::from_yaml(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(saved.email.accounts[0].oauth_access_token.as_deref(), Some("fresh"));
        assert_eq!(saved.email.accounts[0].oauth_token_expiry, Some(20.0));
        assert_eq!(saved.email.accounts[1].oauth_access_token.as_deref(), Some("keep"));
        assert_eq!(saved.email.accounts[1].oauth_token_expiry, Some(12.0));
    }

    #[test]
    fn refresh_waits_for_a_settings_change_and_reads_what_it_saved() {
        use std::sync::mpsc;
        use std::time::Duration;
        let path = std::env::temp_dir().join(format!("yos-refresh-{}.yaml", std::process::id()));
        let mut file = std::fs::File::create_new(&path).unwrap();
        file.lock().unwrap();
        let target = path.clone();
        let (started, ready) = mpsc::channel();
        let (send, recv) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            started.send(()).unwrap();
            send.send(update_config_token(target.to_str().unwrap(), "test@example.invalid", "fresh", 20.0)).unwrap();
        });
        ready.recv().unwrap();
        let early = recv.recv_timeout(Duration::from_millis(150));
        use std::io::Write;
        file.write_all(b"# settings saved\nemail:\n  accounts:\n    - email: test@example.invalid\n      oauth_access_token: old\n      oauth_token_expiry: 10\n").unwrap();
        drop(file);
        let result = recv.recv_timeout(Duration::from_secs(5));
        worker.join().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(early, Err(mpsc::RecvTimeoutError::Timeout)));
        result.unwrap().unwrap();
        assert!(text.starts_with("# settings saved\n"));
        assert!(text.contains("oauth_access_token: \"fresh\"") && text.contains("oauth_token_expiry: 20\n"));
    }
}
