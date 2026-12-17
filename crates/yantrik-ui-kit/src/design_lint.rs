//! The design-system lint: the kit and the tokens are the only way a screen is drawn.
//!
//! Yantrik OS has one theme (yantrik-design-tokens) and one component kit (this crate), and an
//! audit on 21 Oct 2026 found screens around them anyway: 124 private components, 11 of them
//! buttons, 54 raw colours and 72 pixel font sizes (Pranab: "we don't have common libraries to
//! make sure we have consistency?"). This holds every `.slint` file in the shell, the apps, Alt+Tab
//! and the kit itself to these rules:
//!
//! - `hex`: no colour literal. A colour is a theme token (`Theme.…`).
//! - `px-font`: no font size in pixels. A size is a token (`Theme.fs-…`), so it follows the type
//!   scale and the person's text size.
//! - `private-control`: no screen draws its own button, chip, pill, badge or card. The kit has
//!   those (`YButton`, …), and a screen that needs a new one adds it to the kit.
//! - `std-widgets`: no screen imports Slint's stock widgets, which bring their own look. `ListView`
//!   alone is let through, in any screen: it is the only element that makes just the rows in view, which a wall of
//!   thousands of pictures needs, and it cannot be wrapped in the kit (a component that inherits
//!   it loses that and lays every row on top of the others; seen in the renderer, 10 Dec 2026).
//! - `ink`: one ink. White is yours, a gold edge is Y's, so `Theme.presence` may be named only by
//!   the components in `INK_OWNERS`. Anything else of Y's is drawn with `YInk` or `YReceiptRow`.
//! - `raw-motion`: an `animate` block whose `duration` is a literal, or whose `easing` is anything
//!   but a `Motion.` or `Theme.` token. The kit moves on one set of motion tokens (#1618), and its
//!   count is 0; screens and apps keep today's counts and may only shrink them.
//!
//! What was there on the day this landed is listed in `design-lint-baseline.txt`, per file and
//! rule. The list may only shrink: a file over its count fails, and so does one under it, so the
//! list is kept true and every fix is kept. To rewrite the list after a fix (never to raise it):
//! `DESIGN_LINT_WRITE=1 cargo test -p yantrik-ui-kit design_lint`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::slint_source::strip;

const BASELINE: &str = "crates/yantrik-ui-kit/design-lint-baseline.txt";
/// Where `.slint` that draws the OS lives. The tokens are the one place colours and sizes are
/// written as values, so they are not scanned.
const ROOTS: &[&str] = &[
    "crates/yantrik-ui-slint/ui",
    "crates/yantrik-y/ui",
    "crates/yantrik-ui-kit/slint",
    "crates/yantrik-switcher/ui",
    "apps",
];
/// The kit itself may define controls: that is what it is for.
const KIT: &str = "crates/yantrik-ui-kit/slint/";
const CONTROL_SUFFIXES: &[&str] = &["Button", "Btn", "Chip", "Pill", "Badge", "Card"];

/// The only files that may name `Theme.presence` (Y's gold): the kit's `YInk` and `YReceiptRow`,
/// the desk's sentence, the dock's Y, the brand mark, a Mind's Terminal pane, and the hand (a window of its own, S16).
const INK_OWNERS: &[&str] = &[
    "crates/yantrik-ui-kit/slint/y_ink.slint",
    "crates/yantrik-ui-kit/slint/y_receipt_row.slint",
    // A Mind's pane in the Terminal wears the gold edge and its name (#1563): where Y is working.
    "crates/yantrik-ui-kit/slint/y_pane_frame.slint",
    "crates/yantrik-ui-slint/ui/components/one_true_line.slint",
    "crates/yantrik-ui-slint/ui/components/grounded_dock.slint",
    "crates/yantrik-ui-slint/ui/components/yantrik_mark.slint",
    "crates/yantrik-ui-slint/ui/components/hand.slint",
];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn slint_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        // The entry's own type, not its target's: a symlinked folder is not walked, so the walk
        // stays in the repository and cannot loop.
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if name != "target" && name != "node_modules" && !name.starts_with('.') {
                slint_files(&p, out);
            }
        } else if name.ends_with(".slint") {
            out.push(p);
        }
    }
}

