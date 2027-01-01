//! Open a web page for the person: one place, so every caller is held to the same rules, and the
//! page always ends up in front of them.
//!
//! Two ways:
//! - [`open`]: an ordinary link (the Lens), in the person's own browser.
//! - [`open_apart`]: a page where a credential is made or shown (a provider's sign-up and API-key
//!   pages, from the free AI card), in a browser of its own: its own profile, and no DevTools
//!   switch at all. The desktop's Browser is driven by the browser service so the browser tools can
//!   use it, which means anything driving it could read a key off the page the moment the provider
//!   shows it (security review of #544, #545). Nothing can attach to this one.
//!
//! Either way the page comes to the front the same way: the window list is read before, and the
//! window that appears, or whose title changes (a running browser takes the page as a tab and
//! its title becomes the page's), is brought forward once the compositor has it. Read, not timed
//! (Pranab on VM 520, 1 Oct 2026: "After clicking sites are not opening up": they had opened
//! behind Settings). The opener is then waited for, so no press leaves a zombie.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::wire::dock::chat;

/// How long a page has to show up before the desktop stops looking for it: a cold browser start
/// on a small VM takes a few seconds.
const ARRIVAL: Duration = Duration::from_secs(12);
const POLL: Duration = Duration::from_millis(300);

/// Open an ordinary link in the person's browser (`xdg-open`), and bring it to the front.
///
/// Not walled (#1124, gate 5): `xdg-open` starts the default browser outside the wall, in the
/// shell's own mount namespace, with no DevTools pipe, so it sees the workshops and `yos web`
/// cannot drive it. Routing it through the Browser's launcher needs the dock to take a URL and to
/// hand it to an instance already open, which this PR does not change; a dock launch that joins
/// such a browser says so (`browser_holder::NOT_DRIVABLE`). Follow-up issue: see the PR comment.
pub fn open(url: &str) -> Result<(), String> {
    let url = normalized(url)?;
    let panel = chat::panel_at_launch();
    let before = foreign_windows();
    let child = Command::new("xdg-open")
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("the browser could not be opened: {e}"))?;
    bring_forward(before, child, panel);
    Ok(())
}

/// Open a page where a credential is made or shown, in a browser apart from the desktop's own:
/// a private profile of its own and no remote-debugging port, so the desktop's own browser
/// session cannot drive it. It comes to the front like any page.
pub fn open_apart(url: &str) -> Result<(), String> {
    let url = web_address(url)?;
    let (browser, _) = crate::wire::browser_launch::find_browser().ok_or("there is no browser on this machine")?;
    let profile = yantrik_ml::private_dir::state_dir("provider-pages")
        .map_err(|e| format!("no private profile for the browser: {e}"))?;
    let program = crate::wire::dock::find_program(browser).ok_or("there is no browser on this machine")?;
    let before = foreign_windows();
    let child = Command::new(program)
        .args(apart_args(browser, &profile, url))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("the browser could not be opened: {e}"))?;
    bring_forward(before, child, None);
    Ok(())
}

/// The browser's arguments for a page apart: its own profile, a window of its own, and no
/// remote debugging (none of the desktop's `CHROMIUM_FLAGS` debugging switches is here).
fn apart_args(browser: &str, profile: &Path, url: &str) -> Vec<String> {
    let profile = profile.display().to_string();
    if browser.contains("chrom") {
        let mut args: Vec<String> = vec![
            "--ozone-platform=wayland".into(),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            format!("--user-data-dir={profile}"),
            "--new-window".into(),
        ];
        // No calls home from the sign-in window either (#1175); the address stays last.
        yantrik_browser_ports::append_quiet(&mut args);
        args.push(url.into());
        args
    } else if browser.starts_with("firefox") {
        vec!["--no-remote".into(), "--profile".into(), profile, "--new-window".into(), url.into()]
    } else {
        vec![format!("--profile={profile}"), "--new-window".into(), url.into()]
    }
}

/// The address that is opened: the one [`web_address`] lets through, parsed as a browser parses it
/// and written back out, so what a link shows (`markdown_links` shows the host of this same parse)
/// and what opens are one reading of one string. A `\` is a `/`, userinfo and IDN are settled here.
pub(crate) fn normalized(url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(web_address(url)?).map_err(|_| "only a web address is opened".to_string())?;
    if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
        Ok(parsed.as_str().to_string())
    } else {
        Err("only a web address is opened".to_string())
    }
}

/// Only `https://` and `http://` addresses, whole: a `file:` or custom scheme handed to a browser
/// or the opener could start anything registered for it.
fn web_address(url: &str) -> Result<&str, String> {
    let url = url.trim();
    if (url.starts_with("https://") || url.starts_with("http://")) && !url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        Ok(url)
    } else {
        Err("only a web address is opened".to_string())
    }
}

/// The windows of another program, as (app id, title): not the shell's own (they declare no app
/// id) and not our apps' (`windows::is_ours`: they declare `yantrik-<program>`, and one that opens
/// or retitles while a sign-in starts is not the page).
fn foreign_windows() -> Vec<(String, String)> {
    crate::windows::refresh_compositor_windows();
    only_foreign(crate::windows::shell_windows().into_iter().map(|w| (w.wayland_app_id, w.title)))
}

fn only_foreign(windows: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    windows.into_iter().filter(|(app, _)| !app.is_empty() && !crate::windows::is_ours(app)).collect()
}

