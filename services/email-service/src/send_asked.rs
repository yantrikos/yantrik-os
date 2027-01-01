//! `email.send_asked`: the gate every agent's mail passes (#1348).
//!
//! The caller hands over `approval_id`, the request the shell raised a card for; it can never hand
//! over a "yes". This is the only place such a grant is spent and the only way an agent's mail
//! reaches [`smtp_send`]:
//!
//! 1. a control character in a header-bound value, or a recipient that is not a bare address, is
//!    refused before anything is asked of the shell;
//! 2. the account must be the one the card named and every address must parse: a mail that could
//!    not go is refused before the Allow is burned;
//! 3. with an id, the shell spends the grant for exactly `shell.send_mail` and the card arguments
//!    built from THESE values (account, to, cc, bcc, subject, body, in_reply_to), for the agent
//!    the call arrived as. The shell's refusal is never relayed: its sentence about a mismatch
//!    quotes the approved mail, so it is mapped to a fixed sentence and kept at debug;
//! 4. with no id, only where the shell's own mode asks nobody (full bypass), and then only after
//!    the call has been written into the record of unasked actions: if that cannot be done,
//!    nothing is sent;
//! 5. only then is the mail built and delivered.

use yantrik_ipc_transport::gate::{self, Authority, CallingAgent};
use yantrik_ipc_transport::unasked::{self, Record};

use super::*;
use crate::smtp::smtp_send;

/// No grant stood behind the mail (nothing handed over, and the mode asks somebody).
const NO_GRANT: i32 = -32010;
/// A grant was handed over and the shell would not spend it for this mail.
const GRANT_REFUSED: i32 = -32011;
/// The grant was spent and the mail server (or the build of the message) did not take the mail.
const PROVIDER_FAILED: i32 = -32013;

/// The mail would run unasked and could not be written down first.
const NOT_RECORDED: i32 = -32012;

/// This method's own door, in words: the way forward for a caller with no grant.
const DOOR: &str = "GRANT: an agent's mail goes only with the person's Allow. Ask for `shell.send_mail` \
    (request_approval, app `shell`, action `send_mail`) with these exact arguments: the account, to, cc, bcc, \
    subject, body and in_reply_to, each of the free-text ones quoted as the card shows them. Wait for the \
    person, then hand the request id over here as `approval_id`. Do not send the id as `grant` on `app.act` \
    or `yos act`: the shell would spend it on its own `send_mail`, which sends nothing. Nothing was sent.";

const NOT_WRITTEN: &str = "In full bypass nothing is asked, and what runs is written into the record of unasked actions \
    before it goes. That could not be done, so nothing was sent.";

/// What an id the shell refused was, said in this service's own words. The shell's sentence for a
/// different mail quotes the mail that was approved, and that is not the caller's to read.
fn refusal_in_our_words(shell_said: &str) -> &'static str {
    // `Authority::spend` wraps the shell's sentence: "GRANT: `id` does not authorise app.action — <why> Nothing...".
    // The id has been checked to hold no dash or backtick, so the first " — " is the wrapper's.
    let why = shell_said.split_once(" — ").map_or(shell_said, |(_, why)| why);
    let after_id = why.strip_prefix('`').and_then(|w| w.split_once('`')).map_or("", |(_, rest)| rest);
    if why.starts_with("no approval request") || after_id.starts_with(" has expired") {
        "That approval is unknown or has expired. Ask the person again. Nothing was sent."
    } else if after_id.starts_with(" was already used") {
        "That approval was already used: an Allow covers one mail, once. Nothing was sent."
    } else if after_id.starts_with(" was approved for") {
        "That approval is bound to a different mail than this one: every part of the mail must be what the person was shown. Nothing was sent."
    } else {
        "That approval does not stand for this mail: it was not allowed, or it was asked for by another agent. Nothing was sent."
    }
}