/// Colour literals: `#` and 3, 4, 6 or 8 hex digits, not part of a longer word.
fn hex_colours(code: &str) -> usize {
    let b = code.as_bytes();
    let mut n = 0;
    for (i, &c) in b.iter().enumerate() {
        if c != b'#' {
            continue;
        }
        let digits = b[i + 1..]
            .iter()
            .take_while(|d| d.is_ascii_hexdigit())
            .count();
        let next = b.get(i + 1 + digits).copied().unwrap_or(b' ');
        if [3, 4, 6, 8].contains(&digits)
            && !(next.is_ascii_alphanumeric() || next == b'_' || next == b'-')
        {
            n += 1;
        }
    }
    n
}

/// `font-size: 13px` and the like: a literal pixel size, wherever the expression starts with one.
fn px_fonts(code: &str) -> usize {
    code.match_indices("font-size:")
        .filter(|(at, m)| {
            let rest = code[at + m.len()..].trim_start();
            let digits = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .count();
            digits > 0 && rest[digits..].starts_with("px")
        })
        .count()
}

/// `component FooButton inherits …` outside the kit.
fn private_controls(code: &str) -> usize {
    code.lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let l = l.strip_prefix("export ").unwrap_or(l);
            let rest = l.strip_prefix("component ")?;
            let name = rest.split_whitespace().next()?;
            rest.contains(" inherits ").then_some(name)
        })
        .filter(|name| CONTROL_SUFFIXES.iter().any(|s| name.ends_with(s)))
        .count()
}

/// `Theme.presence` named as a whole word (not `Theme.presence-foo`).
fn ink_uses(code: &str) -> usize {
    const NAME: &str = "Theme.presence";
    code.match_indices(NAME)
        .filter(|(at, _)| {
            let next = code.as_bytes().get(at + NAME.len()).copied().unwrap_or(b' ');
            !(next.is_ascii_alphanumeric() || next == b'_' || next == b'-')
        })
        .count()
}

/// `value` with the motion tokens taken out: `Motion.name`, `Theme.dur-name` and `Theme.ease-name`.
fn without_motion_tokens(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while !rest.is_empty() {
        let hit = ["Motion.", "Theme.dur-", "Theme.ease-"]
            .iter()
            .filter_map(|p| rest.find(p).map(|i| (i, p.len())))
            .min();
        let Some((at, plen)) = hit else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..at]);
        let after = &rest[at + plen..];
        let name = after
            .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(after.len());
        out.push(' ');
        rest = &after[name..];
    }
    out
}

/// A duration literal other than `0ms` left in `s`: digits then `ms` or `s`, as a whole word.
fn has_duration_literal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'-')) {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let num = &s[start..i];
            let unit = s[i..].chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>();
            if unit == "ms" || unit == "s" {
                if num.parse::<f64>().map_or(true, |n| n != 0.0) {
                    return true;
                }
            }
        } else {
            i += 1;
        }
    }
    false
}

/// An easing that is not a motion token: it must name `Motion.` or `Theme.ease-`, and nothing
/// else (no `ease`, `linear` or `cubic-bezier` of its own, no other `Theme.` name).
fn raw_easing(value: &str) -> bool {
    let named = value.contains("Motion.") || value.contains("Theme.ease-");
    let rest = without_motion_tokens(value);
    !named || ["ease", "linear", "cubic-bezier", "Theme."].iter().any(|w| rest.contains(w))
}

