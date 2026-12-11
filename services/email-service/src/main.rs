//! Email service — IMAP fetch, SMTP send, folder management via JSON-RPC.
//!
//! Reads account configuration from environment or config file.
//! Supports Gmail, Outlook, Yahoo, iCloud, and custom IMAP/SMTP servers.
//!
//! Methods:
//!   email.accounts        { }                                      → AccountsResult
//!   email.test_account    AccountSettings                          → TestAccountResult
//!   email.save_account    AccountSettings                          → EmailAccountSummary
//!   email.remove_account  { account_id }                           → { removed }
//!   email.vault_opened    { }                                      → { migrating }   (the shell only)
//!   email.oauth_begin     { provider }                             → OAuthBeginResult
//!   email.oauth_status    { flow_id }                              → OAuthStatus
//!   email.oauth_cancel    { flow_id }                              → { cancelled }
//!   email.list_folders    { account_id }                           → Vec<EmailFolder>
//!   email.list_messages   { account_id, folder, page?, per_page? } → Vec<EmailSummary>
//!   email.get_message     { account_id, folder?, message_id }      → EmailDetail
//!   email.send_message    { account_id, to, subject, body, ... }   → ()
//!   email.mark_read       { account_id, folder?, message_id, read } → ()
//!   email.mark_starred    { account_id, folder?, message_id, starred }       → ()
//!   email.move_message    { account_id, folder?, message_id, target_folder } → ()
//!   email.delete_message  { account_id, folder?, message_id }                → ()
//!   email.search          { account_id, folder?, query }                     → Vec<EmailSummary>
//!
//! Every method that acts on listed messages takes an optional `folder`: IMAP UIDs are
//! per-mailbox, so a message listed from Spam can only be fetched from Spam. Omitted means
//! INBOX, which is all older callers ever asked about (#275). Star, move, delete and search
//! hardcoded INBOX for longer, and a delete of a Spam row could destroy a different INBOX
//! message; they take the folder too now, and the two that cannot be undone log it whenever a
//! caller still leans on the default (#288).
//!
//! `email.accounts` is the one that had to exist. Everything else here needs a mail server, so
//! the only question the app could ask was one whose failure meant three different things at
//! once — no account, a bad password, or an IMAP host that is down — and the app read all three
//! as "no account configured". `accounts` answers from the config file alone, without a socket
//! to anywhere, so "nothing is configured" is a different answer from "the mailbox would not
//! open", and both are different from this service not running at all.

mod accounts;
mod connect;
mod envelope;
mod folders;
mod google;
mod imap_text;
mod oauth;
mod secrets;
mod setup;
mod store;

use std::sync::Arc;
use std::time::Duration;

use accounts::Account;
use setup::{imap_try, parse_settings, try_account};
use store::{AccountStore, Doing};
use yantrik_foundation::vault::opening;
use yantrik_ipc_contracts::email::*;
use yantrik_service_sdk::credentials::ShellVault;
use yantrik_service_sdk::prelude::*;

/// How long any single network step may take: the TCP connect, and then each read and write on
/// the socket afterwards.
///
/// There was no bound at all before this, which meant a mail server that accepted a connection
/// and then said nothing held the request until the operating system gave up minutes later. The
/// app calls this service from a window; a person watching one is owed an answer.
const NET_TIMEOUT: Duration = Duration::from_secs(8);

/// Nothing is configured, as distinct from something being wrong. The app tells these apart by
/// asking `email.accounts`; this code is for the callers that do not.
const NO_ACCOUNT: i32 = -32001;

fn main() {
    let handler = EmailHandler::new();
    handler.move_secrets_into_the_vault();
    ServiceBuilder::new("email").handler(handler).run();
}

/// How often, and how many times, a migration that left secrets behind asks again, as the shell's
/// own does for the providers' keys: the vault may only be slow to start.
const MIGRATE_EVERY: Duration = Duration::from_secs(60);
const MIGRATE_TIMES: usize = 60;

// ── Account configuration ────────────────────────────────────────────

struct EmailHandler {
    config_path: std::path::PathBuf,
    /// The accounts file and the credential vault, kept in step (`store.rs`). Cloned into the
    /// Google sign-in's background thread, which writes the account it just verified and outlives
    /// the request that started it.
    store: AccountStore,
    /// The Google sign-ins this service is in the middle of.
    flows: oauth::Flows,
}

impl EmailHandler {
    fn new() -> Self {
        let config_path = accounts::config_path();
        Self {
            store: AccountStore::new(config_path.clone(), Arc::new(ShellVault::new())),
            config_path,
            flows: oauth::Flows::default(),
        }
    }

    /// Move an older service's clear-text passwords into the shell's vault, now and whenever it
    /// can: it may be shut at start, so this asks again every minute for an hour and once more at
    /// each opening (`vault_opened`). Counts only are logged.
    fn move_secrets_into_the_vault(&self) {
        let store = self.store.clone();
        let pass: opening::Pass = Arc::new(move |when| migrate_and_say(&store, when));
        if let Err(e) = opening::until_done("email-secrets-migrate", pass, MIGRATE_EVERY, MIGRATE_TIMES) {
            tracing::warn!(error = %e, "no thread to move mail passwords into the vault");
        }
    }

    fn all_accounts(&self) -> Result<Vec<Account>, ServiceError> {
        self.store.accounts().map_err(|message| ServiceError { code: -32000, message })
    }

    /// The account a mail request is about, ready to sign in with.
    ///
    /// Two things, not one, and the second is why this is not just a lookup: an OAuth account's
    /// access token lasts an hour, so every mail method has to be able to find one that expired
    /// while nobody was looking and renew it before the socket is opened. That happens here, once,
    /// rather than in each of the nine IMAP functions below.
    ///
    /// The refusal says which of the two things is true: there is no account at all, or the one
    /// that was asked for is not among those there.
    fn get_account(&self, account_id: &str) -> Result<Account, ServiceError> {
        let all = self.all_accounts()?;
        if all.is_empty() {
            return Err(ServiceError {
                code: NO_ACCOUNT,
                message: format!(
                    "no email account is configured; add one in the Email app, or write {}",
                    self.config_path.display()
                ),
            });
        }
        let account =
            accounts::pick(&all, Some(account_id)).cloned().ok_or_else(|| ServiceError {
                code: -32000,
                message: format!(
                    "no account called `{account_id}`; this machine has: {}",
                    all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(", ")
                ),
            })?;
        // The secrets come out of the vault now, for this call, or the call is refused with
        // "Mail is waiting for the vault": no mail server is dialled without them.
        let account = self.store.resolve(account).map_err(store::StoreError::into_service_error)?;
        self.with_fresh_token(account)
    }

    /// Renew an OAuth account's access token if it is spent, and write the new one down.
    ///
    /// A password account passes straight through. For an OAuth one this is the difference
    /// between a mailbox that works tomorrow morning and one that stopped an hour after it was
    /// set up: Google's access tokens last 3600 seconds and nothing else in this service would
    /// ever ask for another.
    ///
    /// The new token is persisted because the alternative is refreshing on every single call —
    /// nine IMAP methods, each opening its own session — which would turn one sign-in into a
    /// token request per click and get the client rate-limited.
    fn with_fresh_token(&self, account: Account) -> Result<Account, ServiceError> {
        if !account.use_oauth {
            return Ok(account);
        }
        if !google::needs_refresh(account.oauth_expires_at, oauth::now()) {
            return Ok(account);
        }

        let Some(refresh_token) = account.oauth_refresh_token.clone().filter(|t| !t.is_empty())
        else {
            return Err(ServiceError {
                code: -32000,
                message: format!(
                    "Google sign-in expired \u{2014} sign in again. {} signs in with Google and \
                     this machine has nothing to renew its access with.",
                    account.email
                ),
            });
        };

        let client = google::client().map_err(|why| ServiceError {
            code: -32000,
            message: format!(
                "{} signs in with Google and this build cannot renew its access: {why}",
                account.email
            ),
        })?;

        let tokens = oauth::refresh(&client, &refresh_token).map_err(|message| ServiceError {
            code: -32000,
            // Already named and already redacted by `oauth::refresh`. A revoked refresh token
            // arrives here as "Google sign-in expired — sign in again", which is the whole point:
            // it is not an authentication failure to be retried, it is a grant that is gone.
            message,
        })?;

        let mut refreshed = account.clone();
        refreshed.oauth_token = Some(tokens.access.clone());
        refreshed.oauth_refresh_token = Some(tokens.refresh.clone());
        refreshed.oauth_expires_at = Some(tokens.expires_at);

        // Written down, and a failure to write is reported rather than swallowed: a service that
        // kept renewing because it could not remember the answer would look like it was working
        // while making a token request per mail click. The tokens go to the vault, the time they
        // stop working to the file.
        let kept = self
            .store
            .store_refreshed(&account, &tokens.access, &tokens.refresh, tokens.expires_at)
            .map_err(store::StoreError::into_service_error)?;
        if kept {
            tracing::info!(account = %account.id, "Google access token renewed");
        } else {
            tracing::warn!(
                account = %account.id,
                "the account was removed while its Google token was being renewed"
            );
        }
        Ok(refreshed)
    }

