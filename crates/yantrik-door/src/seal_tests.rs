//! The argument list: no network, none of the person's paths, only the nested socket bound.

use super::*;
use crate::manifest::Manifest;

const PERSON_HOME: &str = "/home/person";
const PERSON_RUN: &str = "/run/user/1000";

fn args() -> Vec<String> {
    let door = Door {
        id: "ab".into(),
        dir: PathBuf::from("/home/person/.local/state/yantrik/doors/ab"),
        manifest: Manifest {
            version: 1,
            id: "ab".into(),
            files: vec![],
        },
    };
    bwrap_args(
        &door,
        Path::new("/"),
        "wayland-3",
        &[(
            PathBuf::from("/opt/yantrik/bin/yantrik-text-editor"),
            "yantrik-text-editor".into(),
        )],
        None,
    )
    .unwrap()
}

fn binds(a: &[String]) -> Vec<(&str, &str, &str)> {
    a.windows(3)
        .filter(|w| w[0].ends_with("bind"))
        .map(|w| (w[0].as_str(), w[1].as_str(), w[2].as_str()))
        .collect()
}

#[test]
fn nothing_shares_the_network_or_weakens_the_sandbox() {
    let a = args();
    for flag in [
        "--unshare-all",
        "--unshare-user",
        "--disable-userns",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
    ] {
        assert!(a.iter().any(|x| x == flag), "{flag} missing");
    }
    assert!(a.windows(2).any(|w| w == ["--seccomp", "4"]));
    for banned in [
        "--share-net",
        "--unshare-all-try",
        "--dev-bind",
        "--dev-bind-try",
        "--bind-try",
        "--ro-bind-try",
        "--setenv-all",
        "--unsetenv-all",
    ] {
        assert!(!a.iter().any(|x| x == banned), "{banned} must never appear");
    }
    assert_eq!(a.last().unwrap(), "--");
}

#[test]
fn no_path_of_the_persons_is_mounted_or_named() {
    let a = args();
    for (_, host, inner) in binds(&a) {
        // Only the door's own folders, the one program, and the read-only system.
        let ok = host.starts_with("/home/person/.local/state/yantrik/doors/ab/")
            || host == "/opt/yantrik/bin/yantrik-text-editor"
            || ["/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/etc"]
                .iter()
                .any(|s| host.starts_with(s));
        assert!(ok, "{host} is mounted");
        assert!(
            host != PERSON_HOME && !host.starts_with(PERSON_RUN) && host != "/" && host != "/run",
            "{host}"
        );
        assert!(
            !inner.starts_with("/run/user") && inner != "/home/person",
            "{inner}"
        );
    }
    // The person's runtime dir and home are not even in a variable.
    for w in a.windows(3).filter(|w| w[0] == "--setenv") {
        assert!(
            !w[2].contains(PERSON_RUN) && !w[2].contains("/home/person"),
            "{w:?}"
        );
    }
}

#[test]
fn only_the_nested_socket_is_bound_in_from_the_seat() {
    let a = args();
    let from_seat: Vec<_> = binds(&a)
        .into_iter()
        .filter(|(_, h, _)| h.contains("/seat"))
        .collect();
    assert_eq!(
        from_seat,
        [(
            "--bind",
            "/home/person/.local/state/yantrik/doors/ab/seat/wayland-3",
            "/run/door/wayland-3"
        )]
    );
    // And the door's own folders are the only other writable mounts.
    let writable: Vec<_> = binds(&a)
        .into_iter()
        .filter(|(f, _, _)| *f == "--bind")
        .map(|(_, _, i)| i)
        .collect();
    assert_eq!(writable, ["/home/door", "/run/door", "/run/door/wayland-3"]);
}

#[test]
fn the_environment_names_the_door_and_no_other_display_bus_or_portal() {
    let a = args();
    let env: Vec<(&str, &str)> = a
        .windows(3)
        .filter(|w| w[0] == "--setenv")
        .map(|w| (w[1].as_str(), w[2].as_str()))
        .collect();
    let get = |k: &str| env.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    assert_eq!(get("HOME"), Some("/home/door"));
    assert_eq!(get("XDG_RUNTIME_DIR"), Some("/run/door"));
    assert_eq!(get("WAYLAND_DISPLAY"), Some("wayland-3"));
    for absent in [
        "DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_DATA_DIRS",
        "SSH_AUTH_SOCK",
        "YANTRIK_HOME",
    ] {
        assert_eq!(get(absent), None, "{absent} is set");
    }
    // State and settings are the door's, not in the person-visible work/ folder.
    assert!(get("XDG_CONFIG_HOME").unwrap().starts_with("/run/door/"));
}

#[test]
fn a_display_that_is_a_path_is_refused() {
    let door = Door {
        id: "ab".into(),
        dir: PathBuf::from("/d"),
        manifest: Manifest {
            version: 1,
            id: "ab".into(),
            files: vec![],
        },
    };
    for bad in ["", "../wayland-0", "/run/user/1000/wayland-0", ".x", "a/b"] {
        assert!(
            bwrap_args(&door, Path::new("/"), bad, &[], None).is_err(),
            "{bad:?}"
        );
    }
}
