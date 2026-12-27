//! `git_clone`'s command and the check of the address it is given. A clone makes git's own
//! connection, so the address is looked at here, before git is started, and git is told to take
//! the one protocol that address uses and no redirect.

/// Build the `git clone` command for a clone the model asked for.
///
/// A repository can carry symlinks pointing anywhere the person can write (e.g.
/// `~/.config/autostart/x.desktop`), and any later writer that follows links under the clone
/// would be steered through them past the home_paths rule (#664). `core.symlinks=false` makes
/// git materialise each link as a small plain file holding the target text instead, closing the
/// planting at its source; the `clone --config` form also writes it into the new repo's
/// `.git/config`, so later checkouts/pulls in that repo stay link-free too.
///
/// Git is told to take no redirect and no protocol but `protocol` (`https`, `ssh`): it makes its own
/// connection, so the address that was checked ([`clone_refusal`]) must not lead anywhere else
/// by a redirect or a `ext::`-like transport.
pub(super) fn clone_command(url: &str, dest: &str, shallow: bool, protocol: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["-c", "protocol.allow=never", "-c", &format!("protocol.{protocol}.allow=always"), "-c", "http.followRedirects=false"]); // fixed-program: git
    cmd.arg("clone").arg("--config").arg("core.symlinks=false");
    if shallow {
        cmd.args(["--depth", "1"]);
    }
    cmd.arg("--").arg(url).arg(dest);
    cmd
}

/// Why `url` is not a repository on the internet to clone, and otherwise the protocol git is let use
/// for it. `https://` and `git@` are accepted by their beginning only; the host is then looked at as
/// a fetched address is: no user name or password, and every address it resolves to is the internet.
pub(super) fn clone_refusal(url: &str) -> Result<&'static str, String> {
    let options = yantrik_public_fetch::Options::new(std::time::Duration::from_secs(10), 0);
    if url.starts_with("https://") {
        return yantrik_public_fetch::check_host(url, &options).map(|()| "https");
    }
    let host = url.strip_prefix("git@").and_then(|rest| rest.split_once(':')).map(|(host, _)| host);
    match host {
        Some(host) if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) && !host.starts_with(['-', '.']) => {
            yantrik_public_fetch::check_host(&format!("https://{host}/"), &options).map(|()| "ssh")
        }
        _ => Err("URL must be https://host/… or git@host:path, with a host on the internet".to_string()),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_takes_a_host_on_the_internet_and_git_is_told_not_to_follow_a_redirect() {
        for url in [
            "https://127.0.0.1/r.git", "https://localhost/r.git", "https://[::1]/r.git", "https://10.0.0.5/r.git",
            "https://169.254.169.254/r.git", "https://user:pw@example.com/r.git", "https://example.com@127.0.0.1/r.git",
            "git@127.0.0.1:o/r.git", "git@localhost:o/r.git", "git@192.168.1.10:o/r.git", "git@-oProxyCommand=x:o/r", "git@host",
            "git@:o/r", "git@a b:o/r", "git@example.com/x:o/r", "ext::sh -c x", "git@[::1]:o/r",
        ] {
            let refused = clone_refusal(url).unwrap_err();
            assert!(!refused.contains("pw"), "{url}: {refused}");
        }
        let cmd = clone_command("https://example.com/r.git", "/tmp/x", false, "https");
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        for expected in ["protocol.allow=never", "protocol.https.allow=always", "http.followRedirects=false", "core.symlinks=false"] {
            assert!(args.iter().any(|a| a == expected), "{expected} in {args:?}");
        }
        let at = |name: &str| args.iter().position(|a| a == name).unwrap();
        assert!(at("protocol.allow=never") < at("clone"), "the config goes before the subcommand: {args:?}");
    }
}
