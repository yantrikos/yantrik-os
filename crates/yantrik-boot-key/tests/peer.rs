//! `boot-key --peer <pid>`: is the other end of standard input that process, and alive?
mod common;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::{Command, Stdio};

fn ask(stream: UnixStream, pid: i32) -> Option<i32> {
    let fd: std::os::fd::OwnedFd = stream.into();
    Command::new(env!("CARGO_BIN_EXE_boot-key"))
        .args(["--peer", &pid.to_string()])
        .stdin(Stdio::from(fd))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .code()
}

fn pair(name: &str) -> (UnixStream, UnixStream, std::path::PathBuf) {
    let path = std::env::temp_dir().join(format!("boot-key-peer-{name}-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    let client = UnixStream::connect(&path).unwrap();
    let (server, _) = listener.accept().unwrap();
    (client, server, path)
}

#[test]
fn the_process_that_connected_and_is_alive_is_0() {
    let (_client, server, path) = pair("self");
    assert_eq!(ask(server, std::process::id() as i32), Some(0));
    let _ = std::fs::remove_file(path);
}

#[test]
fn another_process_is_1() {
    let (_client, server, path) = pair("other");
    assert_eq!(ask(server, 1), Some(1));
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_process_that_is_gone_is_1() {
    let path = std::env::temp_dir().join(format!("boot-key-peer-gone-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).unwrap();
    // A process that connects and ends at once.
    let mut child = Command::new("python3").args(["-c", "import socket,sys,os; s=socket.socket(socket.AF_UNIX); s.connect(sys.argv[1]); os._exit(0)"]).arg(&path).spawn().unwrap();
    let (server, _) = listener.accept().unwrap();
    let pid = child.id() as i32;
    child.wait().unwrap();
    assert_eq!(ask(server, pid), Some(1));
    let _ = std::fs::remove_file(path);
}

#[test]
fn what_cannot_be_told_is_2() {
    // Standard input is not a connection at all.
    let status = Command::new(env!("CARGO_BIN_EXE_boot-key")).args(["--peer", "1"]).stdin(Stdio::null()).status().unwrap();
    assert_eq!(status.code(), Some(2));
    let status = Command::new(env!("CARGO_BIN_EXE_boot-key")).args(["--peer", "nope"]).stdin(Stdio::null()).status().unwrap();
    assert_eq!(status.code(), Some(2));
}
