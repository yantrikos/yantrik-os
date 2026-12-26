//! The person's home on the installed system: every folder the installer makes there on the way to a file is the person's.
//!
//! The installer makes `~/.config/yantrik` as root (`mkdir -p` through sudo), which also makes `~/.config` as root, 0755. Every other
//! program then fails to save its settings, and xdg-user-dirs-update "did not run" (found on a fresh install, 25 Dec 2026). So the
//! folders on the way are named here, outermost first, and each is given to the person, the folder only and never what is inside
//! it. The mode is left as it was made: Debian's own `.config` is not 0700 and none is required.
//!
//! Nothing else is written to the person's home by the installer after the account is made: `.local` and `.cache` are not made by it.

use super::installer::chroot_cmd;

/// The folders that exist on the way to `under_home` (a relative path such as `.config/yantrik`), outermost first, as paths in the
/// installed system. Empty for a name or a path that is not plain: the account name is a name, and the path has no `..`, no empty
/// part and no leading slash, so nothing outside the person's home can be named.
pub(super) fn folders_on_the_way(username: &str, under_home: &str) -> Vec<String> {
    let plain = |part: &str| !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\\', '\0']);
    if !plain(username) || under_home.is_empty() || !under_home.split('/').all(plain) {
        return Vec::new();
    }
    let mut path = format!("/home/{username}");
    under_home
        .split('/')
        .map(|part| {
            path = format!("{path}/{part}");
            path.clone()
        })
        .collect()
}

/// The commands that give those folders to the person: `chown -h`, one folder each, never recursive.
pub(super) fn give_commands(username: &str, under_home: &str) -> Vec<Vec<String>> {
    folders_on_the_way(username, under_home)
        .into_iter()
        .map(|folder| vec!["chown".to_string(), "-h".to_string(), format!("{username}:{username}"), folder])
        .collect()
}

/// Give the folders on the way to the person. A folder that could not be given is said in the log; it is never the reason an install fails.
pub(super) fn give_to_person(mount_dir: &str, username: &str, under_home: &str) {
    for command in give_commands(username, under_home) {
        let args: Vec<&str> = command.iter().map(String::as_str).collect();
        if let Err(e) = chroot_cmd(mount_dir, &args) {
            tracing::warn!(error = %e, folder = ?command.last(), "installer: a folder in the person's home could not be given to them");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_on_the_way_is_named_outermost_first() {
        assert_eq!(folders_on_the_way("sam", ".config/yantrik"), ["/home/sam/.config", "/home/sam/.config/yantrik"]);
        assert_eq!(folders_on_the_way("sam", ".local/share"), ["/home/sam/.local", "/home/sam/.local/share"]);
        assert_eq!(folders_on_the_way("sam", ".cache"), ["/home/sam/.cache"]);
    }

    #[test]
    fn what_is_not_plain_names_nothing() {
        for (user, path) in [("", ".config"), ("..", ".config"), ("a/b", ".config"), ("sam", ""), ("sam", "../root"), ("sam", "/etc"), ("sam", ".config//x"), ("sam", ".config/../x"), ("sam", "./x")] {
            assert!(folders_on_the_way(user, path).is_empty(), "{user:?} {path:?}");
        }
    }

    /// The folder only: a link is not followed (`-h`) and nothing is recursive, so what is inside is never touched.
    #[test]
    fn each_folder_is_given_alone_and_never_recursively() {
        let commands = give_commands("sam", ".config/yantrik");
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0], ["chown", "-h", "sam:sam", "/home/sam/.config"]);
        assert!(commands.iter().all(|c| !c.iter().any(|a| a.starts_with("-R") || a == "-R")));
    }

    /// The installer gives the folders it made, after it made them, before the files in them are written.
    #[test]
    fn the_installer_gives_what_it_made() {
        let installer = include_str!("installer.rs");
        let configure = installer.split_once("fn configure_ai(").unwrap().1.split_once("\n}\n").unwrap().0;
        let made = configure.find("run_cmd(\"mkdir\", &[\"-p\", &settings_dir])").expect("the folder is made");
        let given = configure.find("installer_home::give_to_person(mount_dir, username, \".config/yantrik\")").expect("and given");
        assert!(made < given);
    }
}
