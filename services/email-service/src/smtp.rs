//! The one place a mail is built and handed to a mail server (#1348).
//!
//! Nothing else in the tree speaks SMTP (`send_asked_tests::no_other_file_speaks_smtp`). The
//! person's own Send (`email.send_message`, desktop programs only) and the gate every agent's mail
//! passes (`send_asked::gate_and_send`) both end in [`smtp_send`].

use super::*;

/// A header value with a control character in it (a line break above all) is refused, never
/// cleaned: it is how one header becomes two (a Bcc smuggled in through a subject).
pub(crate) fn refuse_unsafe_headers(compose: &ComposeRequest) -> Result<(), ServiceError> {
    let bad = |v: &str| yantrik_ipc_contracts::email::has_header_control(v);
    let lists = [&compose.to, &compose.cc, &compose.bcc];
    if bad(&compose.subject)
        || lists.iter().any(|l| l.iter().any(|v| bad(v)))
        || compose.reply_to_id.as_deref().is_some_and(bad)
    {
        return Err(ServiceError {
            code: -32602,
            message: "a recipient, the subject or the reply id has a line break or another control character in it; nothing was sent".into(),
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
pub(crate) fn smtp_send(account: &Account, compose: &ComposeRequest, alternative: bool) -> Result<(), ServiceError> {
    use lettre::{Message, Transport};

    refuse_unsafe_headers(compose)?;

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
    tracing::info!(count = recipients, "Email sent");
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
pub(crate) fn smtp_transport(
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
pub(crate) fn is_loopback(server: &str) -> bool {
    let host = server.trim().trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