/// `animate … { duration: 90ms; easing: ease-out; }`: a block whose duration holds a literal (once
/// the motion tokens are taken out, anything but `0ms`) or whose easing is not a motion token; and a
/// `<duration>` or `<easing>` property declared with a literal, which would let a block read it.
fn raw_motion(code: &str) -> usize {
    let mut n = 0;
    for (at, _) in code.match_indices("animate") {
        let before_ok = code[..at].chars().next_back().map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '-'));
        let rest = &code[at + "animate".len()..];
        if !before_ok || !rest.starts_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let Some(open) = rest.find('{') else { continue };
        // The names between `animate` and `{` are properties, not an expression.
        if rest[..open].contains(';') {
            continue;
        }
        let Some(len) = rest[open..].find('}') else { continue };
        let body = &rest[open + 1..open + len];
        let mut raw = false;
        for field in body.split(';') {
            let Some((key, value)) = field.split_once(':') else { continue };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "duration" => {
                    if !value.contains("Motion.") && !value.contains("Theme.dur-") || has_duration_literal(&without_motion_tokens(value)) {
                        raw = true;
                    }
                }
                "easing" => raw |= raw_easing(value),
                _ => {}
            }
        }
        if raw {
            n += 1;
        }
    }
    for kind in ["<duration>", "<easing>"] {
        for (at, _) in code.match_indices(kind) {
            let decl = code[at + kind.len()..].split(';').next().unwrap_or("");
            let Some((_, value)) = decl.split_once(':') else { continue };
            if decl.contains('{') {
                continue;
            }
            let raw = if kind == "<duration>" { has_duration_literal(&without_motion_tokens(value)) } else { raw_easing(value) };
            if raw {
                n += 1;
            }
        }
    }
    n
}

/// An import from Slint's stock widget set, other than `ListView` by itself (see the module
/// notes). Read from the raw source: `strip` blanks the string.
fn std_widgets(raw: &str) -> usize {
    raw.lines()
        .filter(|l| l.trim_start().starts_with("import ") && l.contains("\"std-widgets.slint\""))
        .filter(|l| {
            let names = l.split_once('{').and_then(|(_, rest)| rest.split_once('}')).map_or("", |(names, _)| names);
            names.split(',').map(str::trim).filter(|n| !n.is_empty()).any(|n| n != "ListView")
        })
        .count()
}

/// The rules' counts for one file (`rel` is repo-relative with `/`), above zero only.
fn file_counts(rel: &str, raw: &str) -> Vec<(&'static str, usize)> {
    let code = strip(raw);
    let mut out = Vec::new();
    let mut put = |rule: &'static str, n: usize| {
        if n > 0 {
            out.push((rule, n));
        }
    };
    put("hex", hex_colours(&code));
    put("px-font", px_fonts(&code));
    put("raw-motion", raw_motion(&code));
    if !INK_OWNERS.contains(&rel) {
        put("ink", ink_uses(&code));
    }
    if !rel.starts_with(KIT) {
        put("private-control", private_controls(&code));
        put("std-widgets", std_widgets(raw));
    }
    out
}

/// What is over the baseline, and what is under it (so the list must come down).
fn compare(
    now: &BTreeMap<(String, String), usize>,
    base: &BTreeMap<(String, String), usize>,
) -> (Vec<String>, Vec<String>) {
    let mut worse = Vec::new();
    let mut better = Vec::new();
    for (k, n) in now {
        let allowed = base.get(k).copied().unwrap_or(0);
        if *n > allowed {
            worse.push(format!("{} in {}: {n} (allowed {allowed})", k.0, k.1));
        }
    }
    for (k, allowed) in base {
        let n = now.get(k).copied().unwrap_or(0);
        if n < *allowed {
            better.push(format!("{} in {}: {n} (listed {allowed})", k.0, k.1));
        }
    }
    (worse, better)
}

/// Every (rule, file) with a count above zero, files as repo-relative paths with `/`.
fn current() -> BTreeMap<(String, String), usize> {
    let root = repo();
    let mut files = Vec::new();
    for r in ROOTS {
        slint_files(&root.join(r), &mut files);
    }
    let mut out = BTreeMap::new();
    for f in files {
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        let raw = std::fs::read_to_string(&f).unwrap_or_default();
        for (rule, n) in file_counts(&rel, &raw) {
            out.insert((rule.to_string(), rel.clone()), n);
        }
    }
    out
}

fn read_baseline() -> BTreeMap<(String, String), usize> {
    let text = std::fs::read_to_string(repo().join(BASELINE)).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            let (rule, count, path) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?);
            Some(((rule.to_string(), path.to_string()), count))
        })
        .collect()
}

