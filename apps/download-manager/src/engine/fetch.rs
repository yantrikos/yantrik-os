//! Opening the request. A person's fetch is whatever ureq does; an agent's is held to the public
//! internet.
//!
//! An agent that names a URL asks this app, which runs as the person, to fetch it: on the
//! person's machine that reaches the model gateway, the egress doors and the companion's server on
//! the loopback, and anything on the LAN, and the body is saved where the agent can read it. So an
//! agent's fetch goes through `yantrik_public_fetch`, which refuses any address
//! `yantrik_address_place::place_of` does not call the internet, checks it in the resolver ureq
//! connects through and follows each redirect by hand (at most [`MOST_HOPS`]). A download may take
//! hours, so it has no time limit of its own, and it may be `http`, as it always could.
//!
//! The person's own add is unchanged: it follows redirects wherever they go, and may fetch from
//! the local network (a NAS, a router's firmware page) as it always could.

use yantrik_public_fetch::Options;

/// How many redirects an agent's fetch follows.
const MOST_HOPS: usize = 5;

/// What an agent's fetch is held to.
fn agent_options() -> Options {
    Options {
        timeout: None,
        redirects: MOST_HOPS,
        plain_http: true,
        // The tests' own web server is on the loopback. Only the ports they list are let through, so
        // a second server the test did not list stands for the machine's own services.
        #[cfg(test)]
        also_allow: Some(|addr| addr.ip().is_loopback() && listed::contains(addr.port())),
        #[cfg(not(test))]
        also_allow: None,
    }
}

/// An agent's URL that names a forbidden address outright, before anything is queued: the
/// literals (`127.0.0.1`, `[::1]`, `localhost`) need no lookup, so they are refused at once. A
/// name that merely resolves to one is caught when the fetch connects.
pub(crate) fn literal_refusal(url: &str) -> Option<String> {
    yantrik_public_fetch::literal_refusal(url, &agent_options())
}

/// Send the request for `url`, from byte `resume_from` if that is not zero. `Err` is a sentence
/// for the row.
pub(super) fn open(url: &str, resume_from: u64, agent: bool) -> Result<ureq::Response, String> {
    if !agent {
        return send(ureq::get(url), resume_from);
    }
    yantrik_public_fetch::open(url, &agent_options(), &[], resume_from)
}

fn send(mut request: ureq::Request, resume_from: u64) -> Result<ureq::Response, String> {
    if resume_from > 0 {
        request = request.set("Range", &format!("bytes={resume_from}-"));
    }
    match request.call() {
        Ok(response) => Ok(response),
        Err(ureq::Error::Status(code, _)) => Err(format!("server said HTTP {code}")),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod listed {
    use std::sync::Mutex;

    static PORTS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

    /// Let an agent's fetch reach this loopback port.
    pub(crate) fn allow(port: u16) {
        PORTS.lock().unwrap().push(port);
    }

    /// Take one listing of this port back. A test's server does this when it goes: the system
    /// hands a freed port to whoever binds next, and that may be a server a test did not list.
    pub(crate) fn forget(port: u16) {
        let mut ports = PORTS.lock().unwrap();
        if let Some(at) = ports.iter().position(|listed| *listed == port) {
            ports.swap_remove(at);
        }
    }

    pub(crate) fn contains(port: u16) -> bool {
        PORTS.lock().unwrap().contains(&port)
    }
}
