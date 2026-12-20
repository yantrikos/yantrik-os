//! V1 (#1839): provider profiles decide who vouches. The fifteen tests of the slice.

use super::*;

// ── V1: provider profiles decide who vouches (#1839) ─────────────────────────────────────────

/// A real header block from the test mailbox, every address, domain, IP, id and signature replaced.
const FIXTURE: &str = "Return-Path: <id@sender.example>\n\
Delivered-To: me@account.example\n\
Authentication-Results: fr-int-smtpin23.hostinger.io;\n\
\tdkim=pass header.d=sender.example header.s=hostingermail-a header.b=AAAA;\n\
\tdmarc=pass (policy=none) header.from=sender.example;\n\
\tspf=pass (fr-int-smtpin23.hostinger.io: domain of alice@sender.example designates 192.0.2.10 as permitted sender) smtp.mailfrom=alice@sender.example\n\
ARC-Seal: i=1; a=rsa-sha256; d=sender.example; s=hostingermail-a; cv=none;\n\
\tt=1797741985;\n\
\tb=AAAA\n\
ARC-Message-Signature: i=1; a=rsa-sha256; c=relaxed/relaxed; d=sender.example;\n\
\ts=hostingermail-a; t=1797741985;\n\
\th=from:from:reply-to:subject:subject:date:date:message-id:message-id:\n\
\t to:to:cc:mime-version:mime-version:content-type:content-type:\n\
\t content-transfer-encoding:content-transfer-encoding:dkim-signature;\n\
\tbh=AAAA;\n\
\tb=AAAA\n\
ARC-Authentication-Results: i=1;\n\
\tfr-int-smtpin23.hostinger.io;\n\
\tdkim=pass header.d=sender.example header.s=hostingermail-a header.b=AAAA;\n\
\tdmarc=pass (policy=none) header.from=sender.example;\n\
\tspf=pass (fr-int-smtpin23.hostinger.io: domain of alice@sender.example designates 192.0.2.10 as permitted sender) smtp.mailfrom=alice@sender.example\n\
Received: from fr-int-hmail-krelay10.hostinger.io (fr-int-hmail-krelay10.hostinger.io [192.0.2.10])\n\
\tby fr-int-smtpin23.hostinger.io (mx.hostinger.com) with ESMTPS id QUEUEID\n\
\tfor <me@account.example>; Sun, 20 Dec 2026 04:46:25 +0000 (UTC)\n\
Received: from smtp.hostinger.com (192.0.2.10)\n\
\x20 by smtp.hostinger.com (KumoMTA 192.0.2.10)\n\
\x20 with ESMTPSA (TLSv1_3:TLS13_AES_256_GCM_SHA384)  id QUEUEID for <me@account.example>;\n\
\x20 Sun, 20 Dec 2026 04:46:25 +0000\n\
DKIM-Signature: v=1; a=rsa-sha256; c=relaxed/relaxed; d=sender.example;\n\
\ts=hostingermail-a; t=1797741985;\n\
\th=from:from:reply-to:subject:subject:date:date:message-id:message-id:\n\
\t to:to:cc:mime-version:mime-version:content-type:content-type:\n\
\t content-transfer-encoding:content-transfer-encoding;\n\
\tbh=AAAA;\n\
\tb=AAAA\n\
Received: from [192.0.2.10] ([192.0.2.10])\n\
\tby smtp.hostinger.com with ESMTPSA\n\
\tid QUEUEID\n\
\t(envelope-from <alice@sender.example>)\n\
\tfor <me@account.example>; Sun, 20 Dec 2026 04:46:24 +0000\n\
From: alice@sender.example\n\
To: me@account.example\n\
Date: Sun, 20 Dec 2026 04:46:21 -0000\n\
Message-ID: <id@sender.example>\n\
Subject: A test subject\n\
";

fn fixture_time() -> i64 {
    use chrono::TimeZone;
    chrono::Utc.with_ymd_and_hms(2026, 12, 20, 4, 46, 25).unwrap().timestamp()
}