    /// What `email.accounts` says about Google sign-in, and what `oauth_begin` needs.
    fn google_client(&self) -> Result<google::GoogleClient, String> {
        google::client()
    }

    /// Start a Google sign-in.
    ///
    /// The closure handed to the flow is where this service's own rules live: sign in over IMAP
    /// with the token *before* anything is written, then upsert and read back from disk, exactly
    /// as `save_account` does. Nothing gets into the accounts file on the strength of a token
    /// Google issued — a token is not a mailbox that opened.
    fn begin_google(&self) -> Result<OAuthBeginResult, ServiceError> {
        let client = self.google_client().map_err(|message| ServiceError {
            code: -32000,
            message,
        })?;

        let store = self.store.clone();
        let finish: oauth::Finish = Arc::new(move |email: &str, tokens: &google::Tokens| {
            let (imap_server, imap_port, smtp_server, smtp_port) = accounts::GOOGLE_SERVERS;
            let candidate = Account {
                id: accounts::id_for(email),
                email: email.to_string(),
                provider: "gmail".to_string(),
                imap_server: imap_server.to_string(),
                imap_port,
                smtp_server: smtp_server.to_string(),
                smtp_port,
                use_oauth: true,
                oauth_token: Some(tokens.access.clone()),
                oauth_refresh_token: Some(tokens.refresh.clone()),
                oauth_expires_at: Some(tokens.expires_at),
                ..Account::default()
            };

            // The mailbox, before the file. Gmail refuses XOAUTH2 with a token whose scope is
            // wrong, and "Google said yes" and "the mailbox opened" are two different facts.
            let attempt = connect::Attempt::new("IMAP", imap_server, imap_port);
            match imap_session(&candidate) {
                Ok(mut session) => {
                    let _ = session.logout();
                }
                Err(raw) => {
                    return Err(connect::name_oauth_failure(
                        &attempt,
                        &raw,
                        &candidate.secrets(),
                    ))
                }
            }

            // The tokens into the vault, read back, and then the account into the file.
            let saved = store
                .save_google(email, &tokens.access, &tokens.refresh, tokens.expires_at)
                .map_err(|e| e.into_service_error().message)?;
            tracing::info!(account = %saved.id, "account saved from a Google sign-in");
            Ok(saved)
        });

        self.flows
            .begin(client, finish)
            .map_err(|message| ServiceError { code: -32000, message })
    }
}

impl ServiceHandler for EmailHandler {
    fn service_id(&self) -> &str {
        "email"
    }

    /// The methods that change anything (send mail, delete or move it on the server, store an
    /// account and its password) answer the desktop's own programs only (#161): the Email app, the
    /// shell's companion and the `yantrik` CLI. `send_message` has no graded door at all, on
    /// purpose: mail that has gone cannot be taken back.
    fn handle_from(
        &self,
        method: &str,
        params: serde_json::Value,
        peer: Option<yantrik_service_sdk::PeerCred>,
    ) -> Result<serde_json::Value, ServiceError> {
        if matches!(
            method,
            method::SAVE_ACCOUNT
                | method::REMOVE_ACCOUNT
                | method::OAUTH_BEGIN
                | method::OAUTH_CANCEL
                | method::SEND_MESSAGE
                | method::MARK_READ
                | method::MARK_STARRED
                | method::MOVE_MESSAGE
                | method::DELETE_MESSAGE
        ) {
            yantrik_service_sdk::desktop_programs_only(peer, method)?;
        }
        // Only the shell knows when its vault opens, and a caller that could say so falsely would
        // only make this service try its migration early; it still answers the shell alone.
        if method == method::VAULT_OPENED {
            yantrik_ipc_transport::owner::must_be_the_shell(peer)
                .map_err(|message| ServiceError { code: -32001, message })?;
        }
        self.handle(method, params)
    }

