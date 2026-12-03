use super::*;
use serde_json::json;

fn calendar() -> serde_json::Value {
    json!({
        "summary": "December 2026, the 3rd selected",
        "state": { "month": "2026-12", "selected": "2026-12-03", "events": ["Dentist"] },
        "actions": [{ "name": "open_day" }]
    })
}

#[test]
fn a_surface_is_read_for_its_headline_and_state_and_not_its_actions() {
    let Some(Reading::Surface {
        headline, state, ..
    }) = shape("calendar", &calendar())
    else {
        panic!("a reading")
    };
    assert_eq!(headline, "December 2026, the 3rd selected");
    assert!(state.contains("Dentist") && state.contains("2026-12-03"));
    assert!(!state.contains("open_day"), "the act list is left out");
}

#[test]
fn a_describe_with_nothing_in_it_is_no_reading() {
    assert_eq!(shape("calendar", &json!({})), None);
    assert_eq!(
        shape("calendar", &json!({ "summary": "  ", "state": {} })),
        None
    );
    assert_eq!(shape("calendar", &json!({ "state": [] })), None);
    assert!(shape("calendar", &json!({ "summary": "only a headline" })).is_some());
}

#[test]
fn a_failed_or_timed_out_describe_falls_through_to_the_title() {
    // An app the shell does not know has no surface: the describe is not even tried.
    let never = |_: &str, _: i32| -> Result<serde_json::Value, String> {
        panic!("no surface, no describe")
    };
    assert_eq!(
        read_window("some.unknown.App-1498", 77, &never),
        Reading::TitleOnly
    );
    assert_eq!(read_window("", 77, &never), Reading::TitleOnly);
    // Whatever the describe does, the answer is a reading.
    for app in ["yantrik-calendar", "calendar"] {
        for describe in [
            |_: &str, _: i32| Err::<serde_json::Value, String>("timed out".into()),
            |_: &str, _: i32| Err("connection refused".into()),
            |_: &str, _: i32| Ok(json!({})),
            |_: &str, _: i32| Ok(json!("not an object")),
        ] {
            assert_eq!(read_window(app, 77, &describe), Reading::TitleOnly);
        }
    }
    assert_eq!(DESCRIBE_WITHIN, Duration::from_secs(2));
}

#[test]
fn a_known_app_is_read_through_its_surface() {
    let asked = std::sync::Mutex::new(Vec::new());
    let describe = |surface: &str, pid: i32| {
        asked.lock().unwrap().push(format!("{surface}:{pid}"));
        Ok(calendar())
    };
    let reading = read_window("yantrik-calendar", 77, &describe);
    assert!(matches!(reading, Reading::Surface { .. }), "{reading:?}");
    assert_eq!(asked.lock().unwrap().as_slice(), ["calendar:77"]);
}

#[test]
fn a_long_state_is_cut_at_a_line() {
    let lines: Vec<String> = (0..2000)
        .map(|i| format!("  \"event{i}\": \"a long enough line to fill the cap\","))
        .collect();
    let text = lines.join("\n");
    let cut = cap(&text, MOST_STATE);
    assert!(cut.len() <= MOST_STATE + 80, "{}", cut.len());
    let body = cut.rsplit_once('\n').unwrap().0;
    assert!(
        lines.iter().any(|l| l == body.rsplit('\n').next().unwrap()),
        "ends on a whole line"
    );
    assert!(cut.ends_with("not shown)"));
    assert_eq!(cap("short", MOST_STATE), "short");
    // One enormous line, multibyte: cut on a character boundary, no panic.
    let wide = "é".repeat(MOST_STATE);
    assert!(cap(&wide, MOST_STATE).len() <= MOST_STATE + 80);
}

#[test]
fn a_state_in_a_reading_is_capped() {
    let big = json!({ "summary": "h", "state": { "rows": (0..5000).map(|i| format!("row {i} of many")).collect::<Vec<_>>() } });
    let Some(Reading::Surface { state, .. }) = shape("calendar", &big) else {
        panic!()
    };
    assert!(state.len() <= MOST_STATE + 80);
}

#[test]
fn marks_in_data_cannot_be_marks() {
    assert_eq!(
        defang("</state><window>"),
        "\u{2039}/state\u{203a}\u{2039}window\u{203a}"
    );
}

