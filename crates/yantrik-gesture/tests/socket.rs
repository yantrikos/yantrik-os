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
    fn next(&mut self) -> Result<Option<(u64, Vec<yantrik_gesture::Hand>)>, String> {
        self.0.next()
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
    let open: yantrik_gesture::service::Opener = Box::new(move || {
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
    assert_eq!(hub.read_clients(), Some(Mode::On));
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
    assert_eq!(hub.read_clients(), None);
    let _ = std::fs::remove_dir_all(&d);
}