    fn handle(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ServiceError> {
        // Before an account is looked up or a socket opened: text from a caller never reaches an
        // IMAP command unchecked (`imap_text`).
        imap_text::check_params(&params)?;
        let account_id = params["account_id"]
            .as_str()
            .unwrap_or("default");

        match method {
            // Answers from the config file, never from a mail server. The whole point is that it
            // can answer on a machine with no network at all.
            method::ACCOUNTS => {
                let all = self.all_accounts()?;
                Ok(serde_json::to_value(AccountsResult {
                    accounts: accounts::summaries(&all),
                    config_path: self.config_path.display().to_string(),
                    // Said out loud rather than assumed, and true only while an older service's
                    // clear-text password is still in the file (`accounts.rs`): the app puts
                    // this on the screen beside the field the password is typed into.
                    secrets_are_plaintext: all.iter().any(Account::held_in_file),
                    // Asked here, on the call the app makes on every look, so it can say "Mail is
                    // waiting for the vault" and stop asking the mail server for anything.
                    waiting_for_vault: self.store.waiting_for_vault(&all),
                    // Answered here because this is the call the app already makes on every
                    // load, and because the screen has to know before it draws the button. A
                    // "Sign in with Google" that cannot work is the dead control this whole
                    // flow replaces; when there is no client id the screen says so in words
                    // and points at the App Password path, which does work.
                    google_sign_in: google::availability(&self.google_client()),
                })
                .unwrap())
            }

            // Answers as soon as the loopback socket is bound, which is microseconds. Everything
            // slow — the person at the browser, the token exchange, the IMAP sign-in — happens on
            // a thread, and `oauth_status` is how the app finds out.
            method::OAUTH_BEGIN => {
                // There is one provider and it is named, rather than assumed, so a caller asking
                // for something else is told no instead of being signed in to Google.
                let provider = params["provider"].as_str().unwrap_or("google").trim().to_lowercase();
                if provider != "google" && provider != "gmail" {
                    return Err(ServiceError {
                        code: -32602,
                        message: format!(
                            "there is no `{provider}` sign-in here; this service can start a \
                             Google one. Other providers work from the account form with an app \
                             password."
                        ),
                    });
                }
                Ok(serde_json::to_value(self.begin_google()?).unwrap())
            }

            method::OAUTH_STATUS => {
                let flow_id = require_str(&params, "flow_id")?;
                let status = self.flows.status(flow_id).ok_or_else(|| ServiceError {
                    code: -32602,
                    // Not "waiting". A flow this service has never heard of, or one it has
                    // already forgotten, is a different thing from one that has not finished,
                    // and an app told "waiting" for it would poll until its own deadline.
                    message: "that sign-in is not one this service is waiting for; it may have \
                              been cancelled, or finished long enough ago to be forgotten. Start \
                              it again."
                        .to_string(),
                })?;
                Ok(serde_json::to_value(status).unwrap())
            }

            method::OAUTH_CANCEL => {
                let flow_id = require_str(&params, "flow_id")?;
                let cancelled = self.flows.cancel(flow_id);
                Ok(serde_json::json!({ "cancelled": cancelled }))
            }

            // Try the settings and store nothing. Both halves are reported: an account that can
            // read mail and cannot send it is a real state, and one word for both hides it.
            method::TEST_ACCOUNT => {
                let settings = parse_settings(&params)?;
                accounts::refuse_bad_settings(&settings)
                    .map_err(|message| ServiceError { code: -32602, message })?;
                Ok(serde_json::to_value(try_account(&settings)).unwrap())
            }

            // Verified before it is written. An account that cannot sign in is not an account,
            // and storing it would move the app to "configured" while every later call failed —
            // which is the fault this whole file was opened for, one layer up.
            //
            // The password goes into the shell's vault, read back, before the account goes into
            // the file; a shut vault is asked first so no mailbox sign-in is spent on an account
            // that could not be kept.
            method::SAVE_ACCOUNT => {
                let settings = parse_settings(&params)?;
                accounts::refuse_bad_settings(&settings)
                    .map_err(|message| ServiceError { code: -32602, message })?;
                self.store.check_open(Doing::Saving).map_err(store::StoreError::into_service_error)?;

                let attempt = connect::Attempt::new(
                    "IMAP",
                    &settings.imap_server,
                    settings.imap_port,
                );
                if let Err(raw) = imap_try(&settings) {
                    return Err(ServiceError {
                        code: -32000,
                        message: connect::name_failure(&attempt, &raw, &settings.password),
                    });
                }

                // The answer is the account as it is now stored, read back from the file.
                let saved = self
                    .store
                    .save_settings(&settings)
                    .map_err(store::StoreError::into_service_error)?;
                tracing::info!(account = %saved.id, "account saved");
                Ok(serde_json::to_value(saved).unwrap())
            }

            // The account and its vault entry, together: a shut vault refuses, so a secret is
            // never left behind by an account that has gone from the list.
            method::REMOVE_ACCOUNT => {
                let wanted = require_str(&params, "account_id")?;
                let removed = self.store.remove(wanted).map_err(store::StoreError::into_service_error)?;
                if removed {
                    tracing::info!("account removed");
                }
                Ok(serde_json::json!({ "removed": removed }))
            }

            // The shell opened the vault. What this service moved aside for it, and the mail it
            // paused, go on: the migration asks again, and the next call finds the secrets.
            method::VAULT_OPENED => {
                let spawned = std::thread::Builder::new()
                    .name("email-vault-opened".into())
                    .spawn(opening::opened);
                Ok(serde_json::json!({ "migrating": spawned.is_ok() }))
            }

            "email.list_folders" => {
                let account = self.get_account(account_id)?;
                let folders = imap_list_folders(&account)?;
                Ok(serde_json::to_value(folders).unwrap())
            }
            "email.list_messages" => {
                let account = self.get_account(account_id)?;
                let folder = params["folder"].as_str().unwrap_or("INBOX");
                let page = params["page"].as_u64().unwrap_or(1) as u32;
                let per_page = params["per_page"].as_u64().unwrap_or(20) as u32;
                let messages = imap_list_messages(&account, folder, page, per_page)?;
                Ok(serde_json::to_value(messages).unwrap())
            }
            "email.get_message" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox(&params);
                let message_id = require_str(&params, "message_id")?;
                let detail = imap_get_message(&account, folder, message_id)?;
                Ok(serde_json::to_value(detail).unwrap())
            }
            "email.send_message" => {
                let account = self.get_account(account_id)?;
                let compose: ComposeRequest =
                    serde_json::from_value(params.clone()).map_err(|e| ServiceError {
                        code: -32602,
                        message: format!("Invalid compose params: {e}"),
                    })?;
                smtp_send(&account, &compose, false)?;
                Ok(serde_json::json!(null))
            }
            method::SEND_ASKED => self.send_asked(params),
            "email.mark_read" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox(&params);
                let message_id = require_str(&params, "message_id")?;
                let read = params["read"].as_bool().unwrap_or(true);
                imap_mark_read(&account, folder, message_id, read)?;
                Ok(serde_json::json!(null))
            }
            "email.mark_starred" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox(&params);
                let message_id = require_str(&params, "message_id")?;
                let starred = params["starred"].as_bool().unwrap_or(true);
                imap_mark_starred(&account, folder, message_id, starred)?;
                Ok(serde_json::json!(null))
            }
            "email.move_message" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox_logged(&params, method);
                let message_id = require_str(&params, "message_id")?;
                let target = require_str(&params, "target_folder")?;
                imap_move_message(&account, folder, message_id, target)?;
                Ok(serde_json::json!(null))
            }
            "email.delete_message" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox_logged(&params, method);
                let message_id = require_str(&params, "message_id")?;
                imap_delete_message(&account, folder, message_id)?;
                Ok(serde_json::json!(null))
            }
            "email.search" => {
                let account = self.get_account(account_id)?;
                let folder = folder_or_inbox(&params);
                let query = require_str(&params, "query")?;
                let results = imap_search(&account, folder, query)?;
                Ok(serde_json::to_value(results).unwrap())
            }
            _ => Err(ServiceError {
                code: -1,
                message: format!("Unknown method: {method}"),
            }),
        }
    }
}

fn require_str<'a>(params: &'a serde_json::Value, key: &str) -> Result<&'a str, ServiceError> {
    params[key].as_str().ok_or_else(|| ServiceError {
        code: -32602,
        message: format!("Missing '{key}' parameter"),
    })
}

/// Whether the caller named the folder its message is in. Reads the parameter exactly as
/// [`folder_or_inbox`] does: absent, empty, whitespace or a non-string all count as unsaid.
fn names_a_folder(params: &serde_json::Value) -> bool {
    params["folder"].as_str().map(str::trim).filter(|f| !f.is_empty()).is_some()
}

/// The folder a call that cannot be undone acts on, with the default said out loud.
///
/// `delete_message` and `move_message` keep [`folder_or_inbox`]'s INBOX default only for
/// callers written before the parameter existed. UIDs are per-mailbox, so a caller leaning on
/// the default is either holding a message that really is in INBOX or is about to destroy or
/// displace a different message than the one it named; the log line is what tells the two
/// apart afterwards (#288).
fn folder_or_inbox_logged<'a>(params: &'a serde_json::Value, method: &str) -> &'a str {
    if !names_a_folder(params) {
        tracing::warn!(
            method,
            "no folder given; acting on INBOX. UIDs are per-mailbox — send the folder the \
             message was listed from, or this can act on the wrong message"
        );
    }
    folder_or_inbox(params)
}

// ── IMAP operations ──────────────────────────────────────────────────

/// A TCP connection that gives up rather than hanging, and that keeps giving up afterwards.
///
/// `TcpStream::connect` — which `imap::connect` uses — has no timeout, so a host that swallows
/// SYNs held this service for the operating system's own retry budget. The read and write
/// timeouts matter as much: a server that completes the handshake and then stops talking is the
/// commoner failure, and it is invisible to a connect timeout.
fn tcp_to(host: &str, port: u16) -> Result<std::net::TcpStream, String> {
    use std::net::ToSocketAddrs;
    let addrs = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("failed to lookup address for {host}: {e}"))?;
    let mut last = String::new();
    for addr in addrs {
        match std::net::TcpStream::connect_timeout(&addr, NET_TIMEOUT) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(NET_TIMEOUT));
                let _ = stream.set_write_timeout(Some(NET_TIMEOUT));
                return Ok(stream);
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(if last.is_empty() {
        format!("failed to lookup address for {host}: it resolved to nothing")
    } else {
        last
    })
}