/// An approval id as the shell mints them: letters, digits, `-`, `_` and `.`.
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The gate. `caller` is the agent the call arrived as (`None` for the companion, which is no
/// agent); `record` writes a call that runs unasked into the shell's record; `deliver` sends.
pub(crate) fn gate_and_send(
    request: &SendAskedRequest,
    account: &Account,
    mut authority: Authority,
    caller: Option<&CallingAgent>,
    record: &dyn Fn(&Record<'_>) -> Result<(), String>,
    deliver: &dyn Fn(&Account, &ComposeRequest) -> Result<(), ServiceError>,
) -> Result<(), ServiceError> {
    let refuse = |code: i32, message: &str| ServiceError { code, message: message.to_string() };
    request.refuse_unsafe_values().map_err(|m| ServiceError { code: -32602, message: m })?;
    if !account.email.eq_ignore_ascii_case(request.account.trim()) {
        return Err(refuse(-32602, "the account on the card is not an account of this machine; nothing was sent."));
    }
    if request.to.is_empty() {
        return Err(refuse(-32602, "a mail needs at least one recipient; nothing was sent."));
    }
    for (name, list) in [("to", &request.to), ("cc", &request.cc), ("bcc", &request.bcc)] {
        for address in list {
            if address.parse::<lettre::message::Mailbox>().is_err() {
                return Err(ServiceError { code: -32602, message: format!("`{name}` has an address that is not one; nothing was sent.") });
            }
        }
    }
    let args = request.card_args();
    let grant = request.approval_id.as_deref().map(str::trim).filter(|g| !g.is_empty());
    match grant {
        Some(id) => {
            if !plain_id(id) {
                return Err(refuse(GRANT_REFUSED, refusal_in_our_words("no approval request")));
            }
            authority.spend(id, SEND_MAIL_APP, SEND_MAIL_ACTION, SEND_MAIL_GRADE, &args, caller).map_err(|why| {
                tracing::debug!(kind = yantrik_ipc_transport::service_kind(&why), "the shell would not spend the approval for a mail");
                if why.starts_with("CEILING:") {
                    return refuse(NO_GRANT, &why);
                }
                refuse(GRANT_REFUSED, refusal_in_our_words(&why))
            })?;
            gate::decide(&authority, SEND_MAIL_APP, SEND_MAIL_ACTION, SEND_MAIL_GRADE, SEND_MAIL_PURPOSE)
                .map_err(|why| refuse(NO_GRANT, &why))?;
        }
        None => {
            // Honoured only where the mode asks nobody, and then written down BEFORE the mail goes.
            unasked::decide_with(&authority, SEND_MAIL_APP, SEND_MAIL_ACTION, SEND_MAIL_GRADE, SEND_MAIL_PURPOSE, &args, |r| record(r))
                .map_err(|why| {
                    tracing::debug!(kind = yantrik_ipc_transport::service_kind(&why), "a mail without an approval was refused");
                    if why.starts_with("NOT RUN:") {
                        refuse(NOT_RECORDED, NOT_WRITTEN)
                    } else if why.starts_with("CEILING:") {
                        refuse(NO_GRANT, &why)
                    } else {
                        refuse(NO_GRANT, DOOR)
                    }
                })?;
        }
    }

    let compose = ComposeRequest {
        to: request.to.clone(),
        cc: request.cc.clone(),
        bcc: request.bcc.clone(),
        subject: request.subject.clone(),
        body: request.body.clone(),
        reply_to_id: request.in_reply_to.clone(),
        signature: None,
    };
    // The Allow is spent by now: a failure from here is said with a code of its own, so the shell can tell
    // "the mail server did not take it" from "the service could not be reached" (both were -32000).
    deliver(account, &compose).map_err(|e| ServiceError { code: PROVIDER_FAILED, message: e.message })
}

/// The key beside the params that names the process an agent's call came from, set by the shell
/// when it sends on an agent's behalf (`shell.send_mail_asked`, #1666).
pub(crate) const AGENT_PID: &str = "agent_pid";

/// The pid a token is checked against: the agent's own process when `peer_pid` is the desktop's
/// shell and says so, otherwise the peer's own pid. `exe_of` reads the program a pid runs.
pub(crate) fn vouched_pid(peer_pid: Option<u32>, agent_pid: Option<u64>, exe_of: impl Fn(u32) -> Option<String>) -> Option<u32> {
    let from_the_shell = peer_pid.and_then(&exe_of).is_some_and(|exe| yantrik_ipc_transport::owner::is_shell_binary(&exe));
    match agent_pid.and_then(|p| u32::try_from(p).ok()).filter(|p| *p > 0) {
        Some(pid) if from_the_shell => Some(pid),
        _ => peer_pid,
    }
}

impl EmailHandler {
    /// `email.send_asked`: see [`gate_and_send`]. `peer_pid` is the kernel's account of the caller;
    /// an `agent_token` beside the params names the agent the call is for, as on `app.act`.
    pub(crate) fn send_asked(&self, mut params: serde_json::Value, peer_pid: Option<u32>) -> Result<serde_json::Value, ServiceError> {
        let token = params
            .as_object_mut()
            .and_then(|m| m.remove(gate::AGENT_TOKEN))
            .and_then(|t| t.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string));
        // The pid of the agent's own process rides beside the token only when the shell makes the
        // call for it (`shell.send_mail_asked`, #1666): the shell is the peer then, and a token is
        // believed only against the process it was issued into. From anyone else it is dropped.
        let agent_pid = params.as_object_mut().and_then(|m| m.remove(AGENT_PID)).and_then(|p| p.as_u64());
        let pid = vouched_pid(peer_pid, agent_pid, |pid| yantrik_ipc_transport::owner::exe_of(pid as i32));
        // How the request was asked goes by the token of this call, here as at every other door.
        let mut authority = Authority::now();
        authority.held_by(&yantrik_ipc_transport::reach::held_of(token.as_deref()).map_err(|_| ServiceError {
            code: NO_GRANT,
            message: DOOR.to_string(),
        })?);
        let caller = token.map(|token| CallingAgent { token, pid });
        let request: SendAskedRequest = serde_json::from_value(params).map_err(|e| ServiceError {
            code: -32602,
            message: format!("Invalid send_asked params: {e}"),
        })?;
        request.refuse_unsafe_values().map_err(|m| ServiceError { code: -32602, message: m })?;
        // The account by its address, exactly: `pick` falls back to the first account, and a mail
        // the card named from one address must never leave from another.
        let all = self.all_accounts()?;
        let found = all.iter().find(|a| a.email.eq_ignore_ascii_case(request.account.trim())).ok_or_else(|| ServiceError {
            code: -32602,
            message: "the account on the card is not an account of this machine; nothing was sent.".into(),
        })?;
        let account = self.get_account(&found.id)?;
        gate_and_send(&request, &account, authority, caller.as_ref(), &unasked::record, &|a, c| smtp_send(a, c, true))?;
        Ok(serde_json::json!({ "sent": true }))
    }
}
