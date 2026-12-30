//! Real PTYs and the outside view, with a disposable account home.
#![cfg(target_os = "linux")]

use std::time::Duration;
use yantrik_agent_terminal::{AgentId, Jobs, Limits};
use yantrik_ipc_contracts::home_paths::outside_view::account_home_for_tests;

#[test]
fn a_new_top_level_entry_cannot_disappear_as_a_success() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    for name in ["Documents", ".ssh", ".config", ".local"] {
        std::fs::create_dir(home.join(name)).unwrap();
    }
    account_home_for_tests(Some(home.clone()));
    let jobs = Jobs::new(Limits::default());
    let agent = AgentId::new("pi", "command-home");
    let run = |command: &str| jobs.run(&agent, command, Some(home.clone()), Duration::from_secs(10)).unwrap();
    for (command, name) in [
        ("mkdir -p ~/Games/x && echo ok > ~/Games/x/index.html", "Games/x/index.html"),
        ("echo ok > ~/report.txt", "report.txt"),
        ("mkdir -p ~/.secret && echo ok > ~/.secret/item", ".secret"),
        ("mkdir -p ~/.CoNfIg && echo ok > ~/.CoNfIg/item", ".CoNfIg"),
        ("ln -s /tmp ~/outside", "outside"),
        ("ln -s ~/.ssh ~/alias", "alias"),
        ("ln -s ~/.config ~/settings", "settings"),
        ("ln -s ~/.local ~/data", "data"),
    ] {
        let answer = run(command);
        assert_eq!(answer.exit_code(), Some(73), "{command}: {answer:?}");
        assert!(answer.tail.contains(name) && answer.tail.contains("Documents"), "{answer:?}");
        assert!(home.join(name).symlink_metadata().is_err());
    }
    for name in [".ssh", ".config", ".local"] {
        let answer = run(&format!("mkdir -p ~/{name} && touch ~/{name}/item"));
        assert_ne!(answer.exit_code(), Some(0), "{answer:?}");
        assert!(!home.join(name).join("item").exists());
    }
    let ok = run("mkdir -p ~/Documents/x && echo saved > ~/Documents/x/index.html");
    assert_eq!(ok.exit_code(), Some(0), "{ok:?}");
    let next = run("test ! -e ~/Games && cat ~/Documents/x/index.html");
    assert_eq!(next.exit_code(), Some(0), "{next:?}");
    assert_eq!(next.tail.trim(), "saved");
    let failure = run("echo x > ~/lost; exit 9");
    assert_eq!(failure.exit_code(), Some(9));
    assert!(failure.tail.contains("lost"));
    account_home_for_tests(None);
}
