//! Whether a command line names a secret (#1661): the one place the history asks.
//!
//! The rules are three kinds, and none of them is a list of known passwords:
//!
//! 1. **The OS's own judgements**: a protected file name or place (`home_paths::title_names_a_secret`,
//!    which hides window titles from a Mind), and a word shaped like a token
//!    (`mind_desk::word_is_secret`, which hides labels from the chrome), on whole words, on the value
//!    after an `=`, and on a URL's userinfo.
//! 2. **Structure** that needs no list of names: credentials in a URL, `-u user:pass`,
//!    `-U user%pass`, an `Authorization` anywhere, a header that names a credential, a password on
//!    standard input, a key's first line, a flag or an assignment whose name says what it holds and
//!    that has a value (`--http-password=x`, `--token x`, `:_authToken=x`, `FOO_TOKEN=x`,
//!    `aws configure set aws_secret_access_key x`). A plain word is not enough (`grep -rn password
//!    src/` and `git commit -m 'fix token refresh'` are kept).
//! 3. **Tools that take a password as a bare flag**, by name, because a flag like `-p` means a port
//!    or "preserve" to everything else (`mkdir -p`, `cp -p`, `git add -p`, `docker run -p 8080:80`
//!    are kept): `mysql` and kin, `sshpass`, `docker`/`podman login`, `redis-cli -a`, `unzip -P`,
//!    `sqlcmd -P`, `ipmitool -P`, `ldapsearch -w`, `lftp -u x,y`, `nmcli … password`, `mongosh -p`, `ssh-keygen -N`, `openssl -k/-pass`, `wpa_passphrase`, `vault login`, `htpasswd -b`.
//!
//! **Accepted, in writing.** A word of 32 or more characters without a separator (or 24 with digits
//! and letters) is taken for a token, so a commit sha or a long test name is not kept. And no pattern
//! can see a secret that is just a word in an ordinary place: `export FOO=hunter2` and
//! `echo hunter2 > file` are kept if they worked. What keeps most of those out is that only a command
//! that ended with status 0 is kept at all, and that nothing typed to a running program is ever a
//! command (`shell_marks.rs`).

use yantrik_ipc_contracts::mind_desk::word_is_secret;

/// Words that, in the name of a flag or a variable, say it holds a secret.
const NAMES: [&str; 10] = ["password", "passwd", "passphrase", "token", "secret", "auth", "apikey", "api-key", "api_key", "access_key"];

pub fn names_a_secret(command: &str) -> bool {
    let words: Vec<String> = command.split_whitespace().map(bare).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    yantrik_ipc_contracts::home_paths::title_names_a_secret(command)
        || by_shape(&words)
        || by_structure(command, &words)
        || by_tool(&words)
}

fn bare(w: &str) -> String {
    w.trim_matches(|c: char| matches!(c, '"' | '\'' | '`' | '(' | ')' | ',' | ';')).to_string()
}

/// The OS's token shapes, on a word, on its value after `=`, and on the userinfo of a URL.
fn by_shape(words: &[&str]) -> bool {
    words.iter().any(|w| {
        word_is_secret(w)
            || w.split_once('=').is_some_and(|(_, v)| word_is_secret(&bare(v)))
            || userinfo(w).is_some_and(|(_, u)| word_is_secret(u) || u.split(':').any(word_is_secret))
    })
}

/// `scheme`, and the userinfo before the `@` of `scheme://user@host/…`, or of a bare `user:pass@host`.
fn userinfo(w: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = w.split_once("://").map_or(("", w), |(s, r)| (s, r));
    let authority = rest.split('/').next().unwrap_or(rest);
    let (info, _) = authority.rsplit_once('@')?;
    (!info.is_empty()).then_some((scheme, info))
}

fn names_one(w: &str) -> bool {
    let lower = w.to_ascii_lowercase().replace("author", "");
    NAMES.iter().any(|n| lower.contains(n))
}