fn write_baseline(now: &BTreeMap<(String, String), usize>) {
    let mut text = String::from(
        "# The design-system lint's list of what was there before it (src/design_lint.rs). It may only\n\
         # shrink: fix a file, then rewrite this with DESIGN_LINT_WRITE=1 cargo test -p yantrik-ui-kit design_lint.\n\
         # rule count path\n",
    );
    for ((rule, path), n) in now {
        text.push_str(&format!("{rule} {n} {path}\n"));
    }
    std::fs::write(repo().join(BASELINE), text).expect("write the baseline");
}

#[test]
fn every_screen_is_drawn_with_the_kit_and_the_tokens() {
    let now = current();
    if std::env::var("DESIGN_LINT_WRITE").as_deref() == Ok("1") {
        let before = read_baseline();
        let raised: Vec<String> = now
            .iter()
            .filter(|(k, n)| before.get(*k).copied().unwrap_or(0) < **n)
            .map(|((rule, path), n)| {
                format!(
                    "{rule} {path}: {} -> {n}",
                    before
                        .get(&(rule.clone(), path.clone()))
                        .copied()
                        .unwrap_or(0)
                )
            })
            .collect();
        // The first list is whatever is there; after that it may only come down.
        let first = !repo().join(BASELINE).exists();
        assert!(
            first || raised.is_empty(),
            "the list may only shrink; these would raise it:\n  {}",
            raised.join("\n  ")
        );
        write_baseline(&now);
        return;
    }
    let base = read_baseline();
    let (worse, better) = compare(&now, &base);
    assert!(
        worse.is_empty(),
        "drawn around the kit and the tokens (use a Theme token, a kit component, or add one to the kit):\n  {}",
        worse.join("\n  ")
    );
    assert!(
        better.is_empty(),
        "fixed, so the list must come down to keep the fix (DESIGN_LINT_WRITE=1 cargo test -p yantrik-ui-kit design_lint):\n  {}",
        better.join("\n  ")
    );
}

#[test]
fn the_ink_rule_counts_a_new_hit_and_spares_the_owners() {
    let code = "Rectangle { background: Theme.presence; }";
    let owner = "crates/yantrik-ui-kit/slint/y_ink.slint";
    let other = "apps/notes/ui/app.slint";
    let same_name_elsewhere = "apps/notes/ui/y_ink.slint";
    let ink = |rel: &str| file_counts(rel, code).into_iter().find(|(r, _)| *r == "ink").map(|(_, n)| n);
    assert_eq!(ink(owner), None, "an owner may name the gold");
    assert_eq!(ink(other), Some(1), "any other file is counted");
    assert_eq!(ink(same_name_elsewhere), Some(1), "an owner is a path, not a file name");
    // A count above the baseline fails; equal passes; below says the list must come down.
    let key = ("ink".to_string(), other.to_string());
    let now = BTreeMap::from([(key.clone(), 1)]);
    let (worse, better) = compare(&now, &BTreeMap::new());
    assert_eq!((worse.len(), better.len()), (1, 0), "a new hit fails");
    let (worse, better) = compare(&now, &BTreeMap::from([(key.clone(), 1)]));
    assert_eq!((worse.len(), better.len()), (0, 0), "a baselined hit passes");
    let (worse, better) = compare(&BTreeMap::new(), &BTreeMap::from([(key, 1)]));
    assert_eq!((worse.len(), better.len()), (0, 1), "a fixed hit must leave the list");
}