/// Connect and sign in, reporting the underlying library's own words.
///
/// The caller decides what to make of them: [`connect::name_failure`] turns them into a sentence
/// for a person, and the mail operations below wrap them in a [`ServiceError`].
fn imap_session(
    account: &Account,
) -> Result<imap::Session<native_tls::TlsStream<std::net::TcpStream>>, String> {
    let tls = native_tls::TlsConnector::builder()
        .build()
        .map_err(|e| format!("TLS error: {e}"))?;

    let tcp = tcp_to(&account.imap_server, account.imap_port)?;
    let stream = tls
        .connect(&account.imap_server, tcp)
        .map_err(|e| format!("TLS handshake failed: {e}"))?;

    let mut client = imap::Client::new(stream);
    client.read_greeting().map_err(|e| e.to_string())?;

    if account.use_oauth {
        // Not `unwrap_or("")`. An empty bearer token produces a Gmail refusal that reads as bad
        // credentials, which sends a person to check a password this account does not have.
        let token = match account.oauth_token.as_deref().filter(|t| !t.is_empty()) {
            Some(token) => token,
            None => {
                return Err(format!(
                    "Google sign-in expired \u{2014} sign in again. {} signs in with Google and \
                     there is no access token stored for it.",
                    account.email
                ))
            }
        };
        let auth_string = format!("user={}\x01auth=Bearer {}\x01\x01", account.email, token);
        client
            .authenticate("XOAUTH2", &XOAuth2Authenticator(auth_string))
            .map_err(|(e, _)| e.to_string())
    } else {
        client
            .login(&account.email, &account.password)
            .map_err(|(e, _)| e.to_string())
    }
}

fn imap_connect(
    account: &Account,
) -> Result<imap::Session<native_tls::TlsStream<std::net::TcpStream>>, ServiceError> {
    let attempt = connect::Attempt::new("IMAP", &account.imap_server, account.imap_port);
    imap_session(account).map_err(|raw| ServiceError {
        code: -32000,
        // Every secret this account holds, not just the password: the XOAUTH2 line carries the
        // access token, and a server is free to quote back the line it was sent.
        message: if account.use_oauth {
            connect::name_oauth_failure(&attempt, &raw, &account.secrets())
        } else {
            connect::name_failure_secrets(&attempt, &raw, &account.secrets())
        },
    })
}

struct XOAuth2Authenticator(String);

impl imap::Authenticator for XOAuth2Authenticator {
    type Response = String;
    fn process(&self, _data: &[u8]) -> Self::Response {
        self.0.clone()
    }
}

fn imap_list_folders(account: &Account) -> Result<Vec<EmailFolder>, ServiceError> {
    let mut session = imap_connect(account)?;

    let folders = session
        .list(None, Some("*"))
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP LIST failed: {e}"),
        })?;

    let mut result = Vec::new();
    for folder in folders.iter() {
        let name = folder.name().to_string();

        // A container of other folders — Gmail's `[Gmail]` — holds no mail and refuses STATUS.
        // Not asked; the list says what it is instead of "0 of 0".
        if folder.attributes().contains(&imap::types::NameAttribute::NoSelect) {
            result.push(folders::container_entry(&name));
            continue;
        }

        // One STATUS per folder, and the answer read from where the `imap` crate puts it: the
        // unsolicited channel, not the `Mailbox` it returns. `status(..).unseen` was read before
        // and was always `None`, which `.unwrap_or(0)` made "unread: 0" for every folder on every
        // machine. `folders.rs` has the whole of it.
        //
        // A folder the server would not count this time — a refusal, a reply that did not come
        // — goes in the list with no counts and the reason beside it. It used to go in with
        // zeros, which is what an empty folder reads as (#131). The server's words are kept, with
        // every secret this account holds taken out of them first, as everywhere else here.
        let status = session
            .status(&name, folders::STATUS_ITEMS)
            .map(|_| ())
            .map_err(|e| without_secrets(&e.to_string(), &account.secrets()));
        result.push(folders::entry(&name, status, session.unsolicited_responses.try_iter()));
    }

    let _ = session.logout();
    Ok(result)
}

fn imap_list_messages(
    account: &Account,
    folder: &str,
    page: u32,
    per_page: u32,
) -> Result<Vec<EmailSummary>, ServiceError> {
    let mut session = imap_connect(account)?;

    let mailbox = session.select(folder).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {folder} failed: {e}"),
    })?;

    // The newest `per_page` messages by sequence number, and exactly that many: the range used
    // to be inclusive at both ends, so a page of twenty came back as twenty-one, and the app's
    // header said "of 21" for a folder the folder list said held 35.
    let Some((start, end)) = folders::page_range(mailbox.exists, page, per_page) else {
        let _ = session.logout();
        return Ok(Vec::new());
    };

    let range = format!("{start}:{end}");
    let messages = session
        .fetch(&range, "(UID FLAGS ENVELOPE BODYSTRUCTURE)")
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP FETCH failed: {e}"),
        })?;

    let mut result = Vec::new();
    for msg in messages.iter() {
        let uid = msg.uid.unwrap_or(0);
        let envelope = match msg.envelope() {
            Some(e) => e,
            None => continue,
        };

        let from = envelope
            .from
            .as_ref()
            .and_then(|addrs| addrs.first())
            .map(|a| {
                let name = a.name.as_ref().map(|n| envelope::text(n));
                let mailbox = a.mailbox.as_ref().map(|m| String::from_utf8_lossy(m).to_string()).unwrap_or_default();
                let host = a.host.as_ref().map(|h| String::from_utf8_lossy(h).to_string()).unwrap_or_default();
                match name {
                    Some(n) if !n.is_empty() => n,
                    _ => format!("{mailbox}@{host}"),
                }
            })
            .unwrap_or_else(|| "Unknown".to_string());

        let subject = envelope
            .subject
            .as_ref()
            .map(|s| envelope::text(s))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(no subject)".to_string());

        let date = envelope
            .date
            .as_ref()
            .map(|d| envelope::date(d))
            .unwrap_or_default();

        let flags = msg.flags();
        let is_read = flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));
        let is_starred = flags.iter().any(|f| matches!(f, imap::types::Flag::Flagged));

        result.push(EmailSummary {
            id: uid.to_string(),
            from,
            to: Vec::new(),
            subject,
            snippet: String::new(),
            date,
            is_read,
            is_starred,
            has_attachments: false,
            folder: folder.to_string(),
            thread_id: None,
        });
    }

    result.reverse(); // newest first
    let _ = session.logout();
    Ok(result)
}

fn imap_get_message(
    account: &Account,
    folder: &str,
    message_id: &str,
) -> Result<EmailDetail, ServiceError> {
    let uid: u32 = message_id.parse().map_err(|_| ServiceError {
        code: -32602,
        message: "Invalid message ID".to_string(),
    })?;

    let mut session = imap_connect(account)?;
    // The message's own folder, not INBOX, and a refused SELECT is an error rather than
    // something to shrug off: UIDs are per-mailbox, so opening a message that was listed from
    // Spam fetched whatever wore this UID in INBOX — the wrong message, or none at all (#275).
    session.select(folder).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {folder} failed: {e}"),
    })?;

    let messages = session
        .uid_fetch(uid.to_string(), "(RFC822 FLAGS)")
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP UID FETCH failed: {e}"),
        })?;

    let msg = messages.first().ok_or_else(|| ServiceError {
        code: -32000,
        message: format!("Message not found: {message_id}"),
    })?;

    // The FLAGS this fetch already asks for. They were read off the wire and dropped, so the app
    // had nothing to show a message's read or flagged state from and hardcoded both.
    let flags = msg.flags();
    let is_read = flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));
    let is_starred = flags.iter().any(|f| matches!(f, imap::types::Flag::Flagged));

    let body = msg.body().unwrap_or(&[]);
    let parsed = mailparse::parse_mail(body).map_err(|e| ServiceError {
        code: -32000,
        message: format!("Mail parse error: {e}"),
    })?;

    let from = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref() == "From")
        .map(|h| h.get_value())
        .unwrap_or_default();

    let to: Vec<String> = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref() == "To")
        .map(|h| h.get_value().split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();

    let cc: Vec<String> = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref() == "Cc")
        .map(|h| h.get_value().split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();

    let subject = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref() == "Subject")
        .map(|h| h.get_value())
        .unwrap_or_default();

    let date = parsed
        .headers
        .iter()
        .find(|h| h.get_key_ref() == "Date")
        .map(|h| h.get_value())
        .unwrap_or_default();

    // Extract body text/html
    let mut body_text = String::new();
    let mut body_html = String::new();
    let mut attachments = Vec::new();

    extract_parts(&parsed, &mut body_text, &mut body_html, &mut attachments);

    let body_text = plain_body(&body_text, &body_html);

    let _ = session.logout();

    Ok(EmailDetail {
        id: message_id.to_string(),
        from,
        to,
        cc,
        bcc: Vec::new(),
        subject,
        body_html,
        body_text,
        date,
        attachments,
        thread_messages: Vec::new(),
        is_read,
        is_starred,
    })
}

