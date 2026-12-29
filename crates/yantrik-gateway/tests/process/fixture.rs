//! Test supervisor and two independently killable children. The supervisor stands
//! in for the service manager. Only its inherited socket can install a peer PID.
//! The abstract Unix address is a rendezvous, never evidence of identity.

use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use yantrik_gateway::{
    server, upstream, Accounts, Gateway, Grant, ModelInfo, Refusal, Sharing, Target, Tokens,
};
use yantrik_ml::model_caps::Reasoning;

pub const WAIT: Duration = Duration::from_secs(10);
pub const CANARY: &str = "fixture-provider-only";

pub fn token(index: u8) -> String {
    format!("{}{:064x}", yantrik_gateway::tokens::PREFIX, index)
}

pub struct Process {
    child: Child,
    control: UnixStream,
    pub port: u16,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn start(role: &str, arg: u32) -> Self {
        let (control, inherited) = UnixStream::pair().unwrap();
        control.set_read_timeout(Some(WAIT)).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .env_clear() // In particular, no inherited provider keys or proxies.
            .env("FIXTURE_ROLE", role)
            .args(["--ignored", "--exact", "fixture::child"])
            .stdin(Stdio::from(OwnedFd::from(inherited)))
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut p = Self {
            child,
            control,
            port: 0,
        };
        p.port = p.command(arg);
        p
    }

    pub fn gateway() -> Self {
        Self::start("gateway", 0)
    }

    pub fn shell(&self, provider: u16) -> Self {
        let mut shell = Self::start("shell", self.child.id());
        assert_eq!(shell.command(provider.into()), provider);
        shell
    }

    pub fn introduce(&mut self, shell: &Self) {
        assert_eq!(self.command(shell.child.id()), self.port);
    }

    pub fn revoke_pi(&mut self) {
        assert_eq!(self.command(0), self.port);
    }

    pub fn shell_address(&self) -> SocketAddr {
        address(self.child.id())
    }

    fn command(&mut self, arg: u32) -> u16 {
        self.control.write_all(&arg.to_be_bytes()).unwrap();
        let mut ack = [0; 2];
        self.control.read_exact(&mut ack).unwrap();
        u16::from_be_bytes(ack)
    }

    pub fn kill(mut self) {
        self.child.kill().unwrap();
        assert_eq!(self.child.wait().unwrap().signal(), Some(libc::SIGKILL));
    }
}

fn address(gateway: u32) -> SocketAddr {
    SocketAddr::from_abstract_name(format!("gateway-test-{gateway}")).unwrap()
}

struct Peer {
    pid: u32,
    pin: OwnedFd,
}

impl Peer {
    fn new(pid: u32) -> Self {
        // SAFETY: pidfd_open takes a positive child PID and zero flags. Success
        // returns a new descriptor that we take ownership of exactly once.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0u32) };
        assert!(fd >= 0, "pidfd_open: {}", std::io::Error::last_os_error());
        Self {
            pid,
            pin: unsafe { OwnedFd::from_raw_fd(fd as i32) },
        }
    }

    fn accepts(&self, socket: &UnixStream) -> bool {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        let mut pin = libc::pollfd {
            fd: self.pin.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: the descriptors stay alive throughout. The kernel receives
        // writable storage of the indicated size and one pollfd. Check liveness
        // last so a recycled numeric PID cannot match the old process.
        unsafe {
            libc::getsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                std::ptr::addr_of_mut!(cred).cast(),
                &mut len,
            ) == 0
                && len as usize == size_of::<libc::ucred>()
                && cred.pid as u32 == self.pid
                && cred.uid == libc::geteuid()
                && libc::poll(&mut pin, 1, 0) == 0
        }
    }
}

