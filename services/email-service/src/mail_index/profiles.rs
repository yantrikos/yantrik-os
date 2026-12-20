//! Provider profiles (design 4.1, "Who vouches"): the only way a receiving server's word is
//! trusted. A table in code. Nothing in a mail, in `email.json` beyond the IMAP host, or from a
//! mind can choose or add a profile.

pub struct Profile {
    pub name: &'static str,
    pub version: u32,
    /// Exact IMAP host names, lower-case. No suffix rule.
    pub imap_hosts: &'static [&'static str],
    /// The server id is exactly one label followed by `.` and this.
    pub server_suffix: &'static str,
}

pub const PROFILES: &[Profile] = &[Profile {
    name: "hostinger",
    version: 1,
    imap_hosts: &["imap.hostinger.com"],
    server_suffix: "hostinger.io",
}];

/// The profile for the IMAP host the connection was opened to, if there is one.
pub fn for_host(imap_host: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.imap_hosts.iter().any(|h| h.eq_ignore_ascii_case(imap_host)))
}

impl Profile {
    /// `host` is one label followed by the profile's suffix, compared by labels. A trailing dot
    /// and letter case are ignored.
    pub fn matches_server(&self, host: &str) -> bool {
        let host = without_one_dot(host).to_ascii_lowercase();
        let Some(label) = host.strip_suffix(self.server_suffix).and_then(|l| l.strip_suffix('.')) else {
            return false;
        };
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }
}

/// At most one trailing dot is ignored; with two the host is not a match for anything.
pub fn without_one_dot(host: &str) -> &str {
    host.strip_suffix('.').unwrap_or(host)
}
