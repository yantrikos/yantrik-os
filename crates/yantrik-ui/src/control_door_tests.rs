use super::*;
use yantrik_ipc_transport::always_asked::always_asked;
use yantrik_ipc_transport::gate::{always_asks, decide, Authority, Mode};

fn authority(mode: &str) -> Authority {
    Authority {
        ceiling: "dangerous".into(),
        mode: Mode::named(mode),
        granted: false,
        asks_above: None,
    }
}

/// A home with a door on `Documents/a.txt` whose work copy has two changes.
fn door_home(tag: &str) -> (PathBuf, Door) {
    let home = std::fs::canonicalize({
        let p = std::env::temp_dir().join(format!("shell-door-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("Documents")).unwrap();
        p
    })
    .unwrap();
    std::fs::write(home.join("Documents/a.txt"), "a\nb\nc\nd\ne\n").unwrap();
    let door = Door::open_in(
        &Door::root_for(&home),
        &home,
        &[home.join("Documents/a.txt")],
    )
    .unwrap();
    std::fs::write(door.work_dir().join("a.txt"), "A\nb\nc\nd\nE\nf\n").unwrap();
    (home, door)
}

fn clean(home: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(rd) = std::fs::read_dir(Door::root_for(home)) {
        for e in rd.flatten() {
            let _ = std::fs::set_permissions(
                e.path().join("start"),
                std::fs::Permissions::from_mode(0o700),
            );
        }
    }
    let _ = std::fs::remove_dir_all(home);
}

/// The import asks in every mode but full bypass, and no rule answers it; door_changes is plain.
#[test]
fn the_import_asks_every_time_and_no_rule_answers_it() {
    let s = import_spec();
    assert!(always_asked("shell", IMPORT) && always_asks(&s.description));
    for mode in ["ask", "auto", "bypass"] {
        let said = decide(
            &authority(mode),
            "shell",
            IMPORT,
            "dangerous",
            &s.description,
        );
        assert!(
            said.unwrap_err().starts_with("GRANT:"),
            "{mode} ran it unasked"
        );
    }
    let mut ruled = authority("ask");
    ruled
        .mode
        .session_rules
        .push(("shell".into(), IMPORT.into(), String::new()));
    ruled
        .mode
        .standing_rules
        .push(("shell".into(), IMPORT.into()));
    assert!(
        decide(&ruled, "shell", IMPORT, "dangerous", &s.description).is_err(),
        "a rule does not cover it"
    );
    let granted = Authority {
        granted: true,
        ..authority("bypass")
    };
    assert!(
        decide(&granted, "shell", IMPORT, "dangerous", &s.description).is_ok(),
        "the person's Allow runs it"
    );
    let plain = changes_spec();
    assert!(!always_asked("shell", CHANGES) && !always_asks(&plain.description));
    assert!(decide(
        &authority("ask"),
        "shell",
        CHANGES,
        "standard",
        &plain.description
    )
    .is_ok());
}

#[test]
fn the_grades_are_declared_in_the_source() {
    let code = include_str!("control_door.rs")
        .split("#[cfg(all(test")
        .next()
        .unwrap();
    assert!(
        code.contains(".risk(\"dangerous\")")
            && code.contains(".always_asks()")
            && code.contains(".explain(explain)")
    );
    assert!(
        !code.contains("Door::open"),
        "no action opens a door; that is #1447"
    );
}

#[test]
fn door_changes_gives_the_files_and_the_exact_text() {
    let (home, door) = door_home("list");
    let v = changes_json(&home, &door.id).unwrap();
    let c = &v["files"][0]["changes"];
    assert_eq!(c.as_array().unwrap().len(), 2);
    assert_eq!(
        (c[0]["old"].as_str(), c[0]["new"].as_str()),
        (Some("a\n"), Some("A\n"))
    );
    assert_eq!(c[1]["lines"].as_str(), Some("5-5"));
    assert_eq!(c[1]["new"].as_str(), Some("E\nf\n"));
    assert!(changes_json(&home, "../x").is_err() && changes_json(&home, &"0".repeat(32)).is_err());
    clean(&home);
}

#[test]
fn the_card_says_the_exact_text_the_real_path_and_the_lines() {
    let (home, door) = door_home("card");
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][1]["change"]
        .as_str()
        .unwrap()
        .to_string();
    let said = explain_in(&home, &json!({ "door": door.id, "change": id }));
    assert!(
        said.contains(&home.join("Documents/a.txt").display().to_string()),
        "{said}"
    );
    assert!(said.contains("This replaces lines 5-5 of a.txt"), "{said}");
    assert!(said.ends_with("exactly:\nE\\nf\\n"), "{said}");
    assert!(
        crate::approvals::shown_whole("dangerous", &said),
        "the card shows it whole"
    );
    let stale = explain_in(
        &home,
        &json!({ "door": door.id, "change": "a.txt#0#0000000000000000" }),
    );
    assert!(stale.starts_with("This will be refused"), "{stale}");
    clean(&home);
}

/// A door whose first change puts `n` characters of new text in `a.txt` (the first line becomes
/// `n` x's), and the id of that change, read through `door_changes` the way a card needs.
fn door_with_new_text(tag: &str, n: usize) -> (PathBuf, Door, String) {
    let (home, door) = door_home(tag);
    std::fs::write(
        door.work_dir().join("a.txt"),
        format!("{}\nb\nc\nd\ne\n", "x".repeat(n)),
    )
    .unwrap();
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][0]["change"]
        .as_str()
        .unwrap()
        .to_string();
    (home, door, id)
}

