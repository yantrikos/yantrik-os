//! `files_open` by whole path, for a mind in a turn the person started (#2153).
//!
//! What a mind could only be refused it may now ask the person to see: the same decision as
//! `show_to_person` (`show_turn::place`, then shell-core's `show_file`, which holds the lock,
//! Private mode, the turn the person started and the three shows of a turn), after the checks a
//! path has always had (`here_verdict`, `entry_verdict`: the home, no protected place, no link out
//! of it, no second name for the file). Anyone else, and any other turn, gets the refusal that was always given.
//!
//! Who is asked: a picture, a text, a PDF or a file of our own apps is shown with no card. A page for the
//! browser (`show_file::PAGE_TYPES`: HTML, HTM, SVG) can take the person to another address by itself and carry something out that way,
//! so `declare` grades a call that names one `sensitive` (a card in Ask, by `Action::raised_for_types`, in any argument,
//! however the file is spelled), and only such a call says that what it is given may leave the machine: a conversation that
//! has read private state is asked about it in every mode but Bypass, which writes it down.
//!
//! What such a page can reach once it is open: it is not opened as a `file:` page but served by the shell's small server
//! (`yantrik_shell_core::page_place`) on 127.0.0.1, one folder (the page's own) at a random address, with a policy that keeps
//! its own loads on that address. The browser itself then keeps it from drawing or reading `file:` addresses; pictures, styles
//! and script beside the page work, pictures from the internet do not. The page is sandboxed (`sandbox allow-scripts allow-forms`): it has no
//! origin of its own, so it cannot read a file beside it by `fetch`, has no storage, and cannot load its own data file (the act's
//! description tells the mind to put the data into the page). Only a page is served; a PDF or anything else the browser opens
//! goes by its path. Only a connection of the person's own account is answered, and none in Private mode or under the lock. A page can
//! still send the person's browser to another address by itself (`location = …`) and carry something out that way, so the card and
//! `leaves_machine` stay. A viewer of our own that keeps a page off the network altogether is #2162.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use yantrik_shell_core::apps::DesktopEntry;
use yantrik_shell_core::show_app::{gate, Situation};
use yantrik_shell_core::page_place::{self, MayServe};
use yantrik_shell_core::show_file::{decide as may_show, is_page, FileFacts, Opened, PAGE_CARD_LINE, PAGE_TYPES};

use crate::control_files_mind as mind;
use crate::control_files_open::Whole;
use crate::mime_dispatch::{classify_with, FileAction, MimeDefaults};

/// The calls of `files_open` that name a page: the one declaration the grade, the card line and the bridge read.
const PAGES: yantrik_ipc_contracts::raised_for::RaisedFor = yantrik_ipc_contracts::raised_for::RaisedFor { types: PAGE_TYPES, to: "sensitive" };

/// What `files_open` says of itself beyond its words (#2153): a call that names a page for the browser is graded `sensitive`,
/// so Ask puts a card up for it, and says that what it is given may leave the machine, so a conversation that has read private
/// state is asked about it; and the card says in one line what such a page can do. A picture, a text or a PDF is none of that.
pub(crate) fn declare(action: yantrik_app_runtime::control::Action) -> yantrik_app_runtime::control::Action {
    action.raised_for_types(PAGE_TYPES, "sensitive").explain(|args| match PAGES.applies(args) {
        true => PAGE_CARD_LINE.to_string(),
        false => "Opens in the person's own app.".to_string(),
    })
}

/// The shell's one small server, which answers nothing while Private mode is on or the lock is asked for or up.
fn the_place() -> &'static page_place::PagePlace {
    let place = page_place::shared();
    place.shut_when(std::sync::Arc::new(|| crate::private_mode::is_on() || crate::session_lock::lock_asked_or_up()));
    place
}

/// A file the shell has decided to show, and what to say of it.
pub(crate) struct Approved {
    pub action: FileAction,
    pub opened: Opened,
    /// The attached mind the show is counted for, if the caller is one.
    pub attached: Option<crate::agents::AgentId>,
}

/// What a mind may name, asked of every file of a page's folder when the browser asks for it: the same checks as the page
/// itself (`here_verdict`, `entry_verdict`), so nothing is served that a mind could not have named.
fn may_serve(home: &Path) -> MayServe {
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    std::sync::Arc::new(move |real: &Path| -> Result<(), String> {
        let (dir, name) = (real.parent().ok_or("not a file")?, real.file_name().and_then(|n| n.to_str()).ok_or("not a name")?);
        let below = dir.strip_prefix(&home).map_err(|_| "outside the person's home".to_string())?;
        let label = if below.as_os_str().is_empty() { "~".to_string() } else { format!("~/{}", below.display()) };
        mind::entry_verdict(&label, name, &home)
    })
}

