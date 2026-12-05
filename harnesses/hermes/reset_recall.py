"""A reset never loses the thread silently (#1519).

When Hermes cannot make a conversation fit the model (a 413 it cannot compress away) it resets
the session and says "Session auto-reset ... could not be compressed further". The person was
told nothing they could act on, and "Please continue" then met a model with no memory of what
was going on.

Two things here, both in the adapter because it sees every message in and out:

- `plain_notice` says in plain words what happened, in place of Hermes's own text.
- `Thread` keeps the last few exchanges and, on the first message after a reset, `preface` puts
  the recent conversation (recalled from YantrikDB where it can be, else what this adapter saw)
  at the head of that message. The shell feeds it; the model is not left to think of recalling.
"""

from __future__ import annotations

from collections import deque
from typing import Callable, Deque, Optional, Tuple

# What Hermes says when it resets (the 4 Dec demo, Hermes on a 413).
RESET_MARKS = ("session auto-reset", "could not be compressed further", "compression attempt")

PLAIN_NOTICE = (
    "This conversation got too long for the model, so Hermes started a fresh session and the older "
    "turns were left behind. The most recent ones are passed along with your next message, so you "
    "can carry on from where you were."
)

KEEP_EXCHANGES = 6
EACH_CHARS = 600
HEADING = "Where we were before the session restarted (recent turns, oldest first):"


def is_reset_notice(text: str) -> bool:
    low = (text or "").lower()
    return any(mark in low for mark in RESET_MARKS)


def plain_notice(text: str) -> str:
    """What the person is told in place of Hermes's own reset text."""
    return PLAIN_NOTICE if is_reset_notice(text) else text


def _cut(text: str) -> str:
    text = " ".join((text or "").split())
    return text if len(text) <= EACH_CHARS else text[:EACH_CHARS].rstrip() + "…"


class Thread:
    """The recent conversation, and whether a reset is waiting to be made up for."""

    def __init__(self, recall: Optional[Callable[[str], str]] = None) -> None:
        self._seen: Deque[Tuple[str, str]] = deque(maxlen=KEEP_EXCHANGES * 2)
        self._recall = recall
        self.reset = False

    def heard(self, who: str, text: str) -> None:
        if (text or "").strip():
            self._seen.append((who, _cut(text)))

    def after_reset(self) -> None:
        self.reset = True

    def preface(self, message: str) -> str:
        """`message`, with the recent conversation ahead of it when a reset has just happened.
        The reset is made up for once: the next message after it, whatever it says."""
        if not self.reset:
            return message
        self.reset = False
        recalled = ""
        if self._recall is not None:
            try:
                query = " ".join(t for w, t in self._seen if w == "person")[-400:] or message
                recalled = (self._recall(query) or "").strip()
            except Exception:  # memory being down must not stop the turn
                recalled = ""
        lines = ["%s: %s" % (who, text) for who, text in self._seen]
        if recalled:
            lines.append("From memory: " + _cut(recalled))
        if not lines:
            return message
        return "%s\n%s\n\nNow the person says: %s" % (HEADING, "\n".join(lines), message)


def yantrikdb_recall(harness: str = "hermes", top_k: int = 5) -> Callable[[str], str]:
    """A `recall` over the harness's own YantrikDB file, through the same `yantrikdb-mcp` the install
    proves (harnesses/lib/proofs.py `remember_through_mcp`). Nothing is started until a reset needs
    it; where the library or the server is not there it recalls nothing, and the thread this adapter
    saw is still passed along."""

    def recall(query: str) -> str:
        try:
            from yantrik_harness import McpTools  # harnesses/lib, on the path where the install put it
            import proofs
        except ImportError:
            return ""
        tools = McpTools("Hermes reset recall", "1", command=[str(proofs.MEMORY_DIR / "bin" / "yantrikdb-mcp")],
                         env=proofs.mcp_env(harness), timeout=20, log=lambda _m: None)
        try:
            text, error = tools.call("recall", {"query": query, "top_k": top_k})
        finally:
            tools.close()
        return "" if error else text

    return recall