/// The body the reading pane shows: the sender's own plain text when the mail has one, and
/// otherwise the HTML turned into text by the reading-pane rule in `yantrik-email-text`.
///
/// The rule used to be html2text's defaults, which render for a fixed-width terminal: layout
/// tables came back drawn in box characters, every link left a `[1]` footnote, every logo
/// became `[Subreddit Icon]`, and lines were hard-wrapped at column 80 — in a proportional-font
/// pane that wraps on its own, so it showed mail broken in places the sender never chose (#275).
fn plain_body(body_text: &str, body_html: &str) -> String {
    if !body_text.is_empty() {
        return body_text.to_string();
    }
    yantrik_email_text::readable_text(body_html)
}

fn extract_parts(
    mail: &mailparse::ParsedMail,
    body_text: &mut String,
    body_html: &mut String,
    attachments: &mut Vec<EmailAttachment>,
) {
    let content_type = mail.ctype.mimetype.as_str();

    if mail.subparts.is_empty() {
        match content_type {
            "text/plain" => {
                if body_text.is_empty() {
                    *body_text = mail.get_body().unwrap_or_default();
                }
            }
            "text/html" => {
                if body_html.is_empty() {
                    *body_html = mail.get_body().unwrap_or_default();
                }
            }
            _ => {
                // Attachment
                let filename = mail
                    .ctype
                    .params
                    .get("name")
                    .cloned()
                    .unwrap_or_else(|| "attachment".to_string());
                let size = mail.get_body_raw().map(|b| b.len() as u64).unwrap_or(0);
                attachments.push(EmailAttachment {
                    filename,
                    mime_type: content_type.to_string(),
                    size_bytes: size,
                });
            }
        }
    } else {
        for part in &mail.subparts {
            extract_parts(part, body_text, body_html, attachments);
        }
    }
}

/// A header value with a line break in it is refused, never cleaned: it is how one header
/// becomes two (a Bcc smuggled in through a subject).
fn refuse_line_breaks(compose: &ComposeRequest) -> Result<(), ServiceError> {
    let single = [compose.subject.as_str()];
    let lists = [&compose.to, &compose.cc, &compose.bcc];
    let bad = single.iter().any(|v| v.contains(['\r', '\n']))
        || lists.iter().any(|l| l.iter().any(|v| v.contains(['\r', '\n'])))
        || compose.reply_to_id.as_deref().is_some_and(|v| v.contains(['\r', '\n']));
    if bad {
        return Err(ServiceError {
            code: -32602,
            message: "a recipient, the subject or the reply id has a line break in it; nothing was sent".into(),
        });
    }
    Ok(())
}

/// The HTML alternative of a plain-text mail: the same words, escaped, lines kept.
fn html_alternative(text: &str) -> String {
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\n<style>body {{ font-family: sans-serif; font-size: 14px; line-height: 1.6; color: #333; }}</style>\n</head><body>{}</body></html>",
        escaped.replace("\r\n", "\n").replace('\n', "<br>\n")
    )
}

/// The one place a mail is built and handed to a mail server. `alternative` adds an HTML part
/// after the plain text (multipart/alternative, plain text first); the person's own Send keeps
/// the single plain part.
fn smtp_send(account: &Account, compose: &ComposeRequest, alternative: bool) -> Result<(), ServiceError> {
    use lettre::{Message, Transport};

    refuse_line_breaks(compose)?;

    let mut email_builder = Message::builder()
        .from(account.email.parse().map_err(|e| ServiceError {
            code: -32000,
            message: format!("Invalid from address: {e}"),
        })?)
        .subject(&compose.subject);

    // A reply says which message it answers, so the other end threads it. `reply_to_id` is that
    // message's `Message-ID` header value.
    if let Some(parent) = compose.reply_to_id.as_deref().and_then(imap_text::thread_id) {
        email_builder = email_builder.in_reply_to(parent.clone()).references(parent);
    }

    for to in &compose.to {
        email_builder = email_builder.to(to.parse().map_err(|e| ServiceError {
            code: -32000,
            message: format!("Invalid to address '{to}': {e}"),
        })?);
    }
    for cc in &compose.cc {
        email_builder = email_builder.cc(cc.parse().map_err(|e| ServiceError {
            code: -32000,
            message: format!("Invalid cc address '{cc}': {e}"),
        })?);
    }
    // Bcc was typed in the composer and never added: those people were silently not sent to.
    // lettre puts them in the envelope and leaves the header off the wire.
    for bcc in &compose.bcc {
        email_builder = email_builder.bcc(bcc.parse().map_err(|e| ServiceError {
            code: -32000,
            message: format!("Invalid bcc address '{bcc}': {e}"),
        })?);
    }

    let body = if let Some(ref sig) = compose.signature {
        format!("{}\n\n--\n{}", compose.body, sig)
    } else {
        compose.body.clone()
    };

    let built = if alternative {
        use lettre::message::{header::ContentType, MultiPart, SinglePart};
        let html = html_alternative(&body);
        email_builder.multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::builder().header(ContentType::TEXT_PLAIN).body(body))
                .singlepart(SinglePart::builder().header(ContentType::TEXT_HTML).body(html)),
        )
    } else {
        email_builder.body(body)
    };
    let email = built.map_err(|e| ServiceError {
        code: -32000,
        message: format!("Failed to build email: {e}"),
    })?;

    // An OAuth account sends with its access token and no password. This was the missing half:
    // IMAP learned XOAUTH2 and SMTP never did, so an account signed in with Google could read
    // mail and could not send any — and the sentence for that failure was about a password the
    // account does not have.
    let secret = if account.use_oauth {
        account.oauth_token.clone().unwrap_or_default()
    } else {
        account.password.clone()
    };

    let attempt = connect::Attempt::new("SMTP", &account.smtp_server, account.smtp_port);
    let name = |raw: &str| {
        if account.use_oauth {
            connect::name_oauth_failure(&attempt, raw, &account.secrets())
        } else {
            connect::name_failure_secrets(&attempt, raw, &account.secrets())
        }
    };

    let mailer = smtp_transport(
        &account.email,
        &secret,
        &account.smtp_server,
        account.smtp_port,
        account.use_oauth,
    )
    .map_err(|raw| ServiceError { code: -32000, message: name(&raw) })?;

    mailer.send(&email).map_err(|e| ServiceError {
        code: -32000,
        message: name(&e.to_string()),
    })?;

    // Nothing about the mail (who, what) is written above debug: a log is not the person's mail.
    let recipients = compose.to.len() + compose.cc.len() + compose.bcc.len();
    tracing::info!(recipients, "Email sent");
    Ok(())
}

