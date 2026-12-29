//! Thinking blocks kept for a tool turn. The API refuses the next step of a tool turn when the blocks it sent, with their signatures, do
//! not come back unchanged; the minds know only OpenAI messages, so the gateway holds them by the id of the tool call, in memory, per
//! grant. Bounded in entries and in bytes (the oldest goes first). What a restart lost is simply not there: the call goes on without
//! the blocks, which the adaptive models allow.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::Value;

const MOST_ENTRIES: usize = 1024;
const MOST_BYTES: usize = 16 * 1024 * 1024;

/// The blocks and their size in bytes.
type Held = (Arc<Vec<Value>>, usize);

#[derive(Default)]
struct Inner {
    by_id: HashMap<(String, String), Held>,
    order: VecDeque<(String, String)>,
    bytes: usize,
}

/// A handle: a clone is the same store (a stream outlives the call that began it).
#[derive(Clone, Default)]
pub(crate) struct Kept(Arc<Mutex<Inner>>);

/// The gateway's own.
pub(crate) fn shared() -> &'static Kept {
    static KEPT: OnceLock<Kept> = OnceLock::new();
    KEPT.get_or_init(Kept::default)
}

impl Kept {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keep `blocks` for each of `ids` of `grant`.
    pub(crate) fn put(&self, grant: &str, ids: &[String], blocks: Vec<Value>) {
        if blocks.is_empty() {
            return;
        }
        let size = blocks.iter().map(|b| b.to_string().len()).sum::<usize>();
        let blocks = Arc::new(blocks);
        let mut g = self.inner();
        for id in ids {
            let key = (grant.to_string(), id.clone());
            if let Some((_, old)) = g.by_id.insert(key.clone(), (blocks.clone(), size)) {
                g.bytes -= old;
                g.order.retain(|k| *k != key);
            }
            g.bytes += size;
            g.order.push_back(key);
        }
        while g.order.len() > MOST_ENTRIES || (g.bytes > MOST_BYTES && g.order.len() > 1) {
            let Some(oldest) = g.order.pop_front() else { break };
            if let Some((_, n)) = g.by_id.remove(&oldest) {
                g.bytes -= n;
            }
        }
    }

    /// Forget what is kept for each of `ids` of `grant` (a chat whose kept blocks the API would not take).
    pub(crate) fn forget(&self, grant: &str, ids: &[String]) {
        let mut g = self.inner();
        for id in ids {
            let key = (grant.to_string(), id.clone());
            if let Some((_, n)) = g.by_id.remove(&key) {
                g.bytes -= n;
                g.order.retain(|k| *k != key);
            }
        }
    }

    pub(crate) fn get(&self, grant: &str, id: &str) -> Option<Vec<Value>> {
        self.inner().by_id.get(&(grant.to_string(), id.to_string())).map(|(b, _)| b.as_ref().clone())
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.inner().order.len()
    }
}
