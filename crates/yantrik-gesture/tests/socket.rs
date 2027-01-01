//! The socket: private to the person, and never carrying a frame or a landmark.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use yantrik_gesture::service::{LandmarkSource, Mode, Service};
use yantrik_gesture::socket::{peer_allowed, Hub};
use yantrik_gesture::stream::Replay;
use yantrik_gesture::{synth, Config};

fn private_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("yg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_socket_and_its_directory_are_the_persons_alone() {
    let d = private_dir("modes");
    let path = d.join("yantrik").join("gesture.sock");
    let _hub = Hub::bind(&path).unwrap();
    let dir_mode = std::fs::metadata(path.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let sock_mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(sock_mode, 0o600);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn only_the_same_user_is_let_in() {
    assert!(peer_allowed(1000, 1000));
    assert!(!peer_allowed(0, 1000));
    assert!(!peer_allowed(1001, 1000));
}

#[test]
fn another_user_cannot_connect() {
    // Needs root to become someone else; elsewhere the mode and peer checks above carry the claim.
    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("skipped: not root, cannot become another user");
        return;
    }
    let d = private_dir("other");
    let path = d.join("yantrik").join("gesture.sock");
    let _hub = Hub::bind(&path).unwrap();
    // Let "nobody" reach the directory it sits in, so the socket's own mode is what is tested.
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: the child only calls async-signal-safe libc functions and _exit.
    unsafe {
        let pid = libc::fork();
        if pid == 0 {
            let ok = libc::setgid(65534) == 0 && libc::setuid(65534) == 0;
            let refused = ok && UnixStream::connect(&path).is_err();
            libc::_exit(if refused { 0 } else { 1 });
        }
        let mut st = 0;
        libc::waitpid(pid, &mut st, 0);
        assert!(
            libc::WIFEXITED(st) && libc::WEXITSTATUS(st) == 0,
            "another user connected, or could not be tried"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A source that carries landmarks with a recognisable value in them, to see whether any of it
/// could reach a client.
struct Marked(Replay);
impl LandmarkSource for Marked {
    fn next(
        &mut self,
        c: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<(u64, Vec<yantrik_gesture::Hand>)>, String> {
        self.0.next(c)
    }
}

#[test]
fn the_wire_carries_gestures_and_nothing_else() {
    let d = private_dir("wire");
    let path = d.join("yantrik").join("gesture.sock");
    let hub = Arc::new(Hub::bind(&path).unwrap());
    let mut all = Vec::new();
    // One recording after another, on one clock, with a pause between.
    let mut offset = 0;
    for (_, steps, _) in synth::recorded_set() {
        let end = steps.last().unwrap().t;
        all.extend(steps.into_iter().map(|mut s| {
            s.t += offset;
            s
        }));
        offset += end + 2000;
    }
    let steps = all.clone();
    let open: yantrik_gesture::service::Opener = Box::new(move |_| {
        Ok(Box::new(Marked(Replay::new(steps.clone()))) as Box<dyn LandmarkSource>)
    });
    let mut svc = Service::new(open, hub.clone(), Config::default());

    let mut client = UnixStream::connect(&path).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert!(hub.accept());
    client.write_all(b"{\"mode\":\"on\"}\n").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(hub.read_control().mode, Some(Mode::On));
    svc.set_mode(Mode::On);
    // The recording runs out by itself.
    svc.finish();
    drop(svc);
    drop(hub);

    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).unwrap();
    assert!(
        !bytes.is_empty(),
        "the recorded set must have produced gestures"
    );
    let text = String::from_utf8(bytes.clone()).expect("the wire is text");
    let mut kinds = std::collections::BTreeSet::new();
    for line in text.lines() {
        let v: serde_json::Value = serde_json::from_str(line).expect("a line is JSON");
        let obj = v.as_object().expect("a line is an object");
        if let Some(c) = obj.get("camera") {
            // The camera's lifetime: a state and, on failure, a reason from a fixed list.
            assert!(["opening", "open", "failed", "closed"].contains(&c.as_str().unwrap()));
            assert!(obj.keys().all(|k| k == "camera" || k == "why"));
            continue;
        }
        for (k, val) in obj {
            assert!(
                ["g", "x", "y", "p", "t"].contains(&k.as_str()),
                "unexpected key {k}"
            );
            assert!(
                !val.is_array() && !val.is_object(),
                "a {k} that is not a plain value"
            );
        }
        kinds.insert(obj["g"].as_str().unwrap().to_string());
    }
    // Every gesture of the first set came through, and no line is long enough to hold a hand.
    for k in [
        "point",
        "pinch",
        "pinch_drag",
        "palm_hold",
        "swipe_left",
        "swipe_right",
        "swipe_down",
        "spread",
    ] {
        assert!(kinds.contains(k), "no {k} on the wire: {kinds:?}");
    }
    assert!(
        text.lines().all(|l| l.len() < 100),
        "a line too long to be only a gesture"
    );
    // The shape of the example in the brief.
    assert!(text
        .lines()
        .any(|l| l.starts_with("{\"g\":\"pinch\",\"x\":")
            && l.contains("\"y\":")
            && l.contains("\"t\":")));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn what_a_client_sends_cannot_turn_the_camera_on_but_a_mode_line() {
    let d = private_dir("junk");
    let path = d.join("yantrik").join("gesture.sock");
    let hub = Hub::bind(&path).unwrap();
    let mut c = UnixStream::connect(&path).unwrap();
    assert!(hub.accept());
    c.write_all(b"{\"mode\":\"maybe\"}\nnot json\n{\"g\":\"pinch\"}\n")
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(hub.read_control().mode, None);
    let _ = std::fs::remove_dir_all(&d);
}

// ---- the control channel is the shell's alone (#1784 review, 1) ----

use yantrik_gesture::socket::Heard;
use yantrik_gesture::Hand;

fn bound(tag: &str) -> (PathBuf, Hub, PathBuf) {
    let d = private_dir(tag);
    let path = d.join("yantrik").join("gesture.sock");
    (path.clone(), Hub::bind(&path).unwrap(), d)
}

fn settle() {
    std::thread::sleep(Duration::from_millis(50));
}

#[test]
fn a_second_client_cannot_start_capture_or_keep_it_alive() {
    let (path, hub, d) = bound("second");
    let mut shell = UnixStream::connect(&path).unwrap();
    assert!(hub.accept(), "the first connection is the control channel");
    let mut other = UnixStream::connect(&path).unwrap();
    assert!(
        !hub.accept(),
        "a second client is not let in while the channel is held"
    );
    // It is closed at once, and whatever it writes asks for nothing.
    let _ = other.write_all(b"{\"mode\":\"on\"}\n");
    settle();
    assert_eq!(
        hub.read_control(),
        Heard::default(),
        "a second client's line was heard"
    );
    let mut b = [0u8; 1];
    other
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(
        matches!(other.read(&mut b), Ok(0) | Err(_)),
        "the second client was kept"
    );

    // The shell turns it on; the second client existing changes nothing about who holds it.
    shell.write_all(b"{\"mode\":\"on\"}\n").unwrap();
    settle();
    assert_eq!(hub.read_control().mode, Some(Mode::On));
    // The shell goes away: that is off, even though another client is connected.
    let _keep = UnixStream::connect(&path).unwrap();
    drop(shell);
    settle();
    let heard = hub.read_control();
    assert!(heard.lost);
    assert_eq!(heard.mode, Some(Mode::Off));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn nothing_is_on_until_the_shell_says_so() {
    let (path, hub, d) = bound("quiet");
    let _shell = UnixStream::connect(&path).unwrap();
    assert!(hub.accept());
    settle();
    assert_eq!(
        hub.read_control(),
        Heard::default(),
        "connecting is not turning on"
    );
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_inherited_channel_has_no_path_and_its_loss_is_off() {
    let (mine, theirs) = UnixStream::pair().unwrap();
    let hub = Hub::from_control(mine);
    assert!(hub.is_inherited());
    assert!(hub.path().is_none() && hub.listener_fd().is_none());
    assert!(!hub.accept(), "nothing listens");
    drop(theirs);
    settle();
    let heard = hub.read_control();
    assert!(heard.lost && heard.mode == Some(Mode::Off));
    assert!(!hub.has_control());
}

#[test]
fn a_failed_write_ends_the_session_and_closes_the_camera() {
    // The shell end is closed: the first write fails; the worker must stop and release the camera.
    let (mine, theirs) = UnixStream::pair().unwrap();
    let hub = Arc::new(Hub::from_control(mine));
    drop(theirs);
    let (_, steps, _) = synth::recorded_set().into_iter().next().unwrap();
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c2 = closed.clone();
    struct Held(Replay, Arc<std::sync::atomic::AtomicBool>);
    impl LandmarkSource for Held {
        fn next(
            &mut self,
            c: &std::sync::atomic::AtomicBool,
        ) -> Result<Option<(u64, Vec<Hand>)>, String> {
            std::thread::sleep(Duration::from_millis(2));
            self.0.next(c)
        }
    }
    impl Drop for Held {
        fn drop(&mut self) {
            self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let open: yantrik_gesture::service::Opener = Box::new(move |_| {
        Ok(Box::new(Held(Replay::new(steps.clone()), c2.clone())) as Box<dyn LandmarkSource>)
    });
    let mut svc = Service::new(open, hub.clone(), Config::default());
    svc.set_mode(Mode::On);
    svc.finish();
    assert!(closed.load(std::sync::atomic::Ordering::SeqCst));
}