#[test]
fn the_rules_see_what_they_are_meant_to() {
    assert_eq!(
        hex_colours("background: #0b121c; color: #fff; x: #12345678;"),
        3
    );
    assert_eq!(
        hex_colours("a: #12345; b: #abcdefg; c: Theme.bg;"),
        0,
        "not a colour"
    );
    assert_eq!(
        px_fonts("font-size: 13px; font-size: Theme.fs-body; font-size: 11px * root.scale;"),
        2
    );
    assert_eq!(px_fonts("font-size: Theme.fs-caption * 2;"), 0);
    assert_eq!(private_controls("component IconButton inherits TouchArea {\nexport component StatusChip inherits Rectangle {\ncomponent Row inherits Rectangle {"), 2);
    assert_eq!(
        ink_uses("a: Theme.presence; b: Theme.presence.with-alpha(0.2); c: Theme.presence-dim; d: Theme.presences;"),
        2
    );
    // The list that makes only the rows in view is let through by itself, and with nothing else.
    assert_eq!(std_widgets("import { ListView } from \"std-widgets.slint\";\nimport { Theme } from \"theme.slint\";"), 0);
    assert_eq!(std_widgets("import { ListView, ScrollView } from \"std-widgets.slint\";"), 1);
    assert_eq!(std_widgets("import { Button } from \"std-widgets.slint\";\nimport {ListView} from \"std-widgets.slint\";"), 1);
    assert_eq!(
        raw_motion(
            "animate background { duration: 120ms; }\nanimate x { duration: Motion.pop; easing: ease-out; }\n\
             animate y { duration: Motion.pop; easing: Motion.arrive; }\nanimate opacity { duration: Theme.dur-fast; easing: Theme.ease-standard; }\n\
             animate w { duration: d ? 0ms : Motion.pop; easing: d ? Motion.arrive : Motion.depart; }\nanimate z { duration: 1s; iteration-count: -1; }"
        ),
        3,
        "a literal duration and a bare easing count; tokens, and a zero beside a token, do not"
    );
    // The trivial rewrites: a literal beside a token, a duration property, a non-motion Theme name.
    assert_eq!(raw_motion("animate a { duration: 500ms + Motion.press * 0; }"), 1);
    assert_eq!(raw_motion("animate a { duration: 1s + Theme.dur-fast * 0; }"), 1);
    assert_eq!(raw_motion("property <duration> d: 500ms;\nanimate a { duration: root.d + Motion.pop; }"), 1);
    assert_eq!(raw_motion("animate a { duration: Motion.pop; easing: Theme.accent; }"), 1);
    assert_eq!(raw_motion("animate a { duration: Theme.bg; }"), 1);
    assert_eq!(raw_motion("animate a { duration: Motion.pop; easing: d ? ease-out : Motion.arrive; }"), 1);
    assert_eq!(raw_motion("animate a { duration: d ? 0ms : Motion.pop; easing: Theme.ease-standard; }"), 0);
    assert_eq!(raw_motion("property <duration> d: Motion.pop;"), 0);
    // Comments and strings are not markup.
    assert_eq!(hex_colours(&strip("// #ffffff\ntext: \"#ffffff\";")), 0);
}

/// `YHold` writes its wait as a number (the idle lint must read a Timer's rate); the number is the
/// ink's own, `InkTokens.hold`.
#[test]
fn y_hold_waits_the_ink_hold() {
    let read = |path: &str| std::fs::read_to_string(repo().join(path)).unwrap();
    let tokens = read("crates/yantrik-design-tokens/slint/ink_tokens.slint");
    let hold = read("crates/yantrik-ui-kit/slint/y_hold.slint");
    let wait = |src: &str, key: &str| {
        let at = src.find(key).unwrap_or_else(|| panic!("{key}"));
        src[at + key.len()..].trim_start().split(|c| c == ';').next().unwrap().trim().to_string()
    };
    assert_eq!(wait(&tokens, "out property <duration> hold:"), wait(&hold, "interval:"));
}

/// The count bar over an app's own header shows only when the kit bar is not drawn and the reveal is on,
/// and sits outside the dimmed content (a sibling after it, not a child).
#[test]
fn the_reveal_bar_shows_only_without_the_kit_bar_and_while_on() {
    let window = std::fs::read_to_string(repo().join("crates/yantrik-ui-kit/slint/app_window.slint")).unwrap();
    assert!(window.contains("if !root.show-bar && Reveal.on : YRevealBar {"), "the bar's condition");
    let content = window.find("@children").expect("the content");
    let bar = window.find("YRevealBar {").expect("the bar");
    assert!(bar > content, "drawn after the content, so over it");
    assert!(window[..bar].matches("opacity: root.dims-by-row ? 1.0 : Reveal.rest;").count() == 1, "the dim is on the content only");
    let after_content = &window[content..bar];
    assert!(after_content.lines().any(|line| line.trim() == "}"), "the content's rectangle is closed before the bar: it is not dimmed with it");
}

