//! A nested labwc: a compositor whose output is one window on the person's desktop, serving a
//! Wayland display of its own that apps can draw on without touching the person's.
//!
//! Mind View and the doors both start one, and this is the one place that does it: write the
//! startup script labwc runs once it is serving, start labwc, and wait until the script has said
//! which display labwc picked. What differs between them (the size of the window, where the
//! sockets live, what the process is wrapped in, its environment) is passed in [`Start`].
//!
//! Nothing here knows about minds, apps or sandboxes. It starts the compositor and hands back the
//! child and the display's names; stopping it and deciding who may connect are the caller's.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Where the installed labwc configuration lives (`rc.xml`, the empty-window picture).
pub const INSTALLED_CONFIG: &str = "/opt/yantrik/share/labwc-mind";
const CHECKOUT_CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/labwc-mind");

/// The picture behind an empty window, in the configuration directory.
pub const EMPTY_HINT: &str = "empty.png";

/// What the rest of the window is filled with around the picture: the desktop's inactive title
/// bar colour (`config/labwc/themerc`), which is also the picture's own background.
const EMPTY_BACKGROUND: &str = "#0c0c14";

/// The labwc configuration directory: the installed one, or the checkout's in a development tree.
pub fn config_dir() -> Option<PathBuf> {
    [INSTALLED_CONFIG, CHECKOUT_CONFIG]
        .iter()
        .map(PathBuf::from)
        .find(|dir| dir.join("rc.xml").is_file())
}

/// Where the nested display's socket is, given the runtime directory it was made in.
pub fn socket_in(runtime: &Path, wayland: &str) -> PathBuf {
    runtime.join(wayland)
}

/// How to start one.
pub struct Start<'a> {
    /// Who is asking, for the messages ("Mind View", "a door").
    pub what: &'a str,
    pub labwc: PathBuf,
    pub config: PathBuf,
    /// The person's display, which the startup script cannot otherwise see (its own
    /// `WAYLAND_DISPLAY` is the nested one): a name, or an absolute path to the socket.
    pub outer: String,
    /// The directory the nested display's socket appears in (labwc's `XDG_RUNTIME_DIR`).
    pub runtime: PathBuf,
    /// Where the startup script and the file it writes go, and their names.
    pub dir: PathBuf,
    pub script_name: &'a str,
    pub seat_name: &'a str,
    /// How big the window is, in percent of the person's screen: width, then height.
    pub size_percent: (u32, u32),
    /// How long labwc has to say which display it is serving.
    pub budget: Duration,
    /// Added to labwc's environment, and removed from it.
    pub env: Vec<(String, String)>,
    pub env_remove: Vec<&'a str>,
}

/// A labwc that is serving.
pub struct Running {
    pub child: Child,
    /// `wayland-N`, relative to the runtime directory.
    pub wayland: String,
    /// Its Xwayland, `:N`, if it has one.
    pub x11: Option<String>,
}

/// Where the startup script of a start with these names is written.
pub fn script_path(dir: &Path, script_name: &str) -> PathBuf {
    dir.join(script_name)
}

/// The file the startup script writes its display into.
pub fn seat_path(dir: &Path, seat_name: &str) -> PathBuf {
    dir.join(seat_name)
}

