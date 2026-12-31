//! The settings store never reads or writes a file that is not its own, through the real core
//! and lane (`TestApp`): an app named `email`, with settings to save, beside email-service's
//! account file; and a file without the app's mark where the settings go. A sentinel stands for
//! the password, and the whole log of this binary is captured to show it never gets there.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use yantrik_app::app::{App, Boot, Changed, Event, Startup, WindowId};
use yantrik_app::cx::Cx;
use yantrik_app::effects::Effects;
use yantrik_app::refused::Refused;
use yantrik_app::settings::{Settings, SettingsError};
use yantrik_app::{Health, Paths};
use yantrik_testing::TestApp;

slint::slint! {
    export component GuardWin inherits Window {}
}

impl yantrik_app::Window for GuardWin {
    fn make() -> Result<Self, slint::PlatformError> {
        GuardWin::new()
    }
    fn apply_theme(&self, _: &yantrik_app::theme::ThemeSettings) {}
    fn connect_chrome(&self) {}
}

const SENTINEL: &str = "SENTINEL-ACCOUNT-PASSWORD-91c2";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
struct Prefs {
    signature: String,
}

impl Settings for Prefs {
    const SCHEMA: u32 = 1;
    // An app that wrongly names the service's file as its own: refused all the same.
    const FORMER_FILE: Option<&'static str> = Some("email.json");
    const LEGACY_KEYS: &'static [&'static str] = &["id", "email", "password"];
}

#[derive(Default)]
struct Model {
    prefs: Prefs,
    health: Option<Health>,
    not_saved: Vec<String>,
    saved: u32,
}

#[derive(Debug, Clone)]
enum Command {
    Save(String),
    Replace(String),
    NotSaved(String),
    Saved,
}

/// Named as the real Email is, so its old settings path was the service's account file.
struct Mail;

impl App for Mail {
    type Ui = GuardWin;
    type Model = Model;
    type Command = Command;
    type Settings = Prefs;
    const ID: &'static str = "email";

    fn model(boot: &Boot<Prefs>) -> Result<Model, Startup> {
        Ok(Model { prefs: boot.settings.clone(), health: Some(boot.settings_health.clone()), ..Model::default() })
    }

    fn wire(_: &Cx<Self>) {}

    fn update(m: &mut Model, command: Command, fx: &mut Effects<Self>) -> Result<(), Refused> {
        match command {
            Command::Save(s) => {
                m.prefs.signature = s;
                fx.save_settings(m.prefs.clone());
            }
            Command::Replace(s) => {
                m.prefs.signature = s;
                fx.replace_settings_file(m.prefs.clone());
            }
            Command::NotSaved(why) => m.not_saved.push(why),
            Command::Saved => m.saved += 1,
        }
        Ok(())
    }

    fn event(event: Event<Prefs>, _: &Model) -> Option<Command> {
        match event {
            Event::SettingsNotSaved(why) => Some(Command::NotSaved(why)),
            Event::SettingsSaved => Some(Command::Saved),
            _ => None,
        }
    }

    fn render(_: &GuardWin, _: WindowId, _: &Model, _: &Changed) {}
}

/// These listen to every thread, and each checks the lines that are its own: one at a time, so that no line is another's.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// `<config>/yantrik/` under the test's root.
fn shared_config(paths: &Paths) -> PathBuf {
    paths.config_file().ancestors().nth(3).expect("<config>/yantrik/apps/<id>/settings.json").to_path_buf()
}

fn account_list() -> String {
    format!(r#"[{{"id":"default","email":"p@example.org","password":"{SENTINEL}"}}]"#)
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = std::fs::File::create(path).unwrap();
    file.write_all(content.as_bytes()).unwrap();
}

#[test]
fn settings_saved_by_an_app_named_email_never_touch_the_services_account_file() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let heard = yantrik_log_catch::everywhere();
    let paths = Paths::temporary(Mail::ID);
    let account = shared_config(&paths).join("email.json");
    let content = account_list();
    write(&account, &content);

    let app = TestApp::<Mail>::start_at(paths.clone(), Vec::new());
    assert_eq!(app.model(|m| m.health.clone()), Some(Health::Fine), "nothing at its own path: the defaults, fine");
    assert_eq!(app.model(|m| m.prefs.clone()), Prefs::default(), "nothing of the account file is read in");
    assert!(!paths.imported_record().exists(), "the service's file is refused as a former file: not looked at");
    app.run(Command::Save("Regards".into()));
    app.run_writes();
    assert_eq!(app.model(|m| m.saved), 1);
    let _ = app.shutdown();
    drop(app);

    assert_eq!(std::fs::read_to_string(&account).unwrap(), content, "the account file is as it was");
    let mine = std::fs::read_to_string(paths.config_file()).unwrap();
    assert!(mine.contains("Regards") && mine.contains("\"app\": \"email\""), "{mine}");
    assert_eq!(TestApp::<Mail>::start_at(paths.clone(), Vec::new()).model(|m| m.prefs.signature.clone()), "Regards");
    let lines = heard.lines();
    assert!(lines.iter().any(|l| l.contains("is not one an app may read")), "the refused former file's line was not caught: {lines:?}");
    assert!(!lines.join("\n").contains(SENTINEL), "the password never reaches the log");
}

