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

/// A repository address that was checked: what git is given, and the one protocol it may use for it.
#[derive(Debug)]
pub(super) struct Clone {
    pub protocol: &'static str,
    pub address: String,
    /// The host in it, as it was parsed.
    pub host: String,
}

/// Why `url` is not a repository on the internet to clone, and otherwise the protocol git is let use
/// for it. `https://` and `git@` are accepted by their beginning only; the host is then looked at as
/// a fetched address is: no user name or password, and every address it resolves to is the internet.
pub(super) fn clone_refusal(url: &str) -> Result<Clone, String> {
    let clone = clone_shape(url)?;
    let options = yantrik_public_fetch::Options::new(std::time::Duration::from_secs(10), 0);
    let checked = match clone.protocol {
        "https" => clone.address.clone(),
        _ => format!("https://{}/", clone.host),
    };
    yantrik_public_fetch::check_host(&checked, &options).map(|()| clone)
}

/// The address as a clone takes it, before any lookup. Git is never given the text the model wrote:
/// an `https` address is parsed as every fetch parses one and handed on as parsed (no query, no
/// fragment), so the host that is looked at is the host git connects to.
fn clone_shape(url: &str) -> Result<Clone, String> {
    if let Some(why) = yantrik_public_fetch::ambiguity(url) {
        return Err(why);
    }
    // White space around it is all that may be left now, and `git@` is handed on as text.
    let url = url.trim();
    if url.starts_with("https://") {
        let mut parsed = yantrik_public_fetch::parse(url, &yantrik_public_fetch::Options::new(std::time::Duration::from_secs(10), 0))?;
        parsed.set_query(None);
        parsed.set_fragment(None);
        let host = parsed.host_str().unwrap_or_default().to_string();
        return Ok(Clone { protocol: "https", address: parsed.into(), host });
    }
    let host = url.strip_prefix("git@").and_then(|rest| rest.split_once(':')).map(|(host, _)| host);
    match host {
        Some(host) if !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')) && !host.starts_with(['-', '.']) => {
            Ok(Clone { protocol: "ssh", address: url.to_string(), host: host.to_string() })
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

    /// The host git would connect to for `address`, read as git (curl) reads it: after `://`, up to the
    /// first `/`, `\`, `?` or `#`, and after the last `@` before that.
    fn host_git_connects_to(address: &str) -> String {
        let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
        let end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
        host.rsplit_once(':').filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit())).map_or(host, |(host, _)| host).to_string()
    }

    #[test]
    fn git_is_given_the_address_that_was_checked_and_never_the_text_the_model_wrote() {
        // `\` ends the host for a browser and for the url crate, and not for a reader that looks for `/`.
        for url in [
            "https://example.com\\@127.0.0.1:7443/r.git", "https://example.com%5c@127.0.0.1/r.git", "https://example.com%5C@127.0.0.1/r.git",
            "https://example.com\t@127.0.0.1/r.git", "https://example.com\n@127.0.0.1/r.git", "https://example.com @127.0.0.1/r.git",
            "https://exa\u{7}mple.com/r.git", "https://example.com/\u{200b}r.git\u{0}",
            "git@example.com:o/r.git\n--upload-pack=x", "git@example.com:o\\r", "git@example.com:o r",
        ] {
            let refused = clone_shape(url);
            assert!(refused.is_err(), "{url:?} was taken: {refused:?}");
        }
        // These parse to an ordinary host and a path or a fragment; what git gets is the parsed form.
        for (url, host) in [
            ("https://example.com#@127.0.0.1/r.git", "example.com"),
            ("https://example.com?@127.0.0.1/r.git", "example.com"),
            ("https://example.com/r.git#@127.0.0.1/", "example.com"),
            ("https:///example.com/r.git", "example.com"),
            ("https://EXAMPLE.com:443/r.git", "example.com"),
        ] {
            let clone = clone_shape(url).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert_eq!(host_git_connects_to(&clone.address), host, "{url}: git was given {}", clone.address);
            assert!(!clone.address.contains(['#', '?', '\\', ' ']), "{url}: {}", clone.address);
        }
        for (url, given) in [(" https://example.com/r.git\n", "https://example.com/r.git"), ("git@example.com:o/r.git\n", "git@example.com:o/r.git")] {
            assert_eq!(clone_shape(url).unwrap().address, given, "{url:?}");
        }
        for url in ["https://", "https:///", "https://:443/r.git", "https://user@example.com/r.git", "https://user:pw@example.com/r.git", "git@:o/r"] {
            assert!(clone_shape(url).is_err(), "{url:?}");
        }
        let clone = clone_shape("https://example.com/o/r.git").unwrap();
        assert_eq!((clone.protocol, clone.address.as_str()), ("https", "https://example.com/o/r.git"));
    }
}