/// The startup command: labwc runs it once it is serving, with its own `WAYLAND_DISPLAY` and
/// `DISPLAY` in the environment, the only place those names can be read from, since labwc picks
/// the first free `wayland-N` itself. Written to a file rather than passed as `sh -c '…'` because
/// labwc splits `-s` into words itself, and quoting through that is not something to get wrong.
///
/// It then does two things for how the window looks, both skipped where the tool is missing:
/// - sizes it to `size_percent` of the person's screen, by setting the nested output's mode,
///   which is what the window on their desktop follows. At wlroots' default 1280×720 it filled a
///   small screen, and read as the desktop having gone black rather than as a window on it;
/// - puts [`EMPTY_HINT`] behind the windows. A nested labwc draws nothing of its own, so an empty
///   one was a black rectangle that said nothing about what it was.
pub fn seat_script(
    seat_file: &Path,
    config: &Path,
    outer: &str,
    size_percent: (u32, u32),
) -> String {
    const SCRIPT: &str = r#"#!/bin/sh
# Written by yantrik for a nested compositor (Mind View #239, doors #1443).
# A window on the person's desktop, not all of it: a share of their screen, in logical pixels. Done
# before the seat is announced, so that what the shell opens in here finds its final size (#1347);
# bounded, so a wlr-randr that does not answer cannot hold the announcement back.
bounded() { if command -v timeout >/dev/null; then timeout 2 "$@"; else "$@"; fi; }
if command -v wlr-randr >/dev/null; then
    size=$(WAYLAND_DISPLAY='@OUTER@' bounded wlr-randr | awk -v wpct=@WPCT@ -v hpct=@HPCT@ '
        /\(.*current/ && !mode { split($1, m, "x"); mode = 1 }
        /Scale:/ && !scale { scale = $2 }
        END { if (mode) { if (scale <= 0) scale = 1; printf "%dx%d", m[1] * wpct / 100 / scale, m[2] * hpct / 100 / scale } }')
    output=$(bounded wlr-randr | awk 'NR == 1 { print $1 }')
    [ -n "$size" ] && [ -n "$output" ] && bounded wlr-randr --output "$output" --custom-mode "$size"
fi >/dev/null 2>&1
# Say which display this labwc is serving.
printf '%s\n%s\n' "$WAYLAND_DISPLAY" "${DISPLAY:-}" > '@SEAT@.tmp' && mv '@SEAT@.tmp' '@SEAT@'
# And say what it is while nothing is drawn in it.
command -v swaybg >/dev/null && swaybg -m center -c '@BG@' -i '@HINT@' >/dev/null 2>&1 &
"#;
    SCRIPT
        .replace("@SEAT@", &seat_file.display().to_string())
        .replace("@OUTER@", outer)
        .replace("@WPCT@", &size_percent.0.to_string())
        .replace("@HPCT@", &size_percent.1.to_string())
        .replace("@BG@", EMPTY_BACKGROUND)
        .replace("@HINT@", &config.join(EMPTY_HINT).display().to_string())
}

/// `value` as something that can sit between single quotes in the startup script.
fn check_quotable(what: &str, value: &str) -> Result<(), String> {
    if value.chars().any(|c| c == '\'' || c.is_control()) {
        return Err(format!(
            "{what} ({value:?}) has a quote or a control character in it, which the startup script cannot hold safely."
        ));
    }
    Ok(())
}

/// Read what the startup command wrote: the Wayland display, then the X display or nothing.
pub fn parse_seat(text: &str) -> Option<(String, Option<String>)> {
    let mut lines = text.lines().map(str::trim);
    let wayland = lines
        .next()
        .filter(|w| !w.is_empty() && !w.contains('/'))?
        .to_string();
    let x11 = lines.next().filter(|x| !x.is_empty()).map(str::to_string);
    Some((wayland, x11))
}

/// Write the script, start labwc through `wrap` (which may put it in a scope), and wait until it
/// has said which display it serves and the socket is there. On failure the child is gone.
pub fn start(
    s: &Start,
    wrap: &dyn Fn(PathBuf, Vec<String>) -> (PathBuf, Vec<String>),
) -> Result<Running, String> {
    // The startup script quotes these with `'` (L2, #1444): a quote or a control character in one
    // would end the quoting, so none is accepted.
    for (what, value) in [
        (
            "the seat file",
            seat_path(&s.dir, s.seat_name).display().to_string(),
        ),
        ("the configuration folder", s.config.display().to_string()),
        ("the outer display", s.outer.clone()),
    ] {
        check_quotable(what, &value)?;
    }
    std::fs::create_dir_all(&s.dir).map_err(|e| format!("{}: {e}", s.dir.display()))?;
    let seat_file = seat_path(&s.dir, s.seat_name);
    let _ = std::fs::remove_file(&seat_file);
    let script = script_path(&s.dir, s.script_name);
    std::fs::write(
        &script,
        seat_script(&seat_file, &s.config, &s.outer, s.size_percent),
    )
    .map_err(|e| format!("{}: {e}", script.display()))?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", script.display()))?;
    }

    let argv = vec![
        "-C".into(),
        s.config.display().to_string(),
        "-s".into(),
        script.display().to_string(),
    ];
    let (program, argv) = wrap(s.labwc.clone(), argv);
    let mut command = Command::new(program);
    command
        .args(argv)
        // A window on the person's compositor, not a session of its own on the hardware.
        .env("WLR_BACKENDS", "wayland")
        .envs(s.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null());
    for name in &s.env_remove {
        command.env_remove(name);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", s.labwc.display()))?;

    let deadline = Instant::now() + s.budget;
    loop {
        if let Some((wayland, x11)) = std::fs::read_to_string(&seat_file)
            .ok()
            .as_deref()
            .and_then(parse_seat)
        {
            if socket_in(&s.runtime, &wayland).exists() {
                return Ok(Running {
                    child,
                    wayland,
                    x11,
                });
            }
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "{}'s labwc exited as it started ({status})",
                s.what
            ));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{}'s labwc did not say which display it was serving within {}s",
                s.what,
                s.budget.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seat_is_the_display_then_the_x_display_or_nothing() {
        assert_eq!(
            parse_seat("wayland-1\n:2\n"),
            Some(("wayland-1".into(), Some(":2".into())))
        );
        assert_eq!(
            parse_seat("wayland-1\n\n"),
            Some(("wayland-1".into(), None))
        );
        assert_eq!(parse_seat(""), None);
        assert_eq!(parse_seat("\n:2\n"), None);
        // A display is a name in the runtime directory, never a path out of it.
        assert_eq!(parse_seat("../wayland-0\n"), None);
    }

    #[test]
    fn a_quote_or_a_control_character_cannot_reach_the_script() {
        assert!(check_quotable("x", "/run/user/1000/wayland-0").is_ok());
        assert!(check_quotable("x", "/home/o'brien/.local").is_err());
        assert!(check_quotable("x", "/home/a\nb").is_err());
        assert!(check_quotable("x", "wayland-0\u{7}").is_err());
    }

    #[test]
    fn the_script_names_the_size_the_outer_display_and_the_seat_file() {
        let s = seat_script(Path::new("/r/seat"), Path::new("/c"), "wayland-0", (60, 70));
        for want in [
            "wpct=60",
            "hpct=70",
            "WAYLAND_DISPLAY='wayland-0'",
            "'/r/seat.tmp'",
            "/c/empty.png",
        ] {
            assert!(s.contains(want), "{want} in {s}");
        }
        for left in ["@SEAT@", "@OUTER@", "@WPCT@", "@HPCT@", "@BG@", "@HINT@"] {
            assert!(!s.contains(left), "{left} was left in: {s}");
        }
    }
}