/// The kit moves on one set of motion tokens (#1618): its `raw-motion` count is 0, and there is no
/// baseline line for it (a kit file in the baseline would also fail the list-must-come-down test).
#[test]
fn the_kit_has_no_raw_motion() {
    let mut files = Vec::new();
    slint_files(&repo().join(KIT), &mut files);
    assert!(!files.is_empty(), "the kit's slint files");
    let raw: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let n = raw_motion(&strip(&std::fs::read_to_string(f).unwrap_or_default()));
            (n > 0).then(|| format!("{}: {n}", f.display()))
        })
        .collect();
    assert!(raw.is_empty(), "animate with a literal duration or a bare easing; use Motion.*:\n  {}", raw.join("\n  "));
}

/// Nothing at rest (rule 4): no `Timer` in the kit runs without a condition. A Timer that names no
/// `running`, or `running: true`, ticks in every window that holds it.
#[test]
fn no_kit_timer_runs_without_a_condition() {
    let mut files = Vec::new();
    slint_files(&repo().join(KIT), &mut files);
    let mut bad = Vec::new();
    for f in files {
        let code = strip(&std::fs::read_to_string(&f).unwrap_or_default());
        for (at, _) in code.match_indices("Timer") {
            let before_ok = code[..at].chars().next_back().map_or(true, |c| !(c.is_alphanumeric() || c == '_' || c == '-'));
            let after = code[at + "Timer".len()..].trim_start();
            if !before_ok || !after.starts_with('{') {
                continue;
            }
            // The Timer's own block: to the first `}` that closes it (a handler's braces nest).
            let mut depth = 0usize;
            let mut end = code.len();
            for (i, c) in code[at..].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = at + i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let body = &code[at..end];
            let gate = body
                .split_once("running:")
                .map(|(_, rest)| rest.split(';').next().unwrap_or("").trim().to_string());
            match gate.as_deref() {
                None => bad.push(f.display().to_string()),
                // A constant (`true`, `!false`, `(true)`) is no condition at all.
                Some(g) if matches!(g.replace(['(', ')', '!', ' ', '\t', '\n'], "").as_str(), "true" | "false") => {
                    bad.push(f.display().to_string())
                }
                _ => {}
            }
        }
    }
    assert!(bad.is_empty(), "a Timer in the kit with no condition on visibility or activity:\n  {}", bad.join("\n  "));
}

/// The motion gallery is a page for `slint-viewer`, in no binary: no `.slint` file and no build
/// script imports it, so no app's compile reaches it.
#[test]
fn the_motion_gallery_is_imported_by_nothing() {
    assert!(repo().join("crates/yantrik-ui-kit/slint/gallery/motion.slint").exists());
    let mut files = Vec::new();
    for r in ROOTS {
        slint_files(&repo().join(r), &mut files);
    }
    for f in files {
        let raw = std::fs::read_to_string(&f).unwrap_or_default();
        let imports = raw.lines().filter(|l| l.trim_start().starts_with("import ")).any(|l| l.contains("gallery/"));
        assert!(!imports, "{} imports the gallery", f.display());
    }
}

/// The gallery is the page a person is asked to judge, so it must compile: through the same
/// compiler front end `slint-viewer` uses (`slint-interpreter`, no window), with the include
/// paths its header gives. Chosen over a `slint-build` script because a test fails in
/// `cargo test -p yantrik-ui-kit` and costs nothing in any binary's build.
#[test]
fn the_motion_gallery_compiles() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    let root = repo();
    let mut compiler = slint_interpreter::Compiler::default();
    compiler.set_include_paths(vec![
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let mut fut = Box::pin(compiler.build_from_path(root.join("crates/yantrik-ui-kit/slint/gallery/motion.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    let result = loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            break r;
        }
    };
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .map(|d| d.to_string())
        .collect();
    assert!(errors.is_empty(), "the gallery does not compile:\n  {}", errors.join("\n  "));
    assert!(result.component("MotionGallery").is_some(), "it exports MotionGallery");
}
