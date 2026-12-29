//! New chat: the fence, and whether the mind has been told (#2128).
//!
//! The desktop forgets a chat at once; the mind forgets it when it has answered `/new`. If the desktop ends between the two, the mind
//! still knows the old chat, so the old chat's private reads must still count, and `/new` must be sent again before the next word.
//! What is owed is kept with the fence, in the agent's file.

use super::*;

impl Store {
    /// The person started a new conversation: what every mind has said so far stays in its history, and none of it is handed over to the
    /// next mind spoken to. `/new` is owed to `active`, the agent of the mind that is answering, and to every other mind whose chat has
    /// said something since the last New chat: it may be away, or not the one that is chosen now, and would come back with the old chat.
    /// `by_press`: the person pressed for it. Until a mind confirms it (`new_confirmed`) it is owed, after a start of the shell too, and it is
    /// told before its next word (`launch::tell_owed_new`).
    pub fn new_conversation(&mut self, active: Option<&AgentId>, by_press: bool) {
        let spoke = |a: &&Agent| a.meta.id.conversation() == AgentId::MAIN && a.turns.last().is_some_and(|t| t.n > self.fence(&a.meta.id) || self.unfenced.contains(&a.meta.id));
        let told: BTreeSet<AgentId> = self.agents.iter().filter(spoke).map(|a| a.meta.id.clone()).chain(self.owed.keys().cloned()).chain(active.cloned()).collect();
        for id in told {
            *self.owed.entry(id).or_insert(false) |= by_press;
        }
        self.fence = self.agents.iter().filter_map(|a| Some((a.meta.id.clone(), a.turns.last()?.n))).collect();
        self.unfenced.clear();
        // The fence is kept with the turns, so that a start of the shell reads it back: every file is written again.
        self.dirty.extend(self.agents.iter().map(|a| a.meta.id.clone()));
        self.revision += 1;
    }

    /// Whether the mind of `id` has not confirmed the `/new` of the last New chat: `Some(true)` when the person pressed for it.
    pub fn new_owed(&self, id: &AgentId) -> Option<bool> {
        self.owed.get(id).copied()
    }

    /// The mind of `id` answered `/new`. Says what was owed: `Some(true)` is the signal that the old chat's private reads go now, and
    /// not before.
    pub fn new_confirmed(&mut self, id: &AgentId) -> Option<bool> {
        let by_press = self.owed.remove(id)?;
        self.dirty.insert(id.clone());
        self.revision += 1;
        Some(by_press)
    }

    /// Whether the saved question `key` of `id` was asked at or before the last New chat. It is not picked up again after a start of the
    /// shell: nothing of the old chat lands in the new one.
    pub fn saved_behind_fence(&self, id: &AgentId, key: &str) -> bool {
        self.agent(id).and_then(|a| a.meta.submission.as_ref()).is_some_and(|(n, saved)| saved == key && *n <= self.fence(id))
    }
}