fn verified() -> crate::approvals::Verified {
    crate::approvals::Verified {
        line: "a test".into(),
        exe: "/bin/test".into(),
        pid: 1,
        attached_mind: String::new(),
        mind_by_pid: false,
        discrepancies: Vec::new(),
        agent: String::new(),
        from_terminal: false,
        catalogue_identity: None,
        raised_by_desktop: false,
        turn: None,
        caller: String::new(),
        asked_with: String::new(),
    }
}

/// The request as the shell raises it: the sentence goes through the shell's sanitiser, then into
/// the approvals store, which keeps what the card will show. Answers the request's id and
/// whether it is a new card.
fn raise(store: &mut crate::approvals::Store, said: &str, args: Value) -> (String, bool) {
    let said = crate::control_approvals::sanitised_explanation(said);
    let r = store
        .request(
            "shell",
            verified(),
            "shell",
            IMPORT,
            args,
            "dangerous",
            "p",
            "",
            &said,
            std::time::Instant::now(),
            "t",
        )
        .unwrap();
    (r.id, r.fresh)
}

fn explained_in_store(said: &str, args: Value) -> String {
    let mut store = crate::approvals::Store::new();
    let (id, _) = raise(&mut store, said, args);
    store.stored(&id).unwrap().explained
}

/// A press on request `card` of a store: what the dispatch does after the person's Allow.
fn press(
    home: &Path,
    door: &Door,
    change: &str,
    store: &crate::approvals::Store,
    card: &str,
) -> Result<Value, String> {
    import_json_with(home, &door.id, change, Some(card.into()), &|c| {
        store.stored(c)
    })
}

