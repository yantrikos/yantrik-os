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
        Reading::Refused("pid")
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

static TEST_SLOTS: Slots = Slots::new(2);
static SLOW_SLOTS: Slots = Slots::new(2);

#[test]
fn a_slow_describe_is_given_up_within_the_limit() {
    let started = Instant::now();
    let slow = within(&SLOW_SLOTS, Duration::from_millis(200), |_| {
        std::thread::sleep(Duration::from_millis(600));
        Ok(1)
    });
    assert!(slow.is_err());
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
    // The thread is left to finish and its place is given back when it does.
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(
        within(&SLOW_SLOTS, Duration::from_secs(1), |_| Ok(7)),
        Ok(7)
    );
}

#[test]
fn a_third_describe_at_once_is_refused_without_waiting() {
    let release = std::sync::Arc::new(std::sync::Barrier::new(3));
    let held: Vec<_> = (0..2)
        .map(|_| {
            let release = release.clone();
            std::thread::spawn(move || {
                within(&TEST_SLOTS, Duration::from_secs(5), move |_| {
                    release.wait();
                    Ok(1)
                })
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let third = within(&TEST_SLOTS, Duration::from_secs(5), |_| Ok(3));
    assert!(third.is_err(), "the third is refused");
    assert!(started.elapsed() < Duration::from_millis(200));
    release.wait();
    for h in held {
        assert_eq!(h.join().unwrap(), Ok(1));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        within(&TEST_SLOTS, Duration::from_secs(1), |_| Ok(4)),
        Ok(4)
    );
}

fn temp_socket(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("ask-window-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("s.sock").to_string_lossy().into_owned()
}

/// A listener that answers one line with a calendar's describe.
fn answering(path: &str) -> std::thread::JoinHandle<()> {
    use std::io::BufRead;
    let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else {
            return;
        };
        let mut line = String::new();
        let _ = std::io::BufReader::new(&stream).read_line(&mut line);
        let reply = yantrik_ipc_transport::RpcResponse::success(json!(1), calendar());
        let _ = (&stream).write_all((serde_json::to_string(&reply).unwrap() + "\n").as_bytes());
    })
}

#[test]
fn the_live_describe_reads_only_from_the_windows_own_process() {
    let own = std::process::id() as i32;
    let by = || Instant::now() + Duration::from_secs(2);
    let path = temp_socket("own");
    let server = answering(&path);
    let got = describe_at(&path, own, by(), &|_| true).expect("the peer is the window's own");
    assert_eq!(got["summary"], calendar()["summary"]);
    server.join().unwrap();
    // A pid that is not the peer's, and one that is not given: refused before anything is asked.
    for wrong in [own + 1, 0, -1] {
        let path = temp_socket(&format!("wrong{wrong}"));
        let server = answering(&path);
        let got = describe_at(&path, wrong, by(), &|_| true);
        assert!(got.is_err(), "pid {wrong}: {got:?}");
        drop(server); // still waiting in accept; the test process ends it
    }
    // The right pid, not the app's own program.
    let path = temp_socket("program");
    let _server = answering(&path);
    assert!(describe_at(&path, own, by(), &|_| false).is_err());
}

/// A listener with a backlog of one that never accepts, as a program can bind one.
fn never_accepting(path: &str) -> std::os::unix::net::UnixListener {
    use std::os::fd::FromRawFd;
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (to, from) in addr.sun_path.iter_mut().zip(path.as_bytes()) {
        *to = *from as libc::c_char;
    }
    let size = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0);
        assert!(fd >= 0);
        assert_eq!(
            libc::bind(fd, (&addr as *const libc::sockaddr_un).cast(), size),
            0
        );
        assert_eq!(libc::listen(fd, 1), 0);
        std::os::unix::net::UnixListener::from_raw_fd(fd)
    }
}

#[test]
fn a_program_that_never_accepts_is_waited_for_no_longer_than_the_deadline() {
    let path = temp_socket("full");
    let _listener = never_accepting(&path);
    // Fill the backlog: connections nobody accepts, until one is refused for being full.
    let mut held = Vec::new();
    let mut full = false;
    for _ in 0..64 {
        match connect_by(&path, Instant::now() + Duration::from_millis(30)) {
            Ok(s) => held.push(s),
            Err(_) => {
                full = true;
                break;
            }
        }
    }
    assert!(full, "the backlog filled");
    let started = Instant::now();
    let got = describe_at(
        &path,
        std::process::id() as i32,
        Instant::now() + Duration::from_millis(400),
        &|_| true,
    );
    assert!(got.is_err());
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn only_the_apps_own_installed_program_is_its_surface() {
    assert!(is_the_surfaces_program(
        "/opt/yantrik/bin/yantrik-calendar",
        "calendar"
    ));
    assert!(is_the_surfaces_program(
        "/opt/yantrik/bin/yantrik-calendar (deleted)",
        "calendar"
    ));
    for exe in [
        "/opt/yantrik/bin/yantrik-notes",
        "/tmp/yantrik-calendar",
        "/usr/bin/foot",
        "/opt/yantrik/bin/../yantrik-calendar",
        "",
    ] {
        assert!(!is_the_surfaces_program(exe, "calendar"), "{exe}");
    }
}

#[test]
fn the_installed_rc_xml_adds_to_the_compiled_private_list() {
    let installed =
        r#"<yantrik locator="/opt/yantrik/bin/yantrik-y" private="added-app yantrik-email"/>"#;
    let all = union_of(&["yantrik-email", "pinentry"], installed);
    for app in ["added-app", "yantrik-email", "pinentry"] {
        assert!(all.iter().any(|p| p == app), "{app}");
    }
    assert_eq!(
        union_of(&["pinentry"], "").len(),
        1,
        "no installed file: the compiled list"
    );
    assert!(
        union_of(&[], installed).is_empty(),
        "no compiled list: everything is closed"
    );
}

#[test]
fn a_surface_that_never_accepts_costs_the_ask_no_more_than_the_limit() {
    // The whole reading, the surface lookup included, with a calendar whose socket never accepts.
    static ONE: Slots = Slots::new(2);
    let path = temp_socket("lookup");
    let dir = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    let _listener = never_accepting(&dir.join("app-calendar.sock").to_string_lossy());
    let _held: Vec<_> = (0..8)
        .filter_map(|_| {
            connect_by(
                &dir.join("app-calendar.sock").to_string_lossy(),
                Instant::now() + Duration::from_millis(20),
            )
            .ok()
        })
        .collect();
    let started = Instant::now();
    let reading = read_window_in(
        dir,
        "yantrik-calendar",
        std::process::id() as i32,
        &ONE,
        Duration::from_millis(600),
    );
    assert_eq!(reading, Reading::TitleOnly);
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "{:?}",
        started.elapsed()
    );
    // The slots come back: a thread that never ended would keep its place for good.
    let waited = Instant::now();
    while ONE.taken() > 0 && waited.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(ONE.taken(), 0, "the describe's thread still holds its slot");
}

#[test]
fn with_both_slots_held_the_reading_is_the_title_at_once_and_nothing_connects() {
    static HELD: Slots = Slots::new(2);
    let path = temp_socket("held");
    let dir = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    let listener = std::os::unix::net::UnixListener::bind(dir.join("app-calendar.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let accepted = std::sync::Arc::new(AtomicUsize::new(0));
    let counting = {
        let accepted = accepted.clone();
        std::thread::spawn(move || {
            let until = Instant::now() + Duration::from_millis(700);
            while Instant::now() < until {
                if listener.accept().is_ok() {
                    accepted.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let release = std::sync::Arc::new(std::sync::Barrier::new(3));
    let holders: Vec<_> = (0..2)
        .map(|_| {
            let release = release.clone();
            std::thread::spawn(move || {
                within(&HELD, Duration::from_secs(5), move |_| {
                    release.wait();
                    Ok(1)
                })
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(HELD.taken(), 2);
    let started = Instant::now();
    let reading = read_window_in(
        dir,
        "yantrik-calendar",
        std::process::id() as i32,
        &HELD,
        Duration::from_secs(2),
    );
    assert_eq!(reading, Reading::TitleOnly);
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "{:?}",
        started.elapsed()
    );
    release.wait();
    for h in holders {
        let _ = h.join();
    }
    counting.join().unwrap();
    assert_eq!(accepted.load(Ordering::SeqCst), 0, "a connection was made");
}

#[test]
fn the_installed_rc_xml_file_is_read_through_a_seam() {
    let compiled = private_apps_in(std::path::Path::new("/nonexistent/rc.xml"));
    assert!(!compiled.is_empty(), "the compiled list");
    let dir = std::env::temp_dir();
    let small = dir.join(format!("rc-small-{}.xml", std::process::id()));
    std::fs::write(&small, r#"<yantrik locator="x" private="added-app"/>"#).unwrap();
    let with = private_apps_in(&small);
    assert!(with.iter().any(|p| p == "added-app"));
    assert_eq!(with.len(), compiled.len() + 1);
    // 300 KiB: read to 256 KiB and no further, without a panic.
    let big = dir.join(format!("rc-big-{}.xml", std::process::id()));
    let text = format!(
        "<yantrik locator=\"x\" private=\"added-early\"/>{}<yantrik locator=\"x\" private=\"added-late\"/>",
        " ".repeat(300 * 1024)
    );
    std::fs::write(&big, text).unwrap();
    let cut = private_apps_in(&big);
    assert!(cut.iter().any(|p| p == "added-early"));
    assert!(!cut.iter().any(|p| p == "added-late"), "read past 256 KiB");
}

#[test]
fn the_installed_private_list_is_closed_too() {
    let private: Vec<String> = ["yantrik-email", "extra-app"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(closed_in(&private, "extra-app", "Extra-App"));
    assert!(closed_in(&private, "calendar", "extra-app"));
    assert!(!closed_in(&private, "calendar", "yantrik-calendar"));
    assert!(closed_in(&private, "email.i2", "yantrik-email.i2"), "a number takes nobody off the list");
    assert!(crate::ask_window_card::is_terminal("yantrik-terminal.i2"), "and a terminal is one with a number too");
    assert_eq!(surface_name("yantrik-terminal.i2"), surface_name("yantrik-terminal"));
    assert!(surface_name("yantrik-terminal.i2").is_some());
    assert!(
        closed_in(&[], "calendar", "yantrik-calendar"),
        "no list, all closed"
    );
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

#[test]
fn a_refused_peer_says_which_check_refused_it() {
    let refusing =
        |why: &'static str| move |_: &str, _: i32| Err::<serde_json::Value, _>(why.to_string());
    for (why, by) in [
        (NOT_THE_WINDOWS_PID, "pid"),
        (PEER_UNKNOWN, "pid"),
        (NOT_THIS_USER, "user"),
        (NOT_ITS_PROGRAM, "program"),
    ] {
        assert_eq!(
            read_window("yantrik-calendar", 5, &refusing(why)),
            Reading::Refused(by)
        );
    }
    // Any other failure is the title and says nothing of a refusal.
    assert_eq!(
        read_window(
            "yantrik-calendar",
            5,
            &refusing("the app did not answer in time")
        ),
        Reading::TitleOnly
    );
    // What `describe_at` says of a pid that is not the peer's is classified.
    let path = temp_socket("refused");
    let _held = answering(&path);
    let err = describe_at(&path, 1, Instant::now() + Duration::from_secs(2), &|_| true);
    assert_eq!(refusal_of(&err.unwrap_err()), Some("pid"));
}
