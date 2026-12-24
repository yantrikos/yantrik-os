//! One mail that panics the judge must not take the pass with it, and must not put its text on stderr.
//!
//! A panic's message can hold what the code was holding: slicing a string in the middle of a character says
//! which string. So the judge's reads run under [`guarded`], and the process's panic hook ([`install`]) says
//! nothing of a panic raised inside one: a fixed sentence at most. The payload is dropped here, unread. A panic
//! anywhere else is reported by the hook that was there before, as it was.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Run `read`; `None` if it panicked. Nothing of the panic's message is kept or printed.
pub fn guarded<T>(read: impl FnOnce() -> T) -> Option<T> {
    let before = INSIDE.with(|i| i.replace(true));
    let result = panic::catch_unwind(AssertUnwindSafe(read));
    INSIDE.with(|i| i.set(before));
    result.ok()
}

/// A panic hook that says nothing of a panic raised inside [`guarded`], and hands any other to `previous`.
pub fn hook(
    previous: Box<dyn Fn(&PanicHookInfo<'_>) + Sync + Send + 'static>,
) -> impl Fn(&PanicHookInfo<'_>) + Sync + Send + 'static {
    move |info| {
        if INSIDE.with(Cell::get) {
            // Fixed words: no payload, no location text that could name a value.
            tracing::warn!("mail judge: a read panicked; its message is not kept");
        } else {
            previous(info);
        }
    }
}

/// Put the hook in place, once. Not in the unit tests of this crate, which look at panics themselves.
pub fn install() {
    #[cfg(not(test))]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let previous = panic::take_hook();
            panic::set_hook(Box::new(hook(previous)));
        });
    }
}