/// The fixture as raw bytes, with CRLF line ends as a server sends them.
fn bytes(text: &str) -> Vec<u8> {
    text.replace("\r\n", "\n").replace('\n', "\r\n").into_bytes()
}

fn fixture_bytes() -> Vec<u8> {
    bytes(FIXTURE)
}

fn read(text: &str, internal: i64) -> Header {
    parse_headers(1, String::new(), internal, 10, &bytes(text))
}

fn verdict_on(text: &str, internal: i64, host: &str) -> &'static str {
    let h = read(text, internal);
    crate::mail_index::auth::authenticated(&h, crate::mail_index::profiles::for_host(host)).as_str()
}

fn verdict(text: &str, internal: i64) -> &'static str {
    verdict_on(text, internal, "imap.hostinger.com")
}

/// The fixture without a header block's `Received` lines (each with its continuation lines).
fn without_received(text: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        let continued = line.starts_with(' ') || line.starts_with('\t');
        if !continued {
            skipping = line.to_ascii_lowercase().starts_with("received:");
        }
        if !skipping {
            out.push_str(line);
        }
    }
    out
}

/// The fixture without its provider's `Authentication-Results` header (not the ARC one).
fn without_provider_result(text: &str) -> String {
    let mut out = String::new();
    let mut skipping = false;
    for line in text.split_inclusive('\n') {
        let continued = line.starts_with(' ') || line.starts_with('\t');
        if !continued {
            skipping = line.starts_with("Authentication-Results:");
        }
        if !skipping {
            out.push_str(line);
        }
    }
    out
}

fn first_received(text: &str, new: &str) -> String {
    text.replacen("by fr-int-smtpin23.hostinger.io (mx.hostinger.com)", new, 1)
}

// V1 test 1
#[test]
fn the_real_header_block_passes_on_the_profiled_host_and_not_on_another() {
    let t = fixture_time();
    assert_eq!(verdict(FIXTURE, t), "pass");
    assert_eq!(verdict_on(FIXTURE, t, "imap.example.org"), "unknown");
    // The raw bytes parse the way the rule reads them.
    let h = parse_headers(1, String::new(), t, 10, &fixture_bytes());
    assert!(h.auth_above_received);
    assert_eq!(h.received_by.as_deref(), Some(SERVER));
    assert_eq!(h.received_at, Some(t));
    assert!(h.single_sender());
}

// V1 test 2
#[test]
fn no_received_header_at_all_is_unknown() {
    assert_eq!(verdict(&without_received(FIXTURE), fixture_time()), "unknown");
}

// V1 test 3
#[test]
fn a_first_received_naming_another_by_host_is_unknown() {
    let t = fixture_time();
    assert_eq!(verdict(&first_received(FIXTURE, "by fr-int-smtpin24.hostinger.io (mx.hostinger.com)"), t), "unknown", "another hostinger.io label");
    assert_eq!(verdict(&first_received(FIXTURE, "by mx.evil.example (mx.hostinger.com)"), t), "unknown", "a foreign host");
    // A foreign host named by both the result and the line is still not the provider's.
    let foreign = first_received(FIXTURE, "by mx.evil.example (mx.hostinger.com)").replacen("Authentication-Results: fr-int-smtpin23.hostinger.io;", "Authentication-Results: mx.evil.example;", 1);
    assert_eq!(verdict(&foreign, t), "unknown");
}

// V1 test 4
#[test]
fn a_sender_written_pass_below_the_first_received_is_unknown() {
    let t = fixture_time();
    let removed = without_provider_result(FIXTURE);
    assert_eq!(verdict(&removed, t), "unknown", "no result at all");
    let forged = removed.replacen(
        "DKIM-Signature:",
        &format!("Authentication-Results: {SERVER}; dmarc=pass header.from=sender.example\nDKIM-Signature:"),
        1,
    );
    assert_eq!(verdict(&forged, t), "unknown", "a pass written below the provider's place");
}