/// What the file system says of the file at `whole`, or the sentence that says it is not one.
pub(crate) fn facts_of(whole: &Whole) -> Result<FileFacts, String> {
    match std::fs::metadata(&whole.full) {
        Ok(m) if m.is_file() => Ok(FileFacts { regular: true, executable: m.permissions().mode() & 0o111 != 0, linked: m.nlink() > 1 }),
        Ok(_) => Err(format!("`{}` in {} is not a file; files_open opens files", whole.name, whole.label)),
        Err(_) => Err(format!("nothing called `{}` in {}", whole.name, whole.label)),
    }
}

/// The pure half: every check, in order, for a caller already placed as a mind in the person's turn.
pub(crate) fn approve(
    whole: &Whole,
    home: &Path,
    installed: &[DesktopEntry],
    defaults: &MimeDefaults,
    situation: &Situation,
) -> Result<(FileAction, Opened), String> {
    gate(situation)?;
    mind::here_verdict(&whole.label, home)?;
    mind::entry_verdict(&whole.label, &whole.name, home)?;
    let facts = facts_of(whole)?;
    let action = classify_with(&whole.name, defaults, installed);
    let opened = may_show(&whole.name, facts, mind::handler_of(&action), situation)?;
    Ok((action, opened))
}

/// The refusal the act itself would give, before a card is put up for it: a card for a call that is refused after the
/// person says yes is a question about nothing. In the person's turn the show's own checks; anywhere else the refusal
/// `files_open` always gave, word for word.
pub(crate) fn refusal_first(
    whole: &Whole,
    home: &Path,
    installed: &[DesktopEntry],
    defaults: &MimeDefaults,
    situation: &Situation,
) -> Result<(), String> {
    match crate::show_turn::in_persons_turn(situation) {
        true => approve(whole, home, installed, defaults, situation).map(|_| ()),
        false => crate::control_files_open::check(whole, true, home, installed, defaults).map(|_| ()),
    }
}

/// [`refusal_first`] for a call of `files_open` from a mind, as the shell's card path asks it. A bare name (the Files
/// screen's own folder) and any caller but a mind are left to the act.
pub(crate) fn refused_first(ui: &crate::App, args: &serde_json::Value) -> Result<(), String> {
    if !mind::a_mind_is_calling() {
        return Ok(());
    }
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    let Some(whole) = crate::control_files_open::whole_of(args, &home)? else { return Ok(()) };
    let installed = crate::apps::Catalogue::shared().get();
    let (_, situation) = crate::show_turn::place(ui, &installed);
    refusal_first(&whole, &home, &installed, &MimeDefaults::read(), &situation)
}

/// `None` when this caller is not a mind in a turn the person started: the caller is then judged
/// by the checks `files_open` has always made. `Some` is the verdict of the show.
pub(crate) fn decide(
    ui: &crate::App,
    whole: &Whole,
    home: &Path,
    installed: &[DesktopEntry],
    defaults: &MimeDefaults,
) -> Option<Result<Approved, String>> {
    let (attached, situation) = crate::show_turn::place(ui, installed);
    if !crate::show_turn::in_persons_turn(&situation) {
        return None;
    }
    Some(approve(whole, home, installed, defaults, &situation).map(|(action, opened)| Approved { action, opened, attached }))
}

/// The one launch of a shown file: counted as a show of the turn, the receipt kept, and opened
/// as the person's own launch, on their desktop and never in Mind View. Only after `decide`. What the
/// browser opens is served by the shell's small server and opened by its address, never as a `file:` page.
pub(crate) fn launch(approved: &Approved, whole: &Whole, home: &Path) -> Result<(), String> {
    // Only a page is served; a PDF or anything else the browser opens goes by its path, as it did.
    let url = match approved.action {
        FileAction::Browser if is_page(&whole.name) => {
            let folder = whole.full.parent().ok_or_else(|| format!("{} has no folder", whole.name))?;
            Some(the_place().show(folder, &whole.name, may_serve(home))?)
        }
        _ => None,
    };
    crate::turn_source::note_shown(approved.attached.as_ref());
    tracing::info!(file = %whole.name, "{}", approved.opened.receipt);
    crate::mind_view::as_persons_launch(|| match &url {
        Some(url) => crate::wire::open_with::open_in_browser(url),
        None => crate::wire::open_with::launch(&approved.action, &whole.name, &whole.full, None),
    });
    Ok(())
}

#[cfg(test)]
#[path = "show_asks_tests.rs"]
mod asks_tests;

