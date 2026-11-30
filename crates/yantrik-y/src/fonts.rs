//! The fonts: a fontconfig configuration of ours, and a check that it finds something.
//!
//! fontconfig reads nothing of the person's: no `HOME`, no user configuration, no `<include>`.
//! It is told the system's font directory (root-owned) and the directory of the faces the OS
//! bundles, and keeps its cache in `XDG_RUNTIME_DIR`. fontique (under Slint) unwraps when
//! fontconfig matches nothing, so before Slint starts [`prepare`] asks it the same question, and a
//! configuration that matches nothing is dropped for fontconfig's own default; nothing here panics.

use std::path::{Path, PathBuf};

use crate::info;

/// The system's fonts: root-owned, never under `HOME`.
const SYSTEM_FONTS: &str = "/usr/share/fonts";

/// The configuration file's name in `XDG_RUNTIME_DIR`.
const FILE_NAME: &str = "yantrik-y-fonts.conf";

/// The configuration file, to remove at exit.
static FONT_FILE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The bundle's own faces: `share/fonts` next to the `bin` this program runs from
/// (`/opt/yantrik/share/fonts`), when it exists.
fn bundled_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.parent()?.join("share/fonts");
    dir.is_dir().then_some(dir)
}

fn escape(p: &Path) -> String {
    p.to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The configuration text: font directories and a cache under `runtime`. No `<include>`.
pub fn config_text(system: &Path, bundled: Option<&Path>, runtime: &Path) -> String {
    let mut text = String::from("<?xml version=\"1.0\"?>\n<fontconfig>\n");
    text.push_str(&format!("<dir>{}</dir>\n", escape(system)));
    if let Some(b) = bundled {
        text.push_str(&format!("<dir>{}</dir>\n", escape(b)));
    }
    text.push_str(&format!(
        "<cachedir>{}</cachedir>\n</fontconfig>\n",
        escape(&runtime.join("yantrik-y-fontcache"))
    ));
    text
}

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

/// Write `text` as a 0600 file of ours at `path` and read it back, by path, the way fontconfig will.
fn write_private(path: &Path, text: &str) -> bool {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(path);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()));
    written.is_ok() && std::fs::read_to_string(path).is_ok_and(|t| t == text)
}

/// Give fontconfig its configuration, then check it matches a font. Called once, before Slint
/// starts and while there is one thread. Logs what it did; never panics.
pub fn prepare() {
    let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        info(format_args!(
            "fontconfig: no runtime directory, its default configuration may load"
        ));
        return;
    };
    let path = runtime.join(FILE_NAME);
    let text = config_text(Path::new(SYSTEM_FONTS), bundled_dir().as_deref(), &runtime);
    if write_private(&path, &text) {
        // Safety: single-threaded at this point.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &path) };
        FONT_FILE.set(path.clone()).ok();
        if default_matches() {
            info(format_args!("fontconfig: own configuration in place"));
            return;
        }
        info(format_args!(
            "fontconfig: own configuration matches no font, using its default"
        ));
        // Safety: as above.
        unsafe { std::env::remove_var("FONTCONFIG_FILE") };
    } else {
        info(format_args!(
            "fontconfig: could not write its configuration, the default may load"
        ));
    }
    if !default_matches() {
        info(format_args!(
            "fontconfig: no default font found, starting anyway"
        ));
    }
}

/// Remove the configuration file at exit (a start that finds an old one replaces it).
pub fn drop_config() {
    if let Some(p) = FONT_FILE.get() {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_names_a_system_dir_and_a_cache_in_the_runtime_dir() {
        let t = config_text(
            Path::new("/usr/share/fonts"),
            Some(Path::new("/opt/yantrik/share/fonts")),
            Path::new("/run/user/1000"),
        );
        assert!(t.contains("<dir>/usr/share/fonts</dir>"), "{t}");
        assert!(t.contains("<dir>/opt/yantrik/share/fonts</dir>"), "{t}");
        assert!(
            t.contains("<cachedir>/run/user/1000/yantrik-y-fontcache</cachedir>"),
            "{t}"
        );
        assert!(!t.contains("<include") && !t.contains("/home") && !t.contains(".cache"));
        // Every <dir> is outside HOME.
        for line in t.lines().filter(|l| l.starts_with("<dir>")) {
            assert!(!line.contains("/home/") && !line.contains("~"), "{line}");
        }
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