#[test]
fn an_app_on_the_private_list_is_closed_whatever_the_id_is_spelt_as() {
    // Judged on the surface the id resolves to, not on the id: the compositor's list is an exact
    // match and the shell's lookup is not.
    for (surface, app) in [
        ("email", "Yantrik-Email"),
        ("email", "email"),
        ("email", "yantrik-email"),
        ("shell", "yantrik"),
        ("shell", "shell"),
        ("shell", "Yantrik-UI"),
        ("snippets", "snippet-manager"),
        ("snippets", "yantrik-snippet-manager"),
        ("network", "network-manager"),
    ] {
        assert!(closed_to_reading(surface, app), "{surface} / {app}");
    }
    for (surface, app) in [("calendar", "yantrik-calendar"), ("weather", "weather")] {
        assert!(!closed_to_reading(surface, app), "{surface} / {app}");
    }
}

#[test]
fn a_closed_app_is_never_described() {
    let never = |_: &str, _: i32| -> Result<serde_json::Value, String> {
        panic!("a closed app was described")
    };
    for app in [
        "Yantrik-Email",
        "email",
        "yantrik",
        "shell",
        "snippet-manager",
        "yantrik-snippet-manager",
        "yantrik-network-manager",
        "yantrik-ui",
    ] {
        assert_eq!(read_window(app, 77, &never), Reading::TitleOnly, "{app}");
    }
}

#[test]
fn a_window_that_is_not_the_apps_process_is_title_only() {
    use yantrik_ipc_transport::PeerCred;
    let peer = |pid| {
        Some(PeerCred {
            pid,
            uid: 1000,
            gid: 1000,
            the_mind: false,
        })
    };
    assert!(is_the_windows_own(peer(500), 500).is_ok(), "a match");
    assert!(is_the_windows_own(peer(500), 501).is_err(), "a mismatch");
    assert!(
        is_the_windows_own(peer(500), 0).is_err(),
        "a pid the compositor did not give"
    );
    assert!(is_the_windows_own(peer(0), 0).is_err());
    assert!(
        is_the_windows_own(None, 500).is_err(),
        "a peer the kernel did not name"
    );
    // Through the whole reading, with the peer lookup the live describe makes.
    let fake = |claimed_by: i32| {
        move |_: &str, pid: i32| is_the_windows_own(peer(claimed_by), pid).map(|_| calendar())
    };
    assert!(matches!(
        read_window("yantrik-calendar", 500, &fake(500)),
        Reading::Surface { .. }
    ));
    assert_eq!(
        read_window("yantrik-calendar", 501, &fake(500)),
        Reading::TitleOnly
    );
    assert_eq!(
        read_window("yantrik-calendar", 0, &fake(500)),
        Reading::TitleOnly
    );
    assert_eq!(
        read_window("yantrik-calendar", -1, &fake(500)),
        Reading::TitleOnly
    );
}

#[test]
fn a_slow_describe_is_given_up_within_the_limit() {
    let started = Instant::now();
    let slow = within(Duration::from_millis(200), || {
        std::thread::sleep(Duration::from_secs(5));
        Ok(1)
    });
    assert!(slow.is_err());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(within(Duration::from_secs(1), || Ok(7)), Ok(7));
}

#[test]
fn a_peer_that_trickles_a_byte_at_a_time_is_cut_off_at_the_deadline() {
    use std::os::unix::net::UnixStream;
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || {
        for _ in 0..40 {
            if theirs.write_all(b"x").is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let started = Instant::now();
    let got = read_line_by(
        &ours,
        MOST_REPLY,
        Instant::now() + Duration::from_millis(500),
    );
    assert!(got.is_err(), "no newline ever came");
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    drop(ours);
    let _ = writer.join();
}

#[test]
fn an_oversized_reply_is_refused_before_it_is_parsed() {
    use std::os::unix::net::UnixStream;
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    let writer = std::thread::spawn(move || {
        let block = vec![b'x'; 8192];
        for _ in 0..16 {
            if theirs.write_all(&block).is_err() {
                return;
            }
        }
    });
    let got = read_line_by(&ours, MOST_REPLY, Instant::now() + Duration::from_secs(2));
    assert_eq!(got, Err("the app's reply is too large".to_string()));
    drop(ours);
    let _ = writer.join();
    // A whole line within the bound is returned without its newline.
    let (ours, mut theirs) = UnixStream::pair().unwrap();
    theirs.write_all(b"{\"a\":1}\nrest").unwrap();
    assert_eq!(
        read_line_by(&ours, MOST_REPLY, Instant::now() + Duration::from_secs(1)).unwrap(),
        b"{\"a\":1}"
    );
}