#[test]
#[ignore = "child entry point invoked by Process::start"]
fn child() {
    let Ok(role) = std::env::var("FIXTURE_ROLE") else {
        return;
    };
    let mut control = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned().unwrap());
    let mut arg = [0; 4];
    control.read_exact(&mut arg).unwrap();
    if role == "shell" {
        let gateway = Peer::new(u32::from_be_bytes(arg));
        let listener = UnixListener::bind_addr(&address(gateway.pid)).unwrap();
        control.write_all(&0u16.to_be_bytes()).unwrap();
        control.read_exact(&mut arg).unwrap();
        let port = u16::try_from(u32::from_be_bytes(arg)).unwrap();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let mut conn = conn.unwrap();
                if gateway.accepts(&conn) {
                    let _ = conn.write_all(&port.to_be_bytes());
                }
            }
        });
        control.write_all(&port.to_be_bytes()).unwrap();
        // The parent either kills us or closes its control socket.
        let _ = control.read(&mut arg);
        return;
    }

    assert_eq!(role, "gateway");
    let socket = server::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    let accounts = Arc::new(Shell::default());
    let gateway = gateway(accounts.clone());
    let tokens = gateway.tokens.clone();
    std::thread::spawn(move || gateway.serve(socket));
    control.write_all(&port.to_be_bytes()).unwrap();
    while control.read_exact(&mut arg).is_ok() {
        match u32::from_be_bytes(arg) {
            0 => assert!(tokens.revoke("pi").unwrap()),
            pid => *accounts.0.lock().unwrap() = Some(Peer::new(pid)),
        }
        control.write_all(&port.to_be_bytes()).unwrap();
    }
}

fn gateway(accounts: Arc<Shell>) -> Arc<Gateway> {
    let tokens = Tokens::in_memory();
    for (index, harness) in [(1, "pi"), (2, "hermes"), (3, "mind")] {
        tokens
            .register(
                &token(index),
                Grant {
                    harness: harness.into(),
                    private_context: true,
                },
            )
            .unwrap();
    }
    Arc::new(Gateway {
        tokens: Arc::new(tokens),
        accounts,
        upstream: Arc::new(upstream::Http::default()),
        log: Arc::new(yantrik_gateway::log::CallLog::in_memory()),
        template_refused: Default::default(),
        params_refused: Default::default(),
        health: Default::default(),
        holds: Default::default(),
        ahead: Default::default(),
    })
}

/// A minimal policy double. No real store, service, session or credentials.
/// Each target lookup needs a fresh answer from the pinned shell process.
#[derive(Default)]
struct Shell(Mutex<Option<Peer>>);

impl Shell {
    fn provider(&self) -> Option<u16> {
        let mut socket = UnixStream::connect_addr(&address(std::process::id())).ok()?;
        socket.set_read_timeout(Some(WAIT)).ok()?;
        if !self.0.lock().unwrap().as_ref()?.accepts(&socket) {
            return None;
        }
        let mut port = [0; 2];
        socket.read_exact(&mut port).ok()?;
        Some(u16::from_be_bytes(port))
    }
}

impl Accounts for Shell {
    fn models(&self) -> Vec<ModelInfo> {
        Vec::new()
    }
    fn private_mode(&self) -> bool {
        false
    }

    fn picked_model(&self, harness: &str) -> Result<String, Refusal> {
        Ok(format!("fixture/{harness}-pick"))
    }

    fn target(&self, account: &str, model: &str) -> Result<Target, Refusal> {
        let port = self
            .provider()
            .ok_or_else(|| Refusal::new(503, "no_shell", "No live shell."))?;
        Ok(Target { way: Default::default(),
            account: account.into(),
            model: model.into(),
            base_url: format!("http://127.0.0.1:{port}/v1"),
            key: Some(CANARY.into()),
            reasoning: Reasoning::None,
            efforts: Vec::new(),
            local: false,
            forwards: false,
            unasked: false,
            sharing: if account == "closed" {
                Sharing::Off
            } else {
                Sharing::Share
            },
            provider: "fixture".into(),
            tight: false,
        })
    }
}