/// A hard link from the settings path to the service's 0600 account file: a regular file under
/// the limit, but a second name of someone else's. Not read at open, at a save or by the watcher;
/// the account file is never written; nothing of it reaches the log.
#[cfg(unix)]
#[test]
fn a_hard_link_to_the_account_file_is_not_read_written_or_logged() {
    use std::os::unix::fs::PermissionsExt as _;
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let heard = yantrik_log_catch::everywhere();
    let paths = Paths::temporary(Mail::ID);
    let account = shared_config(&paths).join("email.json");
    let content = account_list();
    write(&account, &content);
    std::fs::set_permissions(&account, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::create_dir_all(paths.config_file().parent().unwrap()).unwrap();
    std::fs::hard_link(&account, paths.config_file()).unwrap();

    let app = TestApp::<Mail>::start_at(paths.clone(), Vec::new());
    assert_eq!(app.model(|m| m.health.clone()), Some(Health::Recovery(SettingsError::NotOurs)));
    assert_eq!(app.model(|m| m.prefs.clone()), Prefs::default());
    app.seen(yantrik_app::watch::Seen::SettingsFile);
    app.run(Command::Save("mine".into()));
    app.run_writes();
    assert_eq!(app.model(|m| m.not_saved.len()), 1);
    let _ = app.shutdown();
    drop(app);
    assert_eq!(std::fs::read_to_string(&account).unwrap(), content, "never written");
    assert_eq!(std::fs::read_to_string(paths.config_file()).unwrap(), content, "the second name is left as it is");
    let lines = heard.lines();
    let here = paths.config_file().display().to_string();
    assert!(lines.iter().any(|l| l.contains("a file this app did not write") && l.contains(&here)), "the line about this file was not caught: {lines:?}");
    assert!(!lines.join("\n").contains(SENTINEL), "nothing of it reaches the log");
}

/// A file without the app's mark where its settings go: never parsed into the model, never
/// written over by a save, its path alone said; the person's "replace" sets it aside, intact.
#[test]
fn a_file_that_is_not_the_apps_is_never_parsed_or_written_over() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let heard = yantrik_log_catch::everywhere();
    let paths = Paths::temporary(Mail::ID);
    let foreign = format!(r#"{{"schema":1,"settings":{{"signature":"{SENTINEL}"}}}}"#);
    write(paths.config_file(), &foreign);

    let app = TestApp::<Mail>::start_at(paths.clone(), Vec::new());
    assert_eq!(app.model(|m| m.health.clone()), Some(Health::Recovery(SettingsError::NotOurs)));
    assert_eq!(app.model(|m| m.prefs.clone()), Prefs::default(), "not read past the mark");
    app.run(Command::Save("mine".into()));
    app.run_writes();
    let said = app.model(|m| m.not_saved.clone());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("not one this app wrote") && !said[0].contains(SENTINEL), "{said:?}");
    assert_eq!(std::fs::read_to_string(paths.config_file()).unwrap(), foreign, "not written over");

    // The person chooses to replace it: it is set aside beside itself first, as it was.
    app.run(Command::Replace("mine".into()));
    app.run_writes();
    assert_eq!(app.model(|m| m.saved), 1);
    let _ = app.shutdown();
    drop(app);
    let dir = paths.config_file().parent().unwrap();
    let kept: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("settings.json.set-aside-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), foreign, "kept intact, never deleted");
    assert!(std::fs::read_to_string(paths.config_file()).unwrap().contains("\"mine\""));
    let lines = heard.lines();
    let log = lines.join("\n");
    assert!(lines.iter().any(|l| l.contains("a file this app did not write") && l.contains(&paths.config_file().display().to_string())), "the line about this file was not caught: {lines:?}");
    assert!(!log.contains(SENTINEL), "the file's values never reach the log");
    assert!(log.contains(&paths.config_file().display().to_string()), "its path does");
}
