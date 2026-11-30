//! The id of the card a person pressed Allow on, for the call being handled (#1448).
//!
//! `control::call_was_granted` says *that* a person allowed the call. An act that leaves a receipt
//! (`import_from_door`) must also say *which card*, so the receipt and the card can be matched
//! later. The dispatch spends the grant on the RPC thread and then runs the handler on the UI
//! thread; it installs the id here for exactly that one handler, the way it installs the caller
//! and the agent token. It is a fact the dispatch sets from the spent grant, never one a caller
//! can claim: a call that spent no grant (full bypass runs without a card) reads `None`.

use std::cell::RefCell;

thread_local! {
    static ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The request id of the card whose Allow the call being handled on this thread spent.
/// `None` outside a dispatch, and for a call that spent no grant.
pub fn granted_request_id() -> Option<String> {
    ID.with(|id| id.borrow().clone())
}

/// Installs the id for one dispatch and puts back what was there, panic or not.
/// The dispatch enters it; so do tests, which have no socket to spend a grant through.
#[must_use = "the id is forgotten when this guard is dropped"]
pub struct Scope(Option<String>);

impl Scope {
    pub fn enter(id: Option<String>) -> Scope {
        Scope(ID.with(|cell| cell.replace(id)))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        ID.with(|cell| *cell.borrow_mut() = self.0.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_there_for_one_dispatch_and_gone_after() {
        assert_eq!(granted_request_id(), None);
        {
            let _s = Scope::enter(Some("appr-1".into()));
            assert_eq!(granted_request_id().as_deref(), Some("appr-1"));
        }
        assert_eq!(granted_request_id(), None);
    }
}
