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

/// The font directory the shipped configuration names (`<dir>` in the release script).
pub const FONT_DIR: &str = "/opt/yantrik/share/fonts";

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

/// Whether the shipped font directory and every directory above it is root-owned and closed, and
/// each font file in it is a regular file (not a link, not a directory) of the same owner that
/// group and others cannot write.
pub fn trusted_fonts(dir: &Path, owner: u32) -> Result<(), String> {
    trusted_fonts_below(dir, owner, Path::new("/"))
}

/// [`trusted_fonts`], with the directories checked up to `top` (included).
pub fn trusted_fonts_below(dir: &Path, owner: u32, top: &Path) -> Result<(), String> {
    crate::shell::check_dirs_above(dir, owner, top)?;
    crate::shell::check_entries(dir, owner)
}

/// Give fontconfig the shipped configuration, then check it matches a font. Called once, before
/// Slint starts and while there is one thread. Logs what it did; never panics.
pub fn prepare() {
    match trusted(Path::new(CONFIG_FILE), 0)
        .and_then(|()| trusted_fonts(Path::new(FONT_DIR), 0).map_err(|e| format!("fonts: {e}")))
    {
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

/// Tests read fontconfig's environment (and swap the panic hook in [`default_matches`]) under a
/// shared hold of this; the one test that changes `FONTCONFIG_FILE` holds it alone. Without it, that
/// test's `set_var` and hook swap ran beside the bubble tests' and made them fail on a runner with
/// no fonts (main's CI at `e55ee693`).
#[cfg(test)]
pub(crate) static TEST_ENV: std::sync::RwLock<()> = std::sync::RwLock::new(());

/// For tests, under a shared hold of [`TEST_ENV`]: whether this machine's default configuration
/// matches a font. Asked once, so fontconfig starts and the hook is swapped on one thread only.
#[cfg(test)]
pub(crate) fn matches_here() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HERE.get_or_init(default_matches)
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
        // Checked up to the test's own directory: /tmp above it is sticky and not ours.
        let below = crate::shell::check_owned_file_below;
        assert!(
            below(&file, me, &dir).is_ok(),
            "owned and closed passes for its owner"
        );
        assert!(
            below(&file, me + 1, &dir).is_err(),
            "not the owner's: refused"
        );
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(
            below(&file, me, &dir).is_err(),
            "writable by others: refused"
        );
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(
            below(&file, me, &dir).is_err(),
            "its directory writable by group: refused"
        );
        assert!(trusted(Path::new("relative/fonts.conf"), me).is_err());
        // A group-writable grandparent (two above the file) is refused too.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let top = dir.join("top");
        let mid = top.join("mid");
        std::fs::create_dir_all(&mid).unwrap();
        for d in [&top, &mid] {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let deep = mid.join("fonts.conf");
        std::fs::write(&deep, "<fontconfig/>").unwrap();
        std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(below(&deep, me, &dir).is_ok(), "closed all the way up");
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(
            below(&deep, me, &dir).is_err(),
            "grandparent writable by group: refused"
        );
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(crate::shell::check_dirs_above(&mid, me, &dir).is_ok());
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o757)).unwrap();
        assert!(crate::shell::check_dirs_above(&mid, me, &dir).is_err());
        std::fs::set_permissions(&top, std::fs::Permissions::from_mode(0o755)).unwrap();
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
        let _alone = TEST_ENV
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Safety: this is the only test that touches the environment, and it holds `TEST_ENV`
        // alone, so no other test reads the environment meanwhile.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &file) };
        // Returns, whatever it finds (an empty configuration matches nothing, which fontique unwraps on).
        let _ = default_matches();
        unsafe { std::env::remove_var("FONTCONFIG_FILE") };
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("yantrik-y-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    /// Each entry of the font directory is checked, not only the directory.
    #[test]
    fn each_font_file_must_be_a_closed_regular_file() {
        use std::os::unix::fs::PermissionsExt;
        let me = unsafe { libc::geteuid() };
        let dir = scratch("fonts");
        let font = dir.join("a.ttf");
        std::fs::write(&font, b"font").unwrap();
        std::fs::set_permissions(&font, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(
            trusted_fonts_below(&dir, me, &dir).is_ok(),
            "a closed file passes"
        );
        assert!(
            trusted_fonts_below(&dir, me + 1, &dir).is_err(),
            "not the owner's"
        );
        // Writable by group, or by others.
        for mode in [0o664, 0o646] {
            std::fs::set_permissions(&font, std::fs::Permissions::from_mode(mode)).unwrap();
            assert!(trusted_fonts_below(&dir, me, &dir).is_err(), "{mode:o}");
        }
        std::fs::set_permissions(&font, std::fs::Permissions::from_mode(0o644)).unwrap();
        // A link among them, to a file that is itself fine.
        let link = dir.join("b.ttf");
        std::os::unix::fs::symlink(&font, &link).unwrap();
        assert!(trusted_fonts_below(&dir, me, &dir).is_err(), "a link");
        std::fs::remove_file(&link).unwrap();
        // A directory among them.
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(trusted_fonts_below(&dir, me, &dir).is_err(), "a directory");
        std::fs::remove_dir(&sub).unwrap();
        assert!(trusted_fonts_below(&dir, me, &dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