/// The Wayland app id and title of a window not in `before`: one that appeared, or one whose
/// title changed (a browser that took the page as a tab).
fn arrived(before: &[(String, String)], now: &[(String, String)]) -> Option<(String, String)> {
    let mut left: Vec<&(String, String)> = before.iter().collect();
    for w in now {
        match left.iter().position(|b| *b == w) {
            Some(i) => {
                left.swap_remove(i);
            }
            None => return Some(w.clone()),
        }
    }
    None
}

/// Wait, off the caller's thread, for the page's window, bring it forward, then reap the opener.
fn bring_forward(before: Vec<(String, String)>, mut child: std::process::Child, panel: Option<u64>) {
    let _ = std::thread::Builder::new().name("open-url".into()).spawn(move || {
        let deadline = Instant::now() + ARRIVAL;
        let mut presented = false;
        while Instant::now() < deadline {
            std::thread::sleep(POLL);
            if let Some((app, title)) = arrived(&before, &foreign_windows()) {
                presented = panel.is_some_and(|id| chat::place_external(id, &app, &title))
                    || crate::windows::present(&title);
                break;
            }
        }
        if !presented {
            tracing::info!("a page was opened, and no window for it appeared to bring forward");
        }
        // xdg-open, or a browser this started, may stay until the browser exits: waiting costs a
        // thread here, never a zombie.
        let _ = child.wait();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(app: &str, title: &str) -> (String, String) {
        (app.to_string(), title.to_string())
    }

    #[test]
    fn what_is_opened_is_the_parsed_address() {
        assert_eq!(normalized("https://evil.example\\@bank.example").unwrap(), "https://evil.example/@bank.example");
        assert!(normalized("https://").is_err());
        assert!(normalized("javascript:alert(1)").is_err());
    }

    #[test]
    fn only_a_web_address_is_handed_on() {
        for refused in ["file:///etc/passwd", "javascript:alert(1)", "ssh://host", "https://a b", "", "-https://x", "https://x\u{7}y"] {
            assert!(web_address(refused).is_err(), "{refused:?}");
        }
        assert_eq!(web_address(" https://console.groq.com/keys\n").unwrap(), "https://console.groq.com/keys");
    }

    /// The window the page arrived in: a new one, or the browser whose title became the page's.
    #[test]
    fn the_window_a_page_arrived_in_is_the_one_that_changed() {
        let before = vec![w("chromium", "Liveperf - Chromium"), w("blender", "(Unsaved) - Blender 4.3.2")];
        let tab = vec![w("chromium", "API Keys - GroqCloud - Chromium"), w("blender", "(Unsaved) - Blender 4.3.2")];
        assert_eq!(arrived(&before, &tab), Some(w("chromium", "API Keys - GroqCloud - Chromium")));
        let mut new_window = before.clone();
        new_window.push(w("chromium", "Sign up - Cloudflare - Chromium"));
        assert_eq!(arrived(&before, &new_window), Some(w("chromium", "Sign up - Cloudflare - Chromium")));
        assert_eq!(arrived(&before, &before), None, "nothing changed, nothing is brought forward");
        // Two windows of the same title: only an extra one counts as arrived.
        let two = vec![w("foot", "Terminal"), w("foot", "Terminal")];
        assert_eq!(arrived(&two[..1], &two), Some(w("foot", "Terminal")));
        assert_eq!(arrived(&two, &two), None);
    }

    /// Email retitles while it starts a provider sign-in: that is not the page's window, and the
    /// browser's is the one that comes forward.
    #[test]
    fn one_of_our_apps_retitling_is_not_the_page() {
        let before = only_foreign([w("yantrik-email", "Email"), w("chromium", "Liveperf - Chromium"), w("", "Yantrik OS")]);
        assert_eq!(before, vec![w("chromium", "Liveperf - Chromium")]);
        let now = only_foreign([
            w("yantrik-email", "Email: Sign in"),
            w("Yantrik-Notes", "Notes: Handover"),
            w("chromium", "Liveperf - Chromium"),
            w("chromium", "Sign up - Chromium"),
        ]);
        assert_eq!(arrived(&before, &now), Some(w("chromium", "Sign up - Chromium")));
        let only_ours = only_foreign([w("yantrik-email", "Email: Sign in"), w("chromium", "Liveperf - Chromium")]);
        assert_eq!(arrived(&before, &only_ours), None, "an app's retitle brings nothing forward");
    }

    /// #1175: the sign-in window's Chromium carries every quiet switch and one `--disable-features=`,
    /// the address last; the other browsers take none of them.
    #[test]
    fn a_page_apart_in_chromium_makes_no_calls_home() {
        let args = apart_args("chromium", Path::new("/p"), "https://console.groq.com/keys");
        yantrik_browser_ports::carries_quiet(&args).unwrap();
        assert_eq!(args.last().unwrap(), "https://console.groq.com/keys");
        let ff = apart_args("firefox", Path::new("/p"), "https://x.example/");
        assert!(!ff.iter().any(|a| a.starts_with("--disable")), "{ff:?}");
    }

    /// A page apart gets its own profile and never a debugging port.
    #[test]
    fn a_page_apart_has_its_own_profile_and_no_debugging_port() {
        let profile = Path::new("/home/p/.local/state/yantrik/provider-pages");
        for browser in ["chromium", "google-chrome", "firefox", "epiphany"] {
            let args = apart_args(browser, profile, "https://console.groq.com/keys");
            let joined = args.join(" ");
            assert!(joined.contains("provider-pages"), "{browser}: {joined}");
            assert!(!joined.contains("remote-debugging") && !joined.contains("9222"), "{browser}: {joined}");
            assert_eq!(args.last().unwrap(), "https://console.groq.com/keys");
        }
    }
}