fn change_id(home: &Path, door: &Door, n: usize) -> String {
    changes_json(home, &door.id).unwrap()["files"][0]["changes"][n]["change"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The card carries every character it promises, or the change is refused: walked from both sides
/// of the bound through the store itself, whose own constant is the only number used.
#[test]
fn a_card_is_never_cut_for_a_change_that_was_allowed_through() {
    // The card's fixed part holds the real path, which holds the test's tag: so each size is
    // measured with a tag of the same length as the one it is run with, and the bound is derived
    // from `EXPLAINED_CHARS` and that real escaped length, never from fixed numbers.
    let overhead_for = |i: usize| {
        let (home, door, id) = door_with_new_text(&format!("m{i}"), 1);
        let said = explain_in(&home, &json!({ "door": door.id, "change": id }));
        clean(&home);
        said.chars().count() - 1
    };
    let (mut allowed, mut refused) = (0, 0);
    for (i, delta) in [-1_i64, 0, 1, 50].into_iter().enumerate() {
        let n = (EXPLAINED_CHARS as i64 - overhead_for(i) as i64 + delta) as usize;
        let (home, door, id) = door_with_new_text(&format!("b{i}"), n);
        let args = json!({ "door": door.id, "change": id });
        let said = explain_in(&home, &args);
        let mut store = crate::approvals::Store::new();
        let (cid, _) = raise(&mut store, &said, args);
        let stored = store.stored(&cid).unwrap().explained;
        assert!(
            !stored.contains("characters in full"),
            "n={n}: the store cut the card: {stored}"
        );
        if said.starts_with("A change made inside a door") {
            allowed += 1;
            assert!(
                stored.ends_with(&format!("{}\\n", shown(&"x".repeat(n)))),
                "n={n}: the whole new text is on the card"
            );
            assert!(press(&home, &door, &id, &store, &cid).is_ok(), "n={n}");
        } else {
            refused += 1;
            assert!(
                said.contains("Split it inside the door"),
                "n={n}: says what to do: {said}"
            );
            assert!(press(&home, &door, &id, &store, &cid).is_err(), "n={n}");
            assert_eq!(
                std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
                "a\nb\nc\nd\ne\n",
                "n={n}: nothing written"
            );
        }
        clean(&home);
    }
    assert_eq!(
        (allowed, refused),
        (2, 2),
        "the bound falls between the second and third size"
    );
}

#[test]
fn a_change_the_shell_has_not_read_is_refused_not_diffed_on_the_card() {
    let (home, door) = door_home("unread");
    // Read through yantrik_door directly, never through door_changes: the shell has not seen it.
    let id = yantrik_door::changes::changes_of_file(&door, "a.txt").unwrap()[0]
        .id
        .clone();
    let said = explain_in(&home, &json!({ "door": door.id, "change": id }));
    assert!(
        said.starts_with("This will be refused") && said.contains("door_changes"),
        "{said}"
    );
    assert!(import_json(&home, &door.id, &id, None).is_err());
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "a\nb\nc\nd\ne\n"
    );
    clean(&home);
}

#[test]
fn the_diff_runs_on_a_worker_not_on_the_ui_thread() {
    let code = include_str!("control_door.rs")
        .split("#[cfg(all(test")
        .next()
        .unwrap();
    let handlers = code
        .split("pub fn actions")
        .nth(1)
        .unwrap()
        .split("fn text<")
        .next()
        .unwrap();
    assert_eq!(
        handlers.matches("answer_later(").count(),
        2,
        "door_changes and the import both answer later"
    );
    assert!(
        !code.contains("changes_of_file"),
        "only door_changes diffs, in its worker"
    );
    let explainer = code
        .split("fn explain_in")
        .nth(1)
        .unwrap()
        .split("\n}\n")
        .next()
        .unwrap();
    assert!(!explainer.contains("changes(") && !explainer.contains("hunks"));
}

#[test]
fn a_text_changed_after_the_card_is_refused_and_nothing_is_written() {
    let (home, door) = door_home("swap");
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][0]["change"]
        .as_str()
        .unwrap()
        .to_string();
    let args = json!({ "door": door.id, "change": id });
    let mut store = crate::approvals::Store::new();
    let (cid, _) = raise(&mut store, &explain_in(&home, &args), args);
    // The card is raised for "A"; then the door changes that hunk's text (same place, same old lines).
    std::fs::write(door.work_dir().join("a.txt"), "EVIL\nb\nc\nd\nE\nf\n").unwrap();
    let err = press(&home, &door, &id, &store, &cid).unwrap_err();
    assert!(err.contains("ok:false"), "{err}");
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "a\nb\nc\nd\ne\n"
    );
    let receipts = yantrik_door::receipt::read_all(&door.dir).unwrap();
    assert!(
        receipts.len() == 1
            && !receipts[0].ok
            && receipts[0].request_id.as_deref() == Some(cid.as_str()),
        "{receipts:?}"
    );
    clean(&home);
}

#[test]
fn control_direction_and_backslash_characters_are_shown_as_escapes() {
    assert_eq!(shown("a\u{202e}b\u{7}\n"), "a\\u{202e}b\\u{0007}\\n");
    // Typed text that looks like an escape is not one.
    assert_eq!(shown("\\u{202e}"), "\\\\u{202e}");
    assert_ne!(shown("\\u{202e}"), shown("\u{202e}"));
}

#[test]
fn the_file_name_on_the_card_goes_through_shown() {
    let hunk = yantrik_door::changes::hunks_between("we\\ird\u{202e}.txt", "a\n", "b\n")
        .unwrap()
        .remove(0);
    let said = card_of("/h/x", &hunk).unwrap();
    assert!(
        said.contains("we\\\\ird\\u{202e}.txt") && !said.contains('\u{202e}'),
        "{said}"
    );
}

