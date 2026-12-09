//! The ratchet (#1576): `NOT_YET_DECLARED` only shrinks. Reads the sources of the apps under `apps/`, as
//! `framework_apps`'s guard does, so an app cannot move on or off the list without this test changing in review.
use super::NOT_YET_DECLARED;
use crate::framework_apps::FRAMEWORK_APPS;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            if let Ok(text) = std::fs::read_to_string(&path) {
                out.push((path, text));
            }
        }
    }
}

const DECLARES: &str = ".kind(ActionKind::";

#[test]
fn the_list_only_shrinks() {
    let mut seen = Vec::new();
    for app in FRAMEWORK_APPS {
        let dir = root().join("apps").join(app.program.trim_start_matches("yantrik-")).join("src");
        let mut files = Vec::new();
        sources(&dir, &mut files);
        assert!(!files.is_empty(), "{}: no sources found at {dir:?}", app.id);
        let declares = files.iter().any(|(_, text)| text.contains(DECLARES));
        let on_list = NOT_YET_DECLARED.contains(&app.id);
        assert!(
            !(on_list && declares),
            "{} declares kinds but is still on NOT_YET_DECLARED: take it off the list (and give it a tests/kinds.rs)",
            app.id
        );
        assert!(
            on_list || declares,
            "{} is off NOT_YET_DECLARED but declares no kind: an app joins the list only by a change to this test",
            app.id
        );
        if !on_list {
            let table_test = files.iter().find(|(p, _)| p.ends_with("tests/kinds.rs"));
            assert!(
                table_test.is_some_and(|(_, t)| t.contains("kind_problems")),
                "{} is off the list and needs `src/tests/kinds.rs` running `make_list::kind_problems` over its table",
                app.id
            );
        }
        seen.push(app.id);
    }
    // Every id on the list is an app of the framework, or one of the surfaces that are not.
    for id in NOT_YET_DECLARED {
        assert!(
            seen.contains(id) || ["blender", "browser", "notifications", "shell"].contains(id),
            "`{id}` on NOT_YET_DECLARED is no surface this OS ships"
        );
    }
    let mut sorted = NOT_YET_DECLARED.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, NOT_YET_DECLARED, "sorted, no repeats");
}

/// A service that answers for an app's surface while its window is shut publishes the same table, so it declares too;
/// and a service that answers for a surface still on the list declares nothing.
#[test]
fn a_service_declares_exactly_when_its_surface_has() {
    let mut files = Vec::new();
    sources(&root().join("services"), &mut files);
    let mut declaring: Vec<String> = files
        .iter()
        .filter(|(_, t)| t.contains(DECLARES))
        .map(|(p, _)| p.strip_prefix(root().join("services")).unwrap().components().next().unwrap().as_os_str().to_string_lossy().into_owned())
        .collect();
    declaring.sort();
    declaring.dedup();
    assert_eq!(declaring, ["calendar-service"], "the services that declare kinds: calendar's, for the id `calendar`");
    let calendar = files.iter().find(|(p, _)| p.ends_with("calendar-service/src/main.rs")).unwrap();
    assert_eq!(calendar.1.matches("Action::new(").count(), calendar.1.matches(DECLARES).count(), "every calendar-service action declares");
}