// V1 test 5
#[test]
fn a_trusted_fail_stays_a_fail_and_two_disagreeing_results_are_unknown() {
    let t = fixture_time();
    let failing = FIXTURE.replacen("dmarc=pass (policy=none)", "dmarc=fail (policy=none)", 1);
    let with_forged_pass = failing.replacen(
        "DKIM-Signature:",
        &format!("Authentication-Results: {SERVER}; dmarc=pass header.from=sender.example\nDKIM-Signature:"),
        1,
    );
    assert_eq!(verdict(&failing, t), "fail");
    assert_eq!(verdict(&with_forged_pass, t), "fail", "a pass written lower down is never looked at");
    let two = FIXTURE.replacen("dmarc=pass (policy=none) header.from=sender.example;", "dmarc=pass header.from=sender.example;\n\tdmarc=fail header.from=sender.example;", 1);
    assert_eq!(verdict(&two, t), "unknown", "disagreeing results in the one field");
    // A fail from a header that fails the profile's checks is not a trusted fail.
    assert_eq!(verdict_on(&failing, t, "imap.example.org"), "unknown");
}

// V1 test 6
#[test]
fn the_arrival_time_must_agree_within_120_seconds_as_instants() {
    let t = fixture_time();
    for (delta, want) in [(120, "pass"), (-120, "pass"), (121, "unknown"), (-121, "unknown"), (0, "pass")] {
        assert_eq!(verdict(FIXTURE, t + delta), want, "internal date {delta:+} s");
    }
    let no_date = FIXTURE.replacen("for <me@account.example>; Sun, 20 Dec 2026 04:46:25 +0000 (UTC)", "for <me@account.example>", 1);
    assert_eq!(verdict(&no_date, t), "unknown", "no date on the line");
    let garbage = FIXTURE.replacen("Sun, 20 Dec 2026 04:46:25 +0000 (UTC)", "sometime last week", 1);
    assert_eq!(verdict(&garbage, t), "unknown", "a date that does not parse");
    assert_eq!(verdict(FIXTURE, 0), "unknown", "no valid internal date");
    let other_zone = FIXTURE.replacen("Sun, 20 Dec 2026 04:46:25 +0000 (UTC)", "Sun, 20 Dec 2026 10:16:25 +0530 (IST)", 1);
    assert_eq!(verdict(&other_zone, t), "pass", "the same instant in another zone");
    let west = FIXTURE.replacen("Sun, 20 Dec 2026 04:46:25 +0000 (UTC)", "Sat, 19 Dec 2026 20:46:25 -0800 (PST)", 1);
    assert_eq!(verdict(&west, t), "pass");
}

// V1 test 7
#[test]
fn a_copy_placed_in_the_mailbox_with_matching_headers_and_date_reads_as_pass_the_stated_residual() {
    // IMAP cannot prove how a message entered a mailbox: a mail client, an import tool or a
    // program with insert rights can place a copy that keeps these headers and the arrival time.
    // Accepted for sender labels only (design 4.1), and written down here so it stays stated.
    let t = fixture_time();
    assert_eq!(verdict(FIXTURE, t), "pass");
    assert_eq!(verdict(FIXTURE, t + 86_400), "unknown", "the same bytes a day later");
}

// V1 test 8
#[test]
fn only_one_label_under_the_providers_domain_is_a_server_id() {
    let t = fixture_time();
    for id in ["hostinger.io", "a.b.hostinger.io", "smtpin.hostinger.io.evil.example", "xhostinger.io", ""] {
        let swapped = FIXTURE.replace(SERVER, id);
        assert_eq!(verdict(&swapped, t), "unknown", "server id {id:?}");
    }
    assert_eq!(verdict(&FIXTURE.replace(SERVER, "FR-INT-SMTPIN23.Hostinger.io."), t), "pass", "case and a trailing dot are ignored");
}