#[cfg(test)]
#[path = "show_place_tests.rs"]
mod place_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn whole_in(dir: &Path, name: &str) -> Whole {
        Whole { label: "~/site".into(), name: name.into(), full: dir.join(name) }
    }

    #[test]
    fn a_file_is_regular_or_it_is_told_why_not() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.html"), "x").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let ok = facts_of(&whole_in(dir.path(), "a.html")).unwrap();
        assert!(ok.regular && !ok.executable);
        assert!(facts_of(&whole_in(dir.path(), "sub")).unwrap_err().contains("is not a file"));
        assert!(facts_of(&whole_in(dir.path(), "gone.html")).unwrap_err().starts_with("nothing called"));
    }

    #[test]
    fn a_second_name_for_a_file_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.html"), "x").unwrap();
        assert!(!facts_of(&whole_in(dir.path(), "a.html")).unwrap().linked);
        std::fs::hard_link(dir.path().join("a.html"), dir.path().join("b.html")).unwrap();
        assert!(facts_of(&whole_in(dir.path(), "a.html")).unwrap().linked);
        assert!(facts_of(&whole_in(dir.path(), "b.html")).unwrap().linked);
    }

    /// A page is served and opened by its address: nothing here reads a page's text, and the browser is never handed a path.
    #[test]
    fn a_page_is_served_and_opened_by_its_address() {
        let src = include_str!("control_files_show.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(!src.contains("check_file") && !src.contains("page_reach") && !src.contains("read_to_string"));
        let launch = &src[src.find("pub(crate) fn launch(").unwrap()..];
        let launch = &launch[..launch.find("\n}\n").unwrap()];
        let served = launch.find("the_place().show(").expect("a page is served");
        let counted = launch.find("note_shown(").unwrap();
        assert!(served < counted, "a show that was refused is not counted");
        assert!(launch.contains("open_in_browser(url)"), "the browser is given the address, never a path");
    }

    fn situation(persons_turn: bool, installed: &[DesktopEntry]) -> Situation<'_> {
        use yantrik_shell_core::show_app::Caller;
        Situation { caller: Caller::AttachedMind, persons_turn, shown_this_turn: 0, locked: false, private: false, installed }
    }

    /// Outside the person's turn and for a file that is refused, the refusal comes first, so no card is asked for.
    #[test]
    fn a_call_that_would_be_refused_is_refused_before_any_card() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("site")).unwrap();
        for (name, body) in [("index.html", "x"), ("run.sh", "x"), ("a.zzz", "x")] {
            std::fs::write(home.path().join("site").join(name), body).unwrap();
        }
        let whole = |name: &str| Whole { label: "~/site".into(), name: name.into(), full: home.path().join("site").join(name) };
        let (installed, defaults) = (Vec::new(), MimeDefaults::default());
        let outside = situation(false, &installed);
        let old = crate::control_files_open::check(&whole("index.html"), true, home.path(), &installed, &defaults).unwrap_err();
        assert_eq!(refusal_first(&whole("index.html"), home.path(), &installed, &defaults, &outside).unwrap_err(), old, "the old refusal, word for word");
        let inside = situation(true, &installed);
        assert!(refusal_first(&whole("run.sh"), home.path(), &installed, &defaults, &inside).unwrap_err().contains("would run"));
        assert!(refusal_first(&whole("a.zzz"), home.path(), &installed, &defaults, &inside).is_err());
        assert!(refusal_first(&whole("missing.html"), home.path(), &installed, &defaults, &inside).is_err());
        assert!(refusal_first(&whole("index.html"), home.path(), &installed, &defaults, &inside).is_ok(), "a good page goes on to its card");
    }

    /// The card path asks before it builds a card.
    #[test]
    fn the_card_path_asks_for_the_refusal_first() {
        let src = include_str!("control_approvals.rs");
        let body = &src[src.find("fn decide_request(").unwrap()..];
        let first = body.find("control_files_show::refused_first(").expect("files_open is judged before its card");
        assert!(first < body.find("let decision = crate::taint_ask::resolve_in(").unwrap());
    }

    #[test]
    fn the_execute_bit_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.html");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(facts_of(&whole_in(dir.path(), "a.html")).unwrap().executable);
    }

    /// The launch is made only inside the person's scope and only after the decision, and the
    /// decision is the one place that asks the turn's record.
    #[test]
    fn the_launch_is_the_persons_and_follows_the_decision() {
        let src = include_str!("control_files_show.rs");
        let src = &src[..src.find("#[cfg(test)]").unwrap()];
        assert_eq!(src.matches("as_persons_launch(").count(), 1);
        assert!(src.contains("note_shown("), "the three a turn count it");
        assert!(src.find("gate(situation)?").unwrap() < src.find("mind::here_verdict(").unwrap(), "the lock and the turn come before the path");
        let decide = &src[src.find("pub(crate) fn decide(").unwrap()..];
        let decide = &decide[..decide.find("\n}\n").unwrap()];
        assert!(decide.contains("show_turn::place(") && decide.contains("in_persons_turn("));
        assert!(!decide.contains("as_persons_launch("), "deciding opens nothing");
    }

    /// `files_open` asks this first for a mind, and its refusal outside the person's turn is the old one.
    #[test]
    fn files_open_asks_here_before_the_old_refusal() {
        let src = include_str!("control_files.rs");
        let open = &src[src.find("Action::new(\"files_open\"").unwrap()..];
        let open = &open[..open.find(".action(").unwrap_or(open.len())];
        let show = open.find("files_show::decide(").expect("files_open asks the show first");
        let old = open.find("files_open::check(").expect("and the old checks remain");
        assert!(show < old);
        assert!(open.find("hold_windows(\"files_open\")").unwrap() < show, "a waiting card holds the window first");
        assert!(open.contains("files_show::launch("));
        assert!(!open.contains(".risk("), "the grade of files_open is not changed here");
    }
}