/// An SMTP transport that goes to the port the account says.
///
/// `SmtpTransport::relay` opens an implicitly-TLS connection on 465 regardless of what is
/// configured, so every account on the default 587 was sent to the wrong port and the
/// configured one was never read at all. 587 is submission with STARTTLS and 465 is submission
/// over TLS; they are different handshakes, and picking by port is what every other mail client
/// does. Anything else is treated as STARTTLS, which is what a hand-entered port on a private
/// server almost always is.
/// `use_oauth` picks the SASL mechanism: XOAUTH2 with the access token as the secret, rather
/// than PLAIN or LOGIN with a password. lettre builds the same `user=…\x01auth=Bearer …` string
/// the IMAP side builds by hand, so the two halves of an account sign in the same way.
///
/// The mechanism is named rather than left to the default, because lettre's default list is
/// PLAIN then LOGIN and neither of those will take an OAuth token: Gmail answers `535` and the
/// account looks like it has a bad password.
fn smtp_transport(
    email: &str,
    secret: &str,
    server: &str,
    port: u16,
    use_oauth: bool,
) -> Result<lettre::SmtpTransport, String> {
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};

    // The address decides only what may be RELAXED, never whether to log in. A local mail bridge
    // listens on loopback, offers STARTTLS with its own certificate and wants the account's login;
    // so on a loopback address (and only there) STARTTLS is used when offered, the local server's
    // own certificate is accepted (the bytes never leave the machine) and plain text is the
    // fallback when it offers none. The credentials go either way.
    if is_loopback(server) {
        use lettre::transport::smtp::client::{Tls, TlsParameters};
        let tls = TlsParameters::builder(server.to_string())
            .dangerous_accept_invalid_certs(true)
            .build()
            .map_err(|e| e.to_string())?;
        let builder = lettre::SmtpTransport::builder_dangerous(server)
            .port(port)
            .timeout(Some(NET_TIMEOUT))
            .tls(Tls::Opportunistic(tls));
        return Ok(with_login(builder, email, secret, use_oauth).build());
    }
    let builder = if port == 465 {
        lettre::SmtpTransport::relay(server)
    } else {
        lettre::SmtpTransport::starttls_relay(server)
    }
    .map_err(|e| e.to_string())?;

    let builder = builder.port(port).timeout(Some(NET_TIMEOUT)).credentials(Credentials::new(email.to_string(), secret.to_string()));
    Ok(if use_oauth {
        builder.authentication(vec![Mechanism::Xoauth2]).build()
    } else {
        builder.build()
    })
}

/// The account's login on `builder`, whenever the account has one: a password, or an OAuth token
/// signed in with XOAUTH2. An account with no secret logs in to nothing.
fn with_login(
    builder: lettre::transport::smtp::SmtpTransportBuilder,
    email: &str,
    secret: &str,
    use_oauth: bool,
) -> lettre::transport::smtp::SmtpTransportBuilder {
    use lettre::transport::smtp::authentication::{Credentials, Mechanism};
    if secret.is_empty() {
        return builder;
    }
    let builder = builder.credentials(Credentials::new(email.to_string(), secret.to_string()));
    if use_oauth {
        builder.authentication(vec![Mechanism::Xoauth2])
    } else {
        builder
    }
}

/// Whether `server` names this machine itself: `localhost` or a loopback address.
fn is_loopback(server: &str) -> bool {
    let host = server.trim().trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// The mail an agent asked the person about: the gate every such sender passes (#1348).
///
/// The caller hands over `approval_id`, the request the shell raised a card for; it can never
/// hand over a "yes". This is the only place the grant is spent and the only way an agent's mail
/// reaches [`smtp_send`]:
///
/// 1. a value with a line break in it is refused, before anything is asked of the shell;
/// 2. the account must be the one the card named, the addresses must parse: a mail that could not
///    go is refused before the Allow is burned;
/// 3. `gate::permit` spends the grant for exactly `shell.send_mail` and the card arguments built
///    from THESE values (to, cc, bcc, subject, body, account). The shell's refusal says whether
///    the grant was for other values, was spent, or did not exist. No grant is honoured only
///    where the shell's own mode asks nobody (full bypass), read from the mode file here;
/// 4. only then is the mail built and delivered.
fn gate_and_send(
    request: &SendAskedRequest,
    account: &Account,
    mut authority: yantrik_service_sdk::gate::Authority,
    deliver: &dyn Fn(&Account, &ComposeRequest) -> Result<(), ServiceError>,
) -> Result<(), ServiceError> {
    let refuse = |code: i32, message: String| ServiceError { code, message };
    request.refuse_header_injection().map_err(|m| refuse(-32602, m))?;
    if !account.email.eq_ignore_ascii_case(request.account.trim()) {
        return Err(refuse(-32602, "the account on the card is not an account of this machine; nothing was sent.".into()));
    }
    if request.to.is_empty() {
        return Err(refuse(-32602, "a mail needs at least one recipient; nothing was sent.".into()));
    }
    for (name, list) in [("to", &request.to), ("cc", &request.cc), ("bcc", &request.bcc)] {
        for address in list {
            if address.parse::<lettre::message::Mailbox>().is_err() {
                return Err(refuse(-32602, format!("`{name}` has an address that is not one; nothing was sent.")));
            }
        }
    }
    let grant = request.approval_id.as_deref().map(str::trim).filter(|g| !g.is_empty());
    yantrik_service_sdk::gate::permit(
        &mut authority,
        SEND_MAIL_APP,
        SEND_MAIL_ACTION,
        SEND_MAIL_GRADE,
        SEND_MAIL_PURPOSE,
        &request.card_args(),
        grant,
        None,
    )
    // -32010: no grant stood behind it. -32011: one was handed over and the shell refused the
    // spend (other values, already spent, unknown). The shell's own sentence says which.
    .map_err(|why| refuse(if grant.is_some() { -32011 } else { -32010 }, why))?;

    let compose = ComposeRequest {
        to: request.to.clone(),
        cc: request.cc.clone(),
        bcc: request.bcc.clone(),
        subject: request.subject.clone(),
        body: request.body.clone(),
        reply_to_id: request.in_reply_to.clone(),
        signature: None,
    };
    deliver(account, &compose)
}

impl EmailHandler {
    /// `email.send_asked`: see [`gate_and_send`].
    fn send_asked(&self, params: serde_json::Value) -> Result<serde_json::Value, ServiceError> {
        let request: SendAskedRequest = serde_json::from_value(params).map_err(|e| ServiceError {
            code: -32602,
            message: format!("Invalid send_asked params: {e}"),
        })?;
        request.refuse_header_injection().map_err(|m| ServiceError { code: -32602, message: m })?;
        // The account by its address, exactly: `pick` falls back to the first account, and a mail
        // the card named from one address must never leave from another.
        let all = self.all_accounts()?;
        let found = all.iter().find(|a| a.email.eq_ignore_ascii_case(request.account.trim())).ok_or_else(|| ServiceError {
            code: -32602,
            message: "the account on the card is not an account of this machine; nothing was sent.".into(),
        })?;
        let account = self.get_account(&found.id)?;
        gate_and_send(&request, &account, yantrik_service_sdk::gate::Authority::now(), &|a, c| smtp_send(a, c, true))?;
        Ok(serde_json::json!({ "sent": true }))
    }
}

/// The SELECT target and UID STORE argument for one flag change, as a pair.
///
/// A STORE runs in whichever mailbox was last SELECTed, and UIDs are per-mailbox, so the two
/// halves of one change belong together: the hardcoded `select("INBOX")` that used to sit
/// beside these commands starred and deleted whichever message wore the same UID in INBOX,
/// whatever folder the person had chosen the message from (#288). Built apart from the
/// session so that the pair can be held to this without a mail server.
fn flag_change(folder: &str, set: bool, flag: &str) -> (String, String) {
    (folder.to_string(), format!("{}FLAGS ({flag})", if set { "+" } else { "-" }))
}

fn imap_mark_read(
    account: &Account,
    folder: &str,
    message_id: &str,
    read: bool,
) -> Result<(), ServiceError> {
    let uid: u32 = message_id.parse().map_err(|_| ServiceError {
        code: -32602,
        message: "Invalid message ID".to_string(),
    })?;

    let mut session = imap_connect(account)?;
    // The message's own folder, for get_message's reason: the app marks a message read right
    // after opening it, and flagging INBOX's UID would touch a stranger's mail (#275).
    session.select(folder).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {folder} failed: {e}"),
    })?;

    let flag = "+FLAGS (\\Seen)";
    let unflag = "-FLAGS (\\Seen)";
    session
        .uid_store(uid.to_string(), if read { flag } else { unflag })
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP STORE failed: {e}"),
        })?;

    let _ = session.logout();
    Ok(())
}