fn by_structure(command: &str, words: &[&str]) -> bool {
    let lower = command.to_ascii_lowercase();
    if command.contains("-----BEGIN") || command.contains("<<<") || lower.contains("authorization") || lower.contains("--oauth2-bearer") {
        return true;
    }
    // A password on standard input.
    if words.contains(&"--password-stdin") || (words.contains(&"sudo") && words.contains(&"-S") && command.contains('|')) {
        return true;
    }
    if command.split('|').skip(1).any(|segment| matches!(segment.split_whitespace().next(), Some("chpasswd" | "passwd" | "smbpasswd" | "mkpasswd"))) {
        return true;
    }
    // A header that names a credential.
    let header = words.iter().any(|w| *w == "-H" || w.starts_with("--header") || (w.starts_with("-H") && !w.starts_with("--")));
    if header && ["auth", "token", "key", "secret", "cookie", "pass"].iter().any(|n| lower.contains(n)) {
        return true;
    }
    for (i, w) in words.iter().enumerate() {
        let next = words.get(i + 1).copied();
        // Credentials in a URL or a bare `user:pass@host`.
        if let Some((scheme, info)) = userinfo(w) {
            let kept_scheme = matches!(scheme, "ssh" | "sftp" | "") || scheme.starts_with("rsync");
            if info.contains(':') || !kept_scheme {
                return true;
            }
        }
        if matches!(*w, "-u" | "--user") && next.is_some_and(|v| v.contains(':')) {
            return true;
        }
        if (w.starts_with("--user=") || (w.starts_with("-u") && w.len() > 2)) && w.contains(':') && !w.contains("://") {
            return true;
        }
        if *w == "-U" && next.is_some_and(|v| v.contains('%')) {
            return true;
        }
        // A flag or an assignment whose name says it holds a secret, with a value.
        // `a=b,password=x` and `?api_key=x&y=z`: each piece of a word on `,` `&` `?` is looked at alone.
        let assigned = w.split([',', '&', '?']).any(|piece| {
            piece.split_once('=').is_some_and(|(name, value)| !value.is_empty() && (names_one(name) || assigns_a_secret_name(name)))
        });
        if assigned {
            return true;
        }
        if w.contains('=') {
            // an assignment or a flag with its value attached: judged above
        } else if w.starts_with('-') && (names_one(w) || *w == "--pass") && next.is_some_and(|v| !v.starts_with('-')) {
            return true;
        }
        // `config set NAME value`, `aws configure set aws_secret_access_key value`.
        if matches!(*w, "set" | "config:set" | "config:add") && next.is_some_and(names_one) && words.get(i + 2).is_some() {
            return true;
        }
    }
    false
}

/// A variable named like a secret: `PASS`, `PW`, `SECRET`, `TOKEN` or `KEY` in any case.
fn assigns_a_secret_name(name: &str) -> bool {
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let upper = name.to_ascii_uppercase();
    plain && ["PASS", "PW", "SECRET", "TOKEN", "KEY"].iter().any(|n| upper.contains(n))
}

/// Tools that take a password as a bare flag.
fn by_tool(words: &[&str]) -> bool {
    // The program: the first word that is not `sudo`, `env` or an assignment.
    let mut at = 0;
    while words.get(at).is_some_and(|w| matches!(*w, "sudo" | "env" | "command" | "time") || w.contains('=')) {
        at += 1;
    }
    let Some(tool) = words.get(at).map(|w| w.rsplit('/').next().unwrap_or(w)) else { return false };
    let args = &words[at + 1..];
    let takes = |flag: &str| args.iter().enumerate().any(|(i, a)| *a == flag && args.get(i + 1).is_some());
    let attached = |prefix: &str| args.iter().any(|a| a.starts_with(prefix) && a.len() > prefix.len());
    let p_is_password = match tool {
        "mysql" | "mysqldump" | "mysqladmin" | "mariadb" | "mariadb-dump" | "sshpass" | "smbpasswd" | "7z" | "mongo" | "mongosh" | "mongodump" | "mongorestore" => true,
        "docker" | "podman" => args.contains(&"login"),
        _ => false,
    };
    if p_is_password && (takes("-p") || attached("-p")) {
        return true;
    }
    match tool {
        "mysqladmin" => takes("password"),
        "htpasswd" => args.contains(&"-b") || args.contains(&"-bc") || args.contains(&"-cb"),
        "redis-cli" => takes("-a"),
        "unzip" | "zip" | "7z" | "sqlcmd" | "bcp" | "ipmitool" => takes("-P") || attached("-P"),
        "ldapsearch" | "ldapmodify" | "ldapadd" | "ldapdelete" | "ldappasswd" => takes("-w"),
        "lftp" => args.iter().enumerate().any(|(i, a)| *a == "-u" && args.get(i + 1).is_some_and(|v| v.contains(','))),
        "nmcli" => takes("password") || takes("wifi-sec.psk"),
        "rabbitmqctl" => args.iter().enumerate().any(|(i, a)| matches!(*a, "add_user" | "change_password") && args.get(i + 2).is_some()),
        "ssh-keygen" => takes("-N"),
        "openssl" => ["-k", "-pass", "-passin", "-passout"].iter().any(|f| takes(f)),
        "wpa_passphrase" => true,
        "vault" => args.first() == Some(&"login") && args.get(1).is_some_and(|v| !v.starts_with('-')),
        _ => false,
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;
