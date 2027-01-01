//! The apps a phone asks about, started before the Mind is asked, with no window (#2211).
//!
//! At the desk a mind's first call starts such an app (`start_app`). From a phone its token refuses
//! that as everything that is no read, so "what is on tomorrow?" would fail until Calendar had been
//! opened by hand. So the desktop starts them itself, and the Mind still starts nothing. While the
//! screen is locked these are only the ones the person opened to the phone (`lock`).

use std::time::{Duration, Instant};

use super::chat::Who;
use super::lock;
use crate::wire::app_service;

/// As long as an app that is asked for is waited for anywhere else (`START_BOUND` in `yos`).
const WAIT: Duration = Duration::from_secs(15);

/// Have the apps that `who` may ask about now answer.
pub fn ready(who: &Who, locked: bool) {
    let installed = crate::apps::Catalogue::shared().get();
    wait_for(&lock::open_apps(who, locked), WAIT, |app| app_service::start(app, &installed)["state"] == "starting");
}

/// Ask `starting` for each app until none is, or `most` has passed. They all start at once.
fn wait_for(apps: &[&str], most: Duration, starting: impl Fn(&str) -> bool) {
    let until = Instant::now() + most;
    let mut waiting = apps.to_vec();
    loop {
        waiting.retain(|app| starting(app));
        if waiting.is_empty() || Instant::now() >= until {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn each_is_asked_until_it_runs_and_one_that_hangs_is_not_waited_for_for_ever() {
        let asked = RefCell::new(Vec::new());
        wait_for(&["quick", "slow"], Duration::from_secs(5), |app| {
            asked.borrow_mut().push(app.to_string());
            app == "slow" && asked.borrow().iter().filter(|a| *a == "slow").count() < 3
        });
        assert_eq!(*asked.borrow(), ["quick", "slow", "slow", "slow"]);
        let began = Instant::now();
        wait_for(&["hangs"], Duration::from_millis(250), |_| true);
        assert!(began.elapsed() < Duration::from_secs(3));
        wait_for(&[], WAIT, |app| panic!("{app} is shut, and was started"));
    }

    /// The Mind is told of these apps, and each of them does start on demand.
    #[test]
    fn they_are_the_apps_the_mind_is_told_of() {
        let told = include_str!("../../../../harnesses/mind/away.py");
        for app in lock::APPS {
            assert!(told.contains(&format!("`{app}`")), "{app}");
            assert!(yantrik_shell_core::framework::by_id(app).is_some(), "{app}");
        }
    }
}
