//! Loading the shell integration (#1661) into the shells the Terminal starts, and only those.
//!
//! The script (`deploy/yantrik-os/terminal-shell-integration.bash`, shipped in `share/terminal`)
//! is bash's rcfile: it reads the person's own `~/.bashrc` first and adds its marks after. A shell
//! the Terminal starts also gets `YANTRIK_TERMINAL=1`, which the script requires; a bash started
//! any other way never loads the script, and a shell that is not bash is started as before.

use std::path::{Path, PathBuf};

/// The environment variable that says "this shell is Yantrik Terminal's".
pub const ENV: &str = "YANTRIK_TERMINAL";
/// The shell's nonce for its marks; the script reads it into a shell variable and unsets it.
pub const NONCE_ENV: &str = "YANTRIK_TERMINAL_NONCE";
/// Names the script when it is not beside the program (a build tree, a test).
const OVERRIDE: &str = "YANTRIK_TERMINAL_INTEGRATION";
const NAME: &str = "terminal-shell-integration.bash";

/// Where the script is: `$YANTRIK_TERMINAL_INTEGRATION`, else `share/terminal/` of the install the
/// program runs from (`bin/..`).
pub fn script() -> Option<PathBuf> {
    let found = std::env::var_os(OVERRIDE).map(PathBuf::from).filter(|p| p.is_file());
    found.or_else(|| {
        let exe = std::env::current_exe().ok()?;
        let share = exe.parent()?.parent()?.join("share/terminal").join(NAME);
        share.is_file().then_some(share)
    })
}

/// The arguments for an interactive `shell`: `--rcfile <script> -i` for bash with the script at
/// hand, `-i` for anything else.
pub fn args(shell: &str, script: Option<&Path>) -> Vec<String> {
    let is_bash = Path::new(shell).file_name().is_some_and(|n| n == "bash");
    match script.filter(|_| is_bash) {
        Some(s) => vec!["--rcfile".into(), s.display().to_string(), "-i".into()],
        None => vec!["-i".into()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_bash_with_the_script_at_hand_gets_the_rcfile() {
        let s = Path::new("/opt/yantrik/share/terminal/terminal-shell-integration.bash");
        assert_eq!(args("/bin/bash", Some(s)), ["--rcfile", s.to_str().unwrap(), "-i"]);
        assert_eq!(args("/usr/bin/zsh", Some(s)), ["-i"]);
        assert_eq!(args("/bin/sh", Some(s)), ["-i"]);
        assert_eq!(args("/bin/bash", None), ["-i"]);
    }
}