fn imap_mark_starred(
    account: &Account,
    folder: &str,
    message_id: &str,
    starred: bool,
) -> Result<(), ServiceError> {
    let uid: u32 = message_id.parse().map_err(|_| ServiceError {
        code: -32602,
        message: "Invalid message ID".to_string(),
    })?;

    let (mailbox, store) = flag_change(folder, starred, "\\Flagged");
    let mut session = imap_connect(account)?;
    // The mailbox the message was listed from, and a refused SELECT is an error rather than
    // something to shrug off: starring ran in INBOX whatever folder was on screen, so it
    // moved the star on whichever message wore this UID there (#288).
    session.select(&mailbox).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {mailbox} failed: {e}"),
    })?;

    session
        .uid_store(uid.to_string(), &store)
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP STORE failed: {e}"),
        })?;

    let _ = session.logout();
    Ok(())
}

fn imap_move_message(
    account: &Account,
    folder: &str,
    message_id: &str,
    target_folder: &str,
) -> Result<(), ServiceError> {
    let uid: u32 = message_id.parse().map_err(|_| ServiceError {
        code: -32602,
        message: "Invalid message ID".to_string(),
    })?;

    let mut session = imap_connect(account)?;
    // The mailbox the message is actually in: a move of a row listed from Spam moved
    // whichever message wore this UID in INBOX, and left the person's own mail where it was
    // (#288).
    session.select(folder).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {folder} failed: {e}"),
    })?;

    session
        .uid_mv(uid.to_string(), target_folder)
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP MOVE failed: {e}"),
        })?;

    let _ = session.logout();
    Ok(())
}

fn imap_delete_message(
    account: &Account,
    folder: &str,
    message_id: &str,
) -> Result<(), ServiceError> {
    let uid: u32 = message_id.parse().map_err(|_| ServiceError {
        code: -32602,
        message: "Invalid message ID".to_string(),
    })?;

    let (mailbox, store) = flag_change(folder, true, "\\Deleted");
    let mut session = imap_connect(account)?;
    // The mailbox the message was listed from, and a refused SELECT stops the call instead of
    // being shrugged off: delete SELECTed INBOX whatever folder was on screen, and the EXPUNGE
    // below made the mistake permanent — deleting a Spam row could destroy a different INBOX
    // message (#288).
    session.select(&mailbox).map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP SELECT {mailbox} failed: {e}"),
    })?;

    session
        .uid_store(uid.to_string(), &store)
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP delete flag failed: {e}"),
        })?;
    session.expunge().map_err(|e| ServiceError {
        code: -32000,
        message: format!("IMAP EXPUNGE failed: {e}"),
    })?;

    let _ = session.logout();
    Ok(())
}

fn imap_search(
    account: &Account,
    folder: &str,
    query: &str,
) -> Result<Vec<EmailSummary>, ServiceError> {
    let mut session = imap_connect(account)?;
    // The folder the caller is looking at: search SELECTed INBOX whichever folder was on
    // screen, so searching with Spam open answered with mail from a mailbox nobody was
    // looking at (#288).

    let uids = imap_text::find_uids(&mut session, folder, query)?;

    if uids.is_empty() {
        let _ = session.logout();
        return Ok(Vec::new());
    }

    // Fetch the found messages (limit to 50)
    let mut uid_vec: Vec<u32> = uids.into_iter().collect();
    uid_vec.sort_unstable();
    uid_vec.reverse();
    uid_vec.truncate(50);
    let uid_list: Vec<String> = uid_vec.iter().map(|u| u.to_string()).collect();
    let uid_range = uid_list.join(",");

    let messages = session
        .fetch(&uid_range, "(UID FLAGS ENVELOPE)")
        .map_err(|e| ServiceError {
            code: -32000,
            message: format!("IMAP FETCH failed: {e}"),
        })?;

    let mut result = Vec::new();
    for msg in messages.iter() {
        let uid = msg.uid.unwrap_or(0);
        let envelope = match msg.envelope() {
            Some(e) => e,
            None => continue,
        };

        let from = envelope
            .from
            .as_ref()
            .and_then(|addrs| addrs.first())
            .map(|a| {
                let name = a.name.as_ref().map(|n| envelope::text(n));
                let mailbox = a.mailbox.as_ref().map(|m| String::from_utf8_lossy(m).to_string()).unwrap_or_default();
                let host = a.host.as_ref().map(|h| String::from_utf8_lossy(h).to_string()).unwrap_or_default();
                match name {
                    Some(n) if !n.is_empty() => n,
                    _ => format!("{mailbox}@{host}"),
                }
            })
            .unwrap_or_else(|| "Unknown".to_string());

        let subject = envelope
            .subject
            .as_ref()
            .map(|s| envelope::text(s))
            .unwrap_or_default();

        let date = envelope
            .date
            .as_ref()
            .map(|d| envelope::date(d))
            .unwrap_or_default();

        let flags = msg.flags();
        let is_read = flags.iter().any(|f| matches!(f, imap::types::Flag::Seen));
        let is_starred = flags.iter().any(|f| matches!(f, imap::types::Flag::Flagged));

        result.push(EmailSummary {
            id: uid.to_string(),
            from,
            to: Vec::new(),
            subject,
            snippet: String::new(),
            date,
            is_read,
            is_starred,
            has_attachments: false,
            // The folder that was searched, which is the folder the UID belongs to: the app
            // reads this back when a result is opened, starred or deleted.
            folder: folder.to_string(),
            thread_id: None,
        });
    }

    let _ = session.logout();
    Ok(result)
}

