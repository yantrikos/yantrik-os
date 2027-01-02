//! `app.look`: the shell says that the look changed, and this app reads it again at once.
//!
//! The watch thread would see the same files change, but an app at rest looks only every ten
//! seconds (`watch.rs`), and one press in Settings should change every open window together. The
//! call carries nothing: the app reads the files it always reads. Like the reveal it is the
//! shell's alone, and no agent token is taken.

use std::cell::RefCell;
use std::sync::Arc;

use serde_json::{json, Value};

use crate::watch::{Notice, Seen};

/// The method's name, spelled here and in `crates/yantrik-ui/src/appearance/apps.rs`.
pub const METHOD: &str = "app.look";

thread_local! {
    /// Installed by the runner on the UI thread.
    static NOTICE: RefCell<Option<Arc<dyn Notice>>> = const { RefCell::new(None) };
}

pub(crate) fn install(notice: Arc<dyn Notice>) {
    NOTICE.with(|cell| *cell.borrow_mut() = Some(notice));
}

/// On the UI thread: the look and the see-through setting as they are kept now, to the core.
pub(super) fn read_again() -> Value {
    let notice = NOTICE.with(|cell| cell.borrow().clone());
    if let Some(notice) = &notice {
        notice.seen(Seen::Theme(crate::theme::load()));
        notice.seen(Seen::SeeThrough(crate::see_through::read_file(&crate::see_through::default_file())));
    }
    json!({ "read": notice.is_some() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Kept(Mutex<Vec<Seen>>);
    impl Notice for Kept {
        fn seen(&self, seen: Seen) {
            self.0.lock().unwrap().push(seen);
        }
    }

    #[test]
    fn the_core_is_told_both_and_a_process_without_one_says_so() {
        assert_eq!(read_again()["read"], false);
        let kept = Arc::new(Kept(Mutex::new(Vec::new())));
        install(kept.clone());
        assert_eq!(read_again()["read"], true);
        let seen = kept.0.lock().unwrap();
        assert!(matches!(seen[..], [Seen::Theme(_), Seen::SeeThrough(_)]), "{seen:?}");
    }
}
