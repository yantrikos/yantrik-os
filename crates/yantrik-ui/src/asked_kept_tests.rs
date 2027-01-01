use tempfile::TempDir;
use yantrik_talk::Origin::{self, *};

use super::*;

struct Desk(TempDir);

impl Desk {
    fn new() -> Desk {
        Desk(tempfile::tempdir().unwrap())
    }

    fn path(&self) -> PathBuf {
        self.0.path().join("asked.json")
    }

    /// The shell starts.
    fn open(&self) -> Kept {
        Kept::at(self.path(), |uid| uid == 7)
    }
}

fn agent(n: usize) -> AgentId {
    AgentId::new("asked-kept", &format!("c-{n:06x}"))
}

fn tokens(list: &[(&str, Origin)]) -> Vec<(String, Origin)> {
    list.iter().map(|(token, origin)| (token.to_string(), *origin)).collect()
}

#[test]
fn the_strict_ones_are_kept_over_a_restart_and_the_others_are_as_a_programs() {
    let desk = Desk::new();
    let kept = desk.open();
    kept.keep(&agent(1), &tokens(&[("phone-token", Phone), ("heard-token", Heard), ("typed-token", Pressed)])).unwrap();
    for kept in [kept, desk.open()] {
        let of = |token: &str| kept.kept(&agent(1), token);
        assert_eq!((of("phone-token"), of("heard-token"), of("typed-token"), of("another")), (Phone, Heard, Program, Program));
        assert!(kept.mind_account(7) && !kept.mind_account(1000));
    }
}

/// After a restart the host knows one token of an agent. What it keeps of that one takes nothing away
/// of the others, which a harness can still show after the next.
#[test]
fn what_was_kept_before_a_restart_is_kept_after_it() {
    let desk = Desk::new();
    desk.open().keep(&agent(1), &tokens(&[("heard-token", Heard), ("typed-token", Heard)])).unwrap();
    desk.open().keep(&agent(1), &tokens(&[("new", Pressed), ("typed-token", Phone)])).unwrap();
    let kept = desk.open();
    let of = |token: &str| kept.kept(&agent(1), token);
    assert_eq!((of("heard-token"), of("typed-token"), of("new")), (Heard, Phone, Program));
}

#[test]
fn the_file_has_no_token_and_is_the_persons_alone() {
    let desk = Desk::new();
    desk.open().keep(&agent(1), &tokens(&[("0123456789abcdef", Heard)])).unwrap();
    let text = std::fs::read_to_string(desk.path()).unwrap();
    assert!(!text.contains("0123456789abcdef") && text.contains(&token_digest("0123456789abcdef")), "{text}");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(desk.path()).unwrap().permissions()) & 0o777, 0o600);
    assert_eq!(std::fs::read_dir(desk.0.path()).unwrap().count(), 1, "nothing half written is left");
}

#[test]
fn nothing_is_written_for_who_only_types() {
    let desk = Desk::new();
    let kept = desk.open();
    kept.keep(&agent(1), &tokens(&[("b", Program), ("a", Pressed)])).unwrap();
    kept.ended(&agent(1));
    kept.keep_recipe("mind:main", Pressed).unwrap();
    assert!(!desk.path().exists());
}

/// A file that is there and does not read says nothing of any token, and what came back in that run is
/// still heard after the next start, when the file is whole again.
#[test]
fn a_file_that_cannot_be_read_makes_every_token_that_comes_back_heard() {
    for broken in ["", "{", "[]", "{\"agents\":[{\"agent\":3}]}"] {
        let desk = Desk::new();
        std::fs::write(desk.path(), broken).unwrap();
        let kept = desk.open();
        assert_eq!(kept.kept(&agent(1), "came-back"), Heard, "{broken:?}");
        assert_eq!(kept.of_recipes("mind:main"), Heard);
        let next = desk.open();
        assert_eq!(next.kept(&agent(1), "came-back"), Heard);
        assert_eq!(next.kept(&agent(2), "another"), Program);
    }
    let desk = Desk::new();
    std::fs::create_dir(desk.path()).unwrap();
    assert_eq!(desk.open().kept(&agent(1), "came-back"), Heard, "a folder in its place");
}

#[test]
fn a_word_it_does_not_know_is_the_strict_one() {
    let desk = Desk::new();
    let kept = desk.open();
    kept.keep(&agent(1), &tokens(&[("a", Heard)])).unwrap();
    std::fs::write(desk.path(), std::fs::read_to_string(desk.path()).unwrap().replace("heard", "shouted")).unwrap();
    assert_eq!(desk.open().kept(&agent(1), "a"), Heard);
}

/// No room: a strict token that is not in the file is refused, and what only forgets goes on.
#[test]
fn a_token_that_cannot_be_kept_is_refused() {
    let desk = Desk::new();
    let kept = desk.open();
    kept.keep(&agent(1), &tokens(&[("old", Heard)])).unwrap();
    // The folder the half-written file goes into is no folder any more.
    std::fs::remove_dir_all(desk.0.path()).unwrap();
    std::fs::write(desk.0.path(), b"in the way").unwrap();
    assert!(kept.keep(&agent(1), &tokens(&[("new", Heard), ("old", Heard)])).is_err());
    assert!(kept.keep(&agent(1), &tokens(&[("old", Phone)])).is_err(), "nor one that got stricter");
    assert!(kept.keep_recipe("mind:main", Heard).is_err());
    kept.keep(&agent(1), &tokens(&[("typed", Pressed), ("old", Heard)])).unwrap();
    kept.keep(&agent(2), &tokens(&[("typed", Pressed)])).unwrap();
    assert_eq!(kept.kept(&agent(1), "old"), Heard);
    std::fs::remove_file(desk.0.path()).unwrap();
}

#[test]
fn what_is_kept_goes_with_its_agent_and_is_bounded() {
    let desk = Desk::new();
    let kept = desk.open();
    kept.keep(&agent(1), &tokens(&[("one", Heard)])).unwrap();
    kept.ended(&agent(1));
    assert_eq!(desk.open().kept(&agent(1), "one"), Program);
    for n in 0..AGENTS_MOST + 3 {
        kept.keep(&agent(n), &tokens(&[(&format!("t{n}"), Heard)])).unwrap();
        kept.keep_recipe(&agent(n).0, Heard).unwrap();
    }
    let book: Book = serde_json::from_slice(&std::fs::read(desk.path()).unwrap()).unwrap();
    assert_eq!(book.agents.len(), AGENTS_MOST);
    assert_eq!(desk.open().kept(&agent(AGENTS_MOST + 2), &format!("t{}", AGENTS_MOST + 2)), Heard, "the newest stay");
}

#[test]
fn a_recipe_keeps_the_strictest_way_it_was_asked() {
    let desk = Desk::new();
    let kept = desk.open();
    for (asked, then) in [(Pressed, Program), (Heard, Heard), (Pressed, Heard), (Phone, Phone), (Heard, Phone)] {
        kept.keep_recipe("mind:main", asked).unwrap();
        assert_eq!((kept.of_recipes("mind:main"), desk.open().of_recipes("mind:main")), (then, then));
    }
}
