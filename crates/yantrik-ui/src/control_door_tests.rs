use super::*;
use yantrik_ipc_transport::always_asked::always_asked;
use yantrik_ipc_transport::gate::{always_asks, decide, Authority, Mode};

fn authority(mode: &str) -> Authority {
    Authority { ceiling: "dangerous".into(), mode: Mode::named(mode), granted: false, asks_above: None }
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
    let door = Door::open_in(&Door::root_for(&home), &home, &[home.join("Documents/a.txt")]).unwrap();
    std::fs::write(door.work_dir().join("a.txt"), "A\nb\nc\nd\nE\nf\n").unwrap();
    (home, door)
}

fn clean(home: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(rd) = std::fs::read_dir(Door::root_for(home)) {
        for e in rd.flatten() {
            let _ = std::fs::set_permissions(e.path().join("start"), std::fs::Permissions::from_mode(0o700));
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
        let said = decide(&authority(mode), "shell", IMPORT, "dangerous", &s.description);
        assert!(said.unwrap_err().starts_with("GRANT:"), "{mode} ran it unasked");
    }
    let mut ruled = authority("ask");
    ruled.mode.session_rules.push(("shell".into(), IMPORT.into()));
    ruled.mode.standing_rules.push(("shell".into(), IMPORT.into()));
    assert!(decide(&ruled, "shell", IMPORT, "dangerous", &s.description).is_err(), "a rule does not cover it");
    let granted = Authority { granted: true, ..authority("bypass") };
    assert!(decide(&granted, "shell", IMPORT, "dangerous", &s.description).is_ok(), "the person's Allow runs it");
    let plain = changes_spec();
    assert!(!always_asked("shell", CHANGES) && !always_asks(&plain.description));
    assert!(decide(&authority("ask"), "shell", CHANGES, "standard", &plain.description).is_ok());
}

#[test]
fn the_grades_are_declared_in_the_source() {
    let code = include_str!("control_door.rs").split("#[cfg(all(test").next().unwrap();
    assert!(code.contains(".risk(\"dangerous\")") && code.contains(".always_asks()") && code.contains(".explain(explain)"));
    assert!(!code.contains("Door::open"), "no action opens a door; that is #1447");
}

#[test]
fn door_changes_gives_the_files_and_the_exact_text() {
    let (home, door) = door_home("list");
    let v = changes_json(&home, &door.id).unwrap();
    let c = &v["files"][0]["changes"];
    assert_eq!(c.as_array().unwrap().len(), 2);
    assert_eq!((c[0]["old"].as_str(), c[0]["new"].as_str()), (Some("a\n"), Some("A\n")));
    assert_eq!(c[1]["lines"].as_str(), Some("5-5"));
    assert_eq!(c[1]["new"].as_str(), Some("E\nf\n"));
    assert!(changes_json(&home, "../x").is_err() && changes_json(&home, &"0".repeat(32)).is_err());
    clean(&home);
}

#[test]
fn the_card_says_the_exact_text_the_real_path_and_the_lines() {
    let (home, door) = door_home("card");
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][1]["change"].as_str().unwrap().to_string();
    let said = explain_in(&home, &json!({ "door": door.id, "change": id }));
    assert!(said.contains(&home.join("Documents/a.txt").display().to_string()), "{said}");
    assert!(said.contains("This replaces lines 5-5 of a.txt"), "{said}");
    assert!(said.ends_with("exactly:\nE\nf\n"), "{said}");
    assert!(crate::approvals::shown_whole("dangerous", &said), "the card shows it whole");
    let stale = explain_in(&home, &json!({ "door": door.id, "change": "a.txt#0#0000000000000000" }));
    assert!(stale.starts_with("This will be refused"), "{stale}");
    clean(&home);
}

#[test]
fn a_change_too_long_for_a_card_is_refused_not_cut() {
    let (home, door) = door_home("long");
    let big = "x".repeat(CARD_CHARS + 10);
    std::fs::write(door.work_dir().join("a.txt"), format!("a\nb\nc\nd\ne\n{big}\n")).unwrap();
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][0]["change"].as_str().unwrap().to_string();
    assert!(explain_in(&home, &json!({ "door": door.id, "change": id })).contains("will be refused"));
    assert!(import_json(&home, &door.id, &id, None).is_err());
    assert_eq!(std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(), "a\nb\nc\nd\ne\n");
    clean(&home);
}

#[test]
fn control_and_direction_characters_are_shown_as_escapes() {
    assert_eq!(shown("a\u{202e}b\u{7}\n"), "a\\u{202e}b\\u{0007}\n");
}

#[test]
fn the_import_lands_one_change_and_answers_with_the_receipt() {
    let (home, door) = door_home("run");
    let id = changes_json(&home, &door.id).unwrap()["files"][0]["changes"][1]["change"].as_str().unwrap().to_string();
    let v = import_json(&home, &door.id, &id, Some("card-1".into())).unwrap();
    assert_eq!(v["receipt"]["ok"], true);
    assert_eq!(v["receipt"]["request_id"], "card-1");
    assert_eq!(std::fs::read_to_string(home.join("Documents/a.txt")).unwrap(), "a\nb\nc\nd\nE\nf\n");
    // The same change again is stale or a conflict, never a second write.
    assert!(import_json(&home, &door.id, &id, None).is_err());
    clean(&home);
}