// V1 test 9
#[test]
fn the_imap_host_is_matched_exactly_and_ignoring_case() {
    use crate::mail_index::profiles::for_host;
    assert_eq!(for_host("IMAP.Hostinger.com").map(|p| (p.name, p.version)), Some(("hostinger", 1)));
    assert!(for_host("imap.hostinger.com.evil.example").is_none());
    assert!(for_host("mail.hostinger.com").is_none());
    assert!(for_host("imap.hostinger.com ").is_none(), "no trimming, no suffix rule");
    assert!(for_host("").is_none());
}

// V1 test 10
#[test]
fn only_an_explicit_dmarc_pass_is_a_pass() {
    let t = fixture_time();
    let with = |dmarc: &str| FIXTURE.replacen("dmarc=pass (policy=none) header.from=sender.example;", dmarc, 1);
    for (case, field) in [
        ("bestguesspass", "dmarc=bestguesspass header.from=sender.example;"),
        ("none", "dmarc=none header.from=sender.example;"),
        ("temperror", "dmarc=temperror header.from=sender.example;"),
        ("hidden in a comment", "dmarc=none (dmarc=pass header.from=sender.example);"),
        ("hidden in a quote", "dmarc=none reason=\"; dmarc=pass header.from=sender.example\";"),
        ("no dmarc result", "spf=pass smtp.mailfrom=alice@sender.example;"),
        ("another domain", "dmarc=pass header.from=other.example;"),
        ("no header.from", "dmarc=pass;"),
    ] {
        assert_ne!(verdict(&with(field), t), "pass", "{case}");
    }
    assert_eq!(verdict(&with("dmarc=pass header.from=sender.example;"), t), "pass");
}

// V1 test 11
#[test]
fn an_account_that_changes_under_the_sync_is_stale_and_writes_nothing() {
    fn run(snapshot: Account, resolved: Account) {
        let dir = Dir::new("stale");
        let world: Shared = Arc::new(Mutex::new(World::default()));
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let a = MailAdapter::new(&dir.0.join("email.json"), Box::new(FakeConnector(world.clone(), opened.clone())));
        // The same people, from a sync that was not interrupted: the baseline.
        a.call(method::ADAPTER_SET_ENABLED, &json!({"on": true}), &[], &|_| unreachable!()).unwrap();
        world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
        let list = [snapshot.clone()];
        let first = a.call(method::SYNC, &json!({}), &list, &|_| Ok(snapshot.clone())).unwrap();
        assert_eq!(first["accounts"][0]["ok"], true);
        let before = Db::open(&dir.0.join("mail-index.db")).unwrap();
        let (messages, signals) = (before.count("messages"), before.count("pending_signals"));
        let opens = opened.load(std::sync::atomic::Ordering::SeqCst);
        world.lock().unwrap().put("INBOX", mail(2, "new@x.org", T));
        let out = a.call(method::SYNC, &json!({}), &list, &|_| Ok(resolved.clone())).unwrap();
        assert_eq!(out["accounts"][0]["stale"], true);
        assert_eq!(out["accounts"][0]["ok"], false);
        let after = Db::open(&dir.0.join("mail-index.db")).unwrap();
        assert_eq!((after.count("messages"), after.count("pending_signals")), (messages, signals), "nothing written, no signal");
        assert_eq!(opened.load(std::sync::atomic::Ordering::SeqCst), opens, "no connection was opened for it");
        assert!(after.pending(50).unwrap().is_empty());
    }
    let profiled = account();
    let plain = Account { imap_server: "imap.example.org".into(), ..account() };
    run(profiled.clone(), plain.clone());
    run(plain.clone(), profiled.clone());
    run(profiled.clone(), Account { email: "other@example.org".into(), ..profiled.clone() });
    run(profiled.clone(), Account { imap_port: 143, ..profiled.clone() });
    run(profiled.clone(), Account { id: "a9".into(), ..profiled.clone() });
}

