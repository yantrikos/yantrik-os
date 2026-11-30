//! The fonts: a fontconfig configuration the release ships, and a check that it finds something.
//!
//! fontconfig reads nothing of the person's: no `HOME`, no user configuration, no `<include>`, and
//! no file or cache directory of theirs. [`prepare`] points `FONTCONFIG_FILE` at the root-owned
//! file the release bundle carries, and only after checking it is root-owned and closed to group
//! and others (and so is its directory). fontique (under Slint) unwraps when fontconfig matches
//! nothing, so before Slint starts [`prepare`] asks it the same question, and a configuration that
//! matches nothing is dropped for fontconfig's own default; nothing here panics.

use std::path::Path;

use crate::info;

/// Where the release script (`deploy/yantrik-os/build-release.sh`) installs the configuration.
pub const CONFIG_FILE: &str = "/opt/yantrik/share/yantrik-y/fonts.conf";

/// Whether fontique, reading the configuration now in the environment, finds a default face.
/// A panic inside it (it unwraps when nothing matches) counts as "no".
pub fn default_matches() -> bool {
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let found = std::panic::catch_unwind(|| {
        let mut fonts = fontique::Collection::new(fontique::CollectionOptions {
            shared: false,
            system_fonts: true,
        });
        fonts
            .generic_families(fontique::GenericFamily::SansSerif)
            .next()
            .is_some()
            || fonts.family_names().next().is_some()
    })
    .unwrap_or(false);
    std::panic::set_hook(quiet);
    found
}

/// Whether `file` may be handed to fontconfig: root-owned, not writable by group or others, in a
/// directory that is the same. `owner` is 0 outside tests.
pub fn trusted(file: &Path, owner: u32) -> Result<(), String> {
    crate::shell::check_owned_file(file, owner)
}

/// Give fontconfig the shipped configuration, then check it matches a font. Called once, before
/// Slint starts and while there is one thread. Logs what it did; never panics.
pub fn prepare() {
    match trusted(Path::new(CONFIG_FILE), 0) {
        Ok(()) => {
            // Safety: single-threaded at this point.
            unsafe { std::env::set_var("FONTCONFIG_FILE", CONFIG_FILE) };
            if default_matches() {
                info(format_args!("fontconfig: shipped configuration in place"));
                return;
            }
            info(format_args!(
                "fontconfig: shipped configuration matches no font, using its default"
            ));
            // Safety: as above.
            unsafe { std::env::remove_var("FONTCONFIG_FILE") };
        }
        Err(why) => info(format_args!(
            "fontconfig: shipped configuration refused ({why}), using its default"
        )),
    }
    if !default_matches() {
        info(format_args!(
            "fontconfig: no default font found, starting anyway"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configuration_path_is_not_the_persons() {
        assert!(Path::new(CONFIG_FILE).starts_with("/opt/yantrik/"));
        for var in ["XDG_RUNTIME_DIR", "HOME"] {
            if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty() && v != "/") {
                assert!(!Path::new(CONFIG_FILE).starts_with(&v), "under {var}");
            }
        }
        assert!(!CONFIG_FILE.contains("/run/user") && !CONFIG_FILE.contains("/home"));
    }

    /// The text the release script writes, read from the script itself.
    fn shipped_text() -> String {
        let script = include_str!("../../../deploy/yantrik-os/build-release.sh");
        let start = script
            .find("<fontconfig>")
            .expect("the script writes a fontconfig");
        let end = script[start..].find("</fontconfig>").unwrap() + start + "</fontconfig>".len();
        script[start..end].to_string()
    }

    #[test]
    fn the_shipped_configuration_names_root_owned_places_only() {
        let t = shipped_text();
        assert!(t.contains("<dir>/usr/share/fonts</dir>"), "{t}");
        assert!(t.contains("<dir>/opt/yantrik/share/fonts</dir>"), "{t}");
        assert!(
            t.contains("<cachedir>/var/cache/fontconfig</cachedir>"),
            "{t}"
        );
        assert!(!t.contains("<include"), "{t}");
        for line in t
            .lines()
            .filter(|l| l.contains("<dir>") || l.contains("<cachedir>"))
        {
            assert!(
                !line.contains("/run/user")
                    && !line.contains("/home")
                    && !line.contains("~")
                    && !line.contains("XDG")
                    && !line.contains("$"),
                "{line}"
            );
        }
        // No cache under the runtime directory, whatever it is.
        if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| v.len() > 1) {
            let rt = rt.to_string_lossy().into_owned();
            for line in t.lines().filter(|l| l.contains("<cachedir>")) {
                assert!(!line.contains(&rt), "{line}");
            }
        }
    }

    #[test]
    fn a_file_that_is_not_root_owned_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("yantrik-y-own-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = dir.join("fonts.conf");
        std::fs::write(&file, "<fontconfig/>").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let me = unsafe { libc::geteuid() };
        assert!(
            trusted(&file, me).is_ok(),
            "owned and closed passes for its owner"
        );
        assert!(trusted(&file, me + 1).is_err(), "not the owner's: refused");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(trusted(&file, me).is_err(), "writable by others: refused");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(
            trusted(&file, me).is_err(),
            "its directory writable by group: refused"
        );
        assert!(trusted(Path::new("relative/fonts.conf"), me).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_configuration_does_not_panic() {
        let dir = std::env::temp_dir().join(format!("yantrik-y-font-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("empty.conf");
        std::fs::write(
            &file,
            "<?xml version=\"1.0\"?>\n<fontconfig>\n</fontconfig>\n",
        )
        .unwrap();
        // Safety: this is the only test that touches the environment.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &file) };
        // Returns, whatever it finds (an empty configuration matches nothing, which fontique unwraps on).
        let _ = default_matches();
        unsafe { std::env::remove_var("FONTCONFIG_FILE") };
        let _ = std::fs::remove_dir_all(&dir);
    }
}