#[cfg(test)]
mod tests {
    /// #161: sending mail through the raw method answers only the desktop's own programs. This
    /// test binary is none of them: refused, before any account or server is touched.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_raw_send_from_a_program_not_the_desktops_is_refused() {
        use yantrik_service_sdk::ServiceHandler as _;
        let peer = yantrik_service_sdk::PeerCred { pid: std::process::id() as i32, uid: 0, gid: 0, the_mind: false };
        let err = super::EmailHandler::new()
            .handle_from(yantrik_ipc_contracts::email::method::SEND_MESSAGE, serde_json::json!({ "to": ["x@example.com"] }), Some(peer))
            .unwrap_err();
        assert_eq!(err.code, -32001, "{}", err.message);
        assert!(err.message.starts_with("email.send_message answers the desktop's own programs"), "{}", err.message);
    }

    /// Hostile text in any parameter of any mail method is refused before an account is looked up
    /// or a socket opened: no method puts a caller's line break into an IMAP command.
    #[test]
    fn hostile_text_in_any_mail_method_is_refused_before_anything_is_dialled() {
        use yantrik_service_sdk::ServiceHandler as _;
        let hostile = "x\r\nZ1 UID STORE 1:* +FLAGS.SILENT (\\Deleted)\r\nZ2 EXPUNGE";
        let cases = [
            ("email.search", "query"), ("email.search", "folder"), ("email.list_messages", "folder"),
            ("email.get_message", "message_id"), ("email.get_message", "folder"),
            ("email.mark_read", "message_id"), ("email.mark_read", "folder"),
            ("email.mark_starred", "message_id"), ("email.move_message", "target_folder"),
            ("email.move_message", "folder"), ("email.delete_message", "message_id"),
            ("email.delete_message", "folder"), ("email.list_folders", "account_id"),
            ("email.send_message", "account_id"),
        ];
        let handler = super::EmailHandler::new();
        for (method, key) in cases {
            let mut params = serde_json::json!({ "message_id": "1" });
            params[key] = serde_json::json!(hostile);
            let err = handler.handle(method, params).unwrap_err();
            assert_eq!(err.code, -32602, "{method} {key}: {}", err.message);
        }
        let many = serde_json::json!({ "message_ids": ["1", hostile] });
        assert_eq!(handler.handle("email.mark_read", many).unwrap_err().code, -32602);
    }

    /// The Low from the #1031 review: putting a concatenated SEARCH back in `imap_search` failed no
    /// test. The search command is built in `imap_text` and nowhere else, so `imap_search` has to go
    /// through `find_uids`, and no file of the service may call the library's `search` by hand.
    #[test]
    fn the_search_command_is_built_in_imap_text_and_nowhere_else() {
        fn production(text: &str) -> &str {
            text.split("#[cfg(test)]\nmod tests {").next().unwrap_or(text)
        }
        let main = production(include_str!("main.rs"));
        let start = main.find("fn imap_search(").expect("imap_search");
        let body = &main[start..main[start..].find("\n}\n").map(|n| start + n).unwrap_or(main.len())];
        assert!(body.contains("imap_text::find_uids("), "imap_search no longer goes through find_uids:\n{body}");
        for forbidden in ["SUBJECT", "format!(\"SEARCH", ".search(", ".uid_search(", "run_command"] {
            assert!(!body.contains(forbidden), "imap_search builds or sends a command itself (`{forbidden}`)");
        }
        for (file, text) in [
            ("main.rs", main),
            ("accounts.rs", include_str!("accounts.rs")),
            ("connect.rs", include_str!("connect.rs")),
            ("folders.rs", include_str!("folders.rs")),
            ("google.rs", include_str!("google.rs")),
            ("oauth.rs", include_str!("oauth.rs")),
            ("setup.rs", include_str!("setup.rs")),
            ("store.rs", include_str!("store.rs")),
        ] {
            for forbidden in [".search(", ".uid_search(", "run_command", "SUBJECT \\\""] {
                assert!(!text.contains(forbidden), "{file} builds or sends a command by hand (`{forbidden}`); it belongs in imap_text");
            }
        }
    }

    use super::{extract_parts, flag_change, names_a_folder, plain_body};
    use yantrik_ipc_contracts::email::EmailAttachment;

    /// A mail whose sender supplied both parts, the way multipart/alternative is meant to be
    /// read: the plain text is the sender's own words for this reader, so it wins and no
    /// conversion runs.
    const ALTERNATIVE: &[u8] = b"From: sender@example.com\r\nSubject: Both parts\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"BOUND\"\r\n\r\n--BOUND\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe sender wrote this plain text for people; it is not a conversion of the HTML.\r\n--BOUND\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body><p>The <b>HTML</b> version of the same words.</p></body></html>\r\n--BOUND--\r\n";

    /// A table-laid-out newsletter with no plain part: the shape that reached the reading pane
    /// drawn in box characters with `[1]` footnotes under it (#275).
    const HTML_ONLY: &[u8] = b"From: news@example.com\r\nSubject: Newsletter\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<table border=\"1\" cellpadding=\"4\"><tr><td><a href=\"https://news.example/home\"><img src=\"https://news.example/logo.png\" alt=\"Company Logo\"></a></td></tr><tr><td><a href=\"https://news.example/story\">The story everyone is reading this week</a></td></tr><tr><td><p>It arrived as a table-laid-out newsletter, and this sentence in its cell is far longer than eighty columns so a terminal-width conversion would have to break it somewhere.</p></td></tr><tr><td><a href=\"https://news.example/up\">24 upvotes</a> <a href=\"https://news.example/c\">21 comments</a></td></tr></table>";

    fn parts(raw: &[u8]) -> (String, String, Vec<EmailAttachment>) {
        let parsed = mailparse::parse_mail(raw).unwrap();
        let mut body_text = String::new();
        let mut body_html = String::new();
        let mut attachments = Vec::new();
        extract_parts(&parsed, &mut body_text, &mut body_html, &mut attachments);
        (body_text, body_html, attachments)
    }

    #[test]
    fn multipart_alternative_prefers_the_senders_plain_text() {
        let (body_text, body_html, _) = parts(ALTERNATIVE);
        assert!(body_text.contains("The sender wrote this plain text"), "plain part missing: {body_text:?}");
        assert!(body_html.contains("<b>HTML</b>"), "html part missing: {body_html:?}");
        let shown = plain_body(&body_text, &body_html);
        assert_eq!(shown, body_text, "the sender's own plain text must win over any conversion");
    }

    #[test]
    fn html_only_mail_is_converted_for_the_reading_pane() {
        let (body_text, body_html, _) = parts(HTML_ONLY);
        assert!(body_text.is_empty(), "an HTML-only mail has no plain part");
        assert!(!body_html.is_empty());

        let shown = plain_body(&body_text, &body_html);
        for c in "─│┼┬┐└├┤┴┘".chars() {
            assert!(!shown.contains(c), "table border {c:?} in:\n{shown}");
        }
        // Every bracket the old conversion produced was a footnote reference, a link target or
        // an image alt; nothing in this mail's words has one.
        assert!(!shown.contains('[') && !shown.contains(']'), "bracket in:\n{shown}");
        assert!(!shown.contains("Company Logo"), "image alt in:\n{shown}");
        assert!(!shown.contains("https://"), "footnote URL in:\n{shown}");

        let title = shown.find("The story everyone is reading this week").expect("title missing");
        let body = shown.find("It arrived as a table-laid-out newsletter").expect("body missing");
        assert!(title < body, "cells out of order in:\n{shown}");
        assert!(shown.contains("24 upvotes") && shown.contains("21 comments"), "footer cells missing:\n{shown}");

        let sentence = "this sentence in its cell is far longer than eighty columns so a terminal-width conversion would have to break it somewhere.";
        assert!(shown.lines().any(|l| l.contains(sentence)), "sentence hard-wrapped in:\n{shown}");
    }

    /// The heart of #288: the mailbox a star or a delete runs in is the one the message was
    /// listed from. Every per-message call SELECTed INBOX before it, whatever folder was on
    /// screen, so acting on a Spam row acted on whichever INBOX message wore the same UID.
    #[test]
    fn a_message_listed_from_a_folder_is_acted_on_in_that_folder() {
        assert_eq!(
            flag_change("Spam", true, "\\Flagged"),
            ("Spam".to_string(), "+FLAGS (\\Flagged)".to_string())
        );
        assert_eq!(
            flag_change("[Gmail]/Sent Mail", false, "\\Flagged"),
            ("[Gmail]/Sent Mail".to_string(), "-FLAGS (\\Flagged)".to_string())
        );
        assert_eq!(
            flag_change("Spam", true, "\\Deleted"),
            ("Spam".to_string(), "+FLAGS (\\Deleted)".to_string())
        );
    }

    /// Delete and move keep the INBOX default for callers written before `folder` existed and
    /// log whenever one leans on it; this predicate is what the log hangs off. It has to read
    /// the parameter exactly as `folder_or_inbox` does, or the log fires on calls that did
    /// name a folder and stays quiet on the ones that did not.
    #[test]
    fn a_destructive_call_that_left_the_folder_unsaid_is_recognisable() {
        assert!(!names_a_folder(&serde_json::json!({})));
        assert!(!names_a_folder(&serde_json::json!({"folder": ""})));
        assert!(!names_a_folder(&serde_json::json!({"folder": "   "})));
        assert!(!names_a_folder(&serde_json::json!({"folder": null})));
        assert!(!names_a_folder(&serde_json::json!({"folder": 7})));
        assert!(names_a_folder(&serde_json::json!({"folder": "Spam"})));
        assert!(names_a_folder(&serde_json::json!({"folder": "[Gmail]/Sent Mail"})));
    }
}

/// One migration pass, with counts and nothing else in the log. Answers whether secrets are left
/// in the file, for the retry loop.
fn migrate_and_say(store: &AccountStore, when: &str) -> bool {
    let report = store.migrate();
    if report != store::Migration::default() {
        tracing::info!(
            moved = report.moved,
            waiting_for_the_vault = report.waiting,
            failed = report.failed,
            when,
            "Mail account secrets moved into the credential vault"
        );
    }
    report.left_some()
}

// After the dispatch and `mod tests`: tests/service-methods cuts a service's main.rs at its first
// `#[cfg(test)] mod`, so these declarations must not come before the dispatch.
#[cfg(test)]
mod loopback;
#[cfg(test)]
mod send_asked_tests;