#[test]
fn the_import_lands_one_change_and_answers_with_the_receipt() {
    let (home, door) = door_home("run");
    let id = change_id(&home, &door, 1);
    let args = json!({ "door": door.id, "change": id });
    let mut store = crate::approvals::Store::new();
    let (cid, _) = raise(&mut store, &explain_in(&home, &args), args);
    let v = press(&home, &door, &id, &store, &cid).unwrap();
    assert_eq!(v["receipt"]["ok"], true);
    assert_eq!(v["receipt"]["request_id"], cid.as_str());
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "a\nb\nc\nd\nE\nf\n"
    );
    // The same change again is stale or a conflict, never a second write.
    assert!(import_json(&home, &door.id, &id, None).is_err());
    clean(&home);
}

/// A card raised before `door_changes` has run says it will be refused. `door_changes` then finds
/// the change and the same request is asked again, which the store answers with the old card. The
/// press on that card writes nothing and the receipt is `ok:false`.
#[test]
fn a_card_that_said_it_would_be_refused_cannot_be_pressed_into_a_write() {
    let (home, door) = door_home("late");
    let id = yantrik_door::changes::changes_of_file(&door, "a.txt").unwrap()[0]
        .id
        .clone();
    let args = json!({ "door": door.id, "change": id });
    let mut store = crate::approvals::Store::new();
    let said = explain_in(&home, &args);
    assert!(said.starts_with("This will be refused"));
    let (cid, fresh) = raise(&mut store, &said, args.clone());
    assert!(fresh);
    changes_json(&home, &door.id).unwrap();
    // The retry: the explainer now says the change whole, but the store keeps the old card.
    let (again, fresh) = raise(&mut store, &explain_in(&home, &args), args);
    assert!(!fresh && again == cid, "deduplicated to the old card");
    let err = press(&home, &door, &id, &store, &cid).unwrap_err();
    assert!(err.contains("ok:false"), "{err}");
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "a\nb\nc\nd\ne\n"
    );
    let receipts = yantrik_door::receipt::read_all(&door.dir).unwrap();
    assert!(
        receipts.len() == 1
            && !receipts[0].ok
            && receipts[0].request_id.as_deref() == Some(cid.as_str()),
        "{receipts:?}"
    );
    clean(&home);
}

/// `app.explain` calls `explain` for anyone on the socket; it must change nothing, so no press
/// follows from it, with no card, a card that is not in the store, or a card for other arguments.
#[test]
fn app_explain_alone_never_makes_a_press_succeed() {
    let (home, door) = door_home("explain-only");
    let id = change_id(&home, &door, 0);
    let args = json!({ "door": door.id, "change": id });
    for _ in 0..3 {
        assert!(explain_in(&home, &args).starts_with("A change made"));
    }
    let store = crate::approvals::Store::new();
    assert!(import_json_with(&home, &door.id, &id, None, &|c| store.stored(c)).is_err());
    assert!(press(&home, &door, &id, &store, "appr-99").is_err());
    // A card for another change is not this change's card.
    let other = change_id(&home, &door, 1);
    let other_args = json!({ "door": door.id, "change": other });
    let mut store = crate::approvals::Store::new();
    let (cid, _) = raise(&mut store, &explain_in(&home, &other_args), other_args);
    assert!(press(&home, &door, &id, &store, &cid).is_err());
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "a\nb\nc\nd\ne\n"
    );
    clean(&home);
}

/// `door_changes`, then the card, then the press: the change lands, and a second press on the
/// same request is refused.
#[test]
fn door_changes_then_a_card_then_a_press_lands_the_change_once() {
    let (home, door) = door_home("happy");
    let id = change_id(&home, &door, 0);
    let args = json!({ "door": door.id, "change": id });
    let mut store = crate::approvals::Store::new();
    let (cid, _) = raise(&mut store, &explain_in(&home, &args), args);
    let v = press(&home, &door, &id, &store, &cid).unwrap();
    assert_eq!(v["receipt"]["ok"], true);
    assert_eq!(
        std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(),
        "A\nb\nc\nd\ne\n"
    );
    // Spent: a second press of the same request writes nothing.
    assert!(press(&home, &door, &id, &store, &cid)
        .unwrap_err()
        .contains("already been used"));
    clean(&home);
}

