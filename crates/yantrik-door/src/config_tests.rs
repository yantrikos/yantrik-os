//! The door's labwc configuration (#1444, M2): nothing in it can run a program.
//!
//! labwc cannot be started here, so this reads the files. It is a guard on what the files say,
//! not a proof of what labwc does with them; the leak test (check 8) is the one that asks a
//! running compositor.

use super::*;

fn folder() -> PathBuf {
    PathBuf::from(CHECKOUT_CONFIG)
}

fn text(name: &str) -> String {
    std::fs::read_to_string(folder().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The files with the XML comments taken out, so the explanations may say the word.
fn without_comments(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find("-->") {
            Some(j) => &rest[i + j + 3..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

#[test]
fn the_door_has_its_own_configuration_and_not_mind_views() {
    assert_ne!(
        folder(),
        PathBuf::from(yantrik_nested_labwc::INSTALLED_CONFIG)
    );
    assert!(door_config_dir().is_some());
    assert!(
        folder().join("empty.png").is_file(),
        "the seat script draws it"
    );
}

#[test]
fn no_action_in_it_runs_a_program() {
    for name in ["rc.xml", "menu.xml"] {
        let body = without_comments(&text(name));
        for banned in [
            "Execute",
            "StartTerminal",
            "<autostart",
            "command=",
            "<command",
        ] {
            assert!(!body.contains(banned), "{name} has {banned}");
        }
    }
    assert!(
        !folder().join("autostart").exists() && !folder().join("environment").exists(),
        "labwc runs these files itself"
    );
}

#[test]
fn the_defaults_are_replaced_not_added_to() {
    let rc = without_comments(&text("rc.xml"));
    // Defining a <keyboard> or <mouse> section stops labwc loading its stock bindings; a
    // <default /> inside would load them again.
    assert!(rc.contains("<keyboard>") && rc.contains("<mouse>"));
    assert!(
        !rc.contains("<default"),
        "a <default /> would bring the stock bindings back"
    );
    // No binding on the bare background: that is the root menu.
    assert!(!rc.contains("name=\"Root\""));
    assert!(!rc.contains("root-menu"));
    // The root menu (menu.xml) is not shown by anything: no ShowMenu names it.
    assert!(!rc.contains("ShowMenu\" menu=\"root"));
}

#[test]
fn the_menu_has_window_actions_only() {
    let menu = without_comments(&text("menu.xml"));
    let allowed = ["Iconify", "ToggleMaximize", "Close", "Reconfigure"];
    for line in menu.lines().filter(|l| l.contains("<action")) {
        assert!(
            allowed
                .iter()
                .any(|a| line.contains(&format!("name=\"{a}\""))),
            "menu action not on the list: {line}"
        );
    }
}