// V1 test 12
#[test]
fn a_leftover_trusted_authserv_ids_key_is_read_without_error_and_changes_nothing() {
    let (dir, a, world) = adapter("leftover");
    call(&a, method::ADAPTER_SET_ENABLED, json!({"on": true}));
    std::fs::write(
        dir.0.join("email.json"),
        br#"[{"id":"a1","email":"me@example.org","imap_server":"imap.example.org","trusted_authserv_ids":["mx.example.org"]}]"#,
    )
    .unwrap();
    // An unprofiled account: the old list would have made this a pass.
    let plain = Account { imap_server: "imap.example.org".into(), ..account() };
    world.lock().unwrap().put("INBOX", mail(1, "old@x.org", T - 9000));
    world.lock().unwrap().put("Sent", sent(1, "friend@x.org"));
    let sync = |acct: &Account| a.call(method::SYNC, &json!({}), &[acct.clone()], &|_| Ok(acct.clone())).unwrap();
    assert_eq!(sync(&plain)["accounts"][0]["ok"], true);
    let mut m = mail(2, "friend@x.org", T);
    m.auth_results = vec!["mx.example.org; dmarc=pass header.from=x.org".into()];
    world.lock().unwrap().put("INBOX", m);
    assert_eq!(sync(&plain)["accounts"][0]["ok"], true);
    let p = call(&a, method::PENDING, json!({}))["signals"].clone();
    assert_eq!(p[0]["authenticated"], "unknown");
    assert_eq!(p[0]["sender"], "stranger");
    // A garbled file is not read at all any more.
    std::fs::write(dir.0.join("email.json"), b"{ not a list").unwrap();
    assert_eq!(sync(&plain)["accounts"][0]["ok"], true);
}

// V1 test 13
#[test]
fn describe_says_what_was_checked_for_each_account() {
    let (_dir, a, _world) = adapter("describe");
    let profiled = account();
    let plain = Account { id: "a2".into(), email: "me2@example.org".into(), imap_server: "imap.example.org".into(), ..account() };
    let out = a.call(method::ADAPTER_DESCRIBE, &json!({}), &[profiled, plain], &|_| unreachable!()).unwrap();
    assert_eq!(
        out["accounts"][0]["vouching"],
        json!({
            "profile": "hostinger", "version": 1,
            "evidence": "The configured provider, first receiving server, sender domain and arrival times matched. Copied or imported mail can also match these checks."
        })
    );
    assert_eq!(
        out["accounts"][1]["vouching"],
        json!({"profile": null, "evidence": "No profile for this mail server: every sender is treated as new."})
    );
}

// V1 test 14
#[test]
fn a_written_to_sender_with_the_providers_headers_is_known_on_a_profiled_account_and_a_stranger_otherwise() {
    let run = |acct: Account| -> Value {
        let r = Rig::new("e2e");
        r.add("Sent", sent(1, "alice@sender.example"));
        let go = |r: &Rig| {
            let mut src = Fake::new(&r.world);
            sync_account(&r.db, &AccountView::of(&acct), &["me@example.org".to_string()], &mut src, T, r.db.state().unwrap().1).unwrap();
        };
        go(&r);
        let t = fixture_time();
        r.add("INBOX", Header { uid: 1, ..parse_headers(1, String::new(), t, 10, &fixture_bytes()) });
        go(&r);
        let p = r.pending();
        assert_eq!(p.len(), 1);
        p[0].clone()
    };
    let known = run(account());
    assert_eq!(known["sender"], "known");
    assert_eq!(known["authenticated"], "pass");
    // Still outside mail: the signal is a `mail.new`, which the ingestion labels `untrusted:mail`.
    assert_eq!(known["kind"], "mail.new");
    let plain = run(Account { imap_server: "imap.example.org".into(), ..account() });
    assert_eq!(plain["sender"], "stranger");
    assert_eq!(plain["authenticated"], "unknown");
    assert_eq!(plain["kind"], "mail.new");
}