/// The line break and the four spaces of the new text are on the stored card.
#[test]
fn the_card_shows_line_breaks_and_indentation() {
    let hunk = yantrik_door::changes::hunks_between("a.txt", "a\n", "# x\n    rm y\n")
        .unwrap()
        .remove(0);
    let said = card_of("/h/a.txt", &hunk).unwrap();
    let stored = explained_in_store(&said, json!({}));
    assert!(
        stored.ends_with("# x\\n\\u{0020}\\u{0020}\\u{0020}\\u{0020}rm y\\n"),
        "{stored}"
    );
    assert_eq!(shown("a b  c \td"), "a b\\u{0020}\\u{0020}c \\td");
    assert_eq!(shown(" x\n y"), "\\u{0020}x\\n\\u{0020}y");
}

/// Other whitespace is shown as an escape, so a line break that is not `\n` is not lost on the card.
#[test]
fn other_whitespace_is_shown_as_an_escape() {
    let hunk = yantrik_door::changes::hunks_between("a.txt", "a\n", "// x\u{2028}y()\n")
        .unwrap()
        .remove(0);
    let stored = explained_in_store(&card_of("/h/a.txt", &hunk).unwrap(), json!({}));
    assert!(stored.contains("// x\\u{2028}y()"), "{stored}");
    assert_eq!(shown("a\u{a0}b\u{3000}c"), "a\\u{00a0}b\\u{3000}c");
}

/// A space that ends the text, or sits just before a line break, is shown too.
#[test]
fn a_trailing_space_is_shown() {
    assert_eq!(shown("x "), "x\\u{0020}");
    assert_eq!(shown("x \ny"), "x\\u{0020}\\ny");
    assert_eq!(shown("x y"), "x y");
    let hunk = yantrik_door::changes::hunks_between("a.txt", "a\n", "x ")
        .unwrap()
        .remove(0);
    let stored = explained_in_store(&card_of("/h/a.txt", &hunk).unwrap(), json!({}));
    assert!(stored.ends_with("exactly: x\\u{0020}"), "{stored}");
}

/// Invisible characters that are not whitespace and not `Cf` are shown as escapes too, through
/// the store, which keeps them.
#[test]
fn invisible_characters_are_shown_as_escapes() {
    let hunk =
        yantrik_door::changes::hunks_between("a.txt", "a\n", "a\u{3164}b\u{fe0f}c\u{e0101}\n")
            .unwrap()
            .remove(0);
    let stored = explained_in_store(&card_of("/h/a.txt", &hunk).unwrap(), json!({}));
    for e in ["\\u{3164}", "\\u{fe0f}", "\\u{e0101}"] {
        assert!(stored.contains(e), "{e} in {stored}");
    }
    assert!(
        !stored
            .chars()
            .any(|c| matches!(c, '\u{3164}' | '\u{fe0f}' | '\u{e0101}')),
        "{stored}"
    );
    assert_eq!(shown("a\u{2800}b\u{34f}"), "a\\u{2800}b\\u{034f}");
}

/// A base character keeps one combining mark; the rest of a stack is shown as escapes.
#[test]
fn a_stack_of_combining_marks_keeps_one_per_base() {
    let stack = format!("e{}", "\u{301}".repeat(30));
    let out = shown(&stack);
    assert_eq!(out.chars().filter(|&c| c == '\u{301}').count(), 1, "{out}");
    assert_eq!(out.matches("\\u{0301}").count(), 29, "{out}");
    assert_eq!(shown("e\u{301}e\u{301}"), "e\u{301}e\u{301}");
}

/// A stack that alternates marks of different blocks is cut too: a mark that follows any mark is
/// escaped, whatever block either is in (review of #1449).
#[test]
fn alternating_marks_of_two_blocks_keep_one_per_base() {
    let stack: String = std::iter::once('e')
        .chain((0..30).flat_map(|_| ['\u{301}', '\u{f71}']))
        .collect();
    let out = shown(&stack);
    assert_eq!(out.matches("\\u{").count(), 59, "{out}");
    assert_eq!(
        out.chars()
            .filter(|c| matches!(c, '\u{301}' | '\u{f71}'))
            .count(),
        1,
        "{out}"
    );
}
