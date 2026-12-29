//! A chat handed over from a mind that does not mark what it recalls (#2111, 1a): its answers stay on the screen, with no sentence about
//! it, until New chat. What that mind said is in the chat, and nothing marked it. Kept by the id of the chat (a New chat is a new id), 256
//! at most (past it the oldest is forgotten).

use std::sync::Mutex;

const MOST: usize = 256;

static UNMARKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn unmarked() -> std::sync::MutexGuard<'static, Vec<String>> {
    UNMARKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The chat `chat` was handed over from a mind that does (`from_marks_recall`) or does not mark what it recalls: the old engine, the
/// built-in companion, and every mind that did not say so when it attached do not.
pub fn handed_over(from_marks_recall: bool, chat: &str) {
    let mut list = unmarked();
    if !from_marks_recall && !list.iter().any(|c| c == chat) {
        if list.len() >= MOST {
            list.remove(0);
        }
        list.push(chat.to_string());
    }
}

/// Whether this chat holds what a mind that marks nothing said.
pub fn is_unmarked(chat: &str) -> bool {
    unmarked().iter().any(|c| c == chat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_from_a_mind_that_marks_nothing_is_unmarked_until_a_new_chat_and_the_way_back_too() {
        // DeepSeek (no marks) to Yantrik Mind: the chat Yantrik Mind answers in is unmarked.
        handed_over(false, "chat-ym-1");
        assert!(is_unmarked("chat-ym-1"));
        // New chat is a new id.
        assert!(!is_unmarked("chat-ym-2"));
        // Yantrik Mind (marks) to DeepSeek and back: a mind that marks hands over a chat that stays marked.
        handed_over(true, "chat-ym-3");
        assert!(!is_unmarked("chat-ym-3"));
        // The way back from DeepSeek to Yantrik Mind is unmarked again, in the chat it lands in.
        handed_over(false, "chat-ym-3");
        assert!(is_unmarked("chat-ym-3"));
    }

    #[test]
    fn the_list_is_bounded() {
        for n in 0..(MOST + 10) {
            handed_over(false, &format!("chat-bound-{n}"));
        }
        assert!(unmarked().len() <= MOST && is_unmarked(&format!("chat-bound-{}", MOST + 9)));
    }
}
