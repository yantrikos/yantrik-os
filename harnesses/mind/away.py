"""A turn the person asks from their phone (#2211): what the Mind is told of it, which tools it has, and what it read.

The desktop holds such a turn to reading at every door, whatever this file says. Here the Mind is kept from trying, so that it answers at
once instead of being refused, and the desktop is told at the end all that was read: an answer goes to the phone only when it was told, and
only when all of it may leave the computer (`phone::chat` in the shell). What is not told for certain counts as read.
"""

from __future__ import annotations

from typing import Any, Dict, List, Optional, Tuple

# The tools it has: the ones that look. Named by what may be used, so that a tool added tomorrow is not among them.
TOOLS = ("os_describe", "os_act", "memory_recall")
# Apps that are not described from here: what they show stays on the computer, and every answer after it would too.
CLOSED = ("", "email", "mail", "shell", "browser", "terminal", "vault")

FIRST = ("[from the desktop, not the person] They write from their phone. Answer in a few short sentences of plain text: no table, no heading, "
         "no more than five lines of a list. You only look things up. Only when they ask you to make, change, open, send or run something, or for mail or "
         "the web, say in one sentence that it has to wait until they are at the computer. "
         "Look with os_act: `calendar` events_between from, to, `notes` read_notes query, "
         "`shell` files_find words, files_list path, files_look path, time_in city. For the weather: os_describe `weather`. For what they told you: memory_recall. "
         "Describe no other app: an answer after that stays on the computer.")
# How it is at this moment, in every turn: what an earlier one said of it is still in the chat, and a model went on by that.
UNLOCKED = "Their computer is not locked: everything above may be looked at."
LOCKED = "Their computer is locked. Open to you, look there as always: %s. Shut, do not try: %s. Asked about what is shut, your whole answer is its sentence, word for word:"
NOW = "This is how it is now; what was said earlier about it no longer counts."
# What the desktop calls it, and what the Mind looks with.
LOOKS = {"calendar": "`calendar`", "notes": "`notes`", "weather": "`weather`", "memory": "memory_recall",
         "files": "files_find, files_list, files_look", "clock": "time_in"}
AGAIN = "[from the desktop, not the person] Again from their phone: a short answer, and only looking."

NO_TOOL = ("REFUSED — nothing was run. refused: this was asked from their phone, where you only look things up, and %s is not for that. "
           "Say in one sentence that it has to wait until they are at the computer.")

SHUT = "REFUSED — nothing was run. refused: their computer is locked. Your whole answer about this is, word for word: %s"

# How the bridge begins an answer that came from no app: turned away before anything ran. Any other answer, an error too, can hold an app's words.
_NOTHING_READ = ("REFUSED — nothing was run.", "REFUSED — not done.")
# The most reads that are told. Past it the desktop is told of one that it does not know, and nothing more goes out of this chat.
MOST = 60
UNTOLD = "more_than_was_told"


def before(text: str, first: bool, locked: Optional[Dict[str, Any]]) -> str:
    return "%s\n%s\n\n%s" % (FIRST if first else AGAIN, now(locked), text)


def now(locked: Optional[Dict[str, Any]]) -> str:
    """Whether the screen is locked at this moment, and what is open and what is shut to this turn then."""
    if locked is None:
        return UNLOCKED + " " + NOW
    names = [", ".join(LOOKS.get(thing, thing) for thing in part) or "nothing" for part in (locked["open"], sorted(locked["shut"]))]
    return "\n".join([LOCKED % tuple(names)] + ["- %s: %s" % (LOOKS.get(thing, thing), locked["shut"][thing]) for thing in sorted(locked["shut"])] + [NOW])


def locked_of(origin: Dict[str, Any]) -> Optional[Dict[str, Any]]:
    """What the desktop says of the lock with this turn (protocol.rs `Locked`), or None: the screen is not locked. What cannot be read of it
    is open to nobody."""
    locked = origin.get("locked")
    if locked is None:
        return None
    part = locked if isinstance(locked, dict) else {}
    given, shut = part.get("open"), part.get("shut")
    return {"open": [thing for thing in given if isinstance(thing, str)] if isinstance(given, list) else [],
            "shut": {thing: say for thing, say in shut.items() if isinstance(thing, str) and isinstance(say, str)} if isinstance(shut, dict) else {}}


def refusal(name: str, arguments: Optional[Dict[str, Any]], locked: Optional[Dict[str, Any]]) -> Optional[str]:
    """Why this call is not made from a phone, or None."""
    if name not in TOOLS:
        return NO_TOOL % name
    say = (locked or {"shut": {}})["shut"].get(thing_of(name, arguments))
    if say:
        return SHUT % say
    if name == "os_describe" and app_of(arguments) in CLOSED:
        return NO_TOOL % ("a look at " + (app_of(arguments) or "the desktop"))
    return None


def thing_of(name: str, arguments: Optional[Dict[str, Any]]) -> str:
    """What a call looks at, as the desktop names it among what the lock shuts."""
    if name == "memory_recall":
        return "memory"
    app, action = app_of(arguments), (arguments or {}).get("action")
    if name == "os_act" and app == "shell" and isinstance(action, str):
        action = action.strip().lower()
        return "files" if action.startswith("files_") else "clock" if action == "time_in" else app
    return app


def app_of(arguments: Optional[Dict[str, Any]]) -> str:
    app = (arguments or {}).get("app")
    app = app.strip().lower() if isinstance(app, str) else ""
    return app[4:] if app.startswith("app-") else app


class Reads:
    """What one turn has read, by name. `locked`: what it may under the lock (`locked_of`)."""

    def __init__(self, locked: Optional[Dict[str, Any]] = None) -> None:
        self.locked = locked
        self._seen: List[Tuple[str, str]] = []

    def note(self, name: str, app: str = "") -> None:
        read = (name, app) if len(self._seen) < MOST else (UNTOLD, "")
        if read not in self._seen:
            self._seen.append(read)

    def after(self, name: str, app: str, answer: Any) -> None:
        """A call of the desktop's was answered: a read, unless it was turned away before anything ran."""
        if not (isinstance(answer, str) and answer.startswith(_NOTHING_READ)):
            self.note(name, app)

    def told(self) -> List[Dict[str, str]]:
        return [dict({"name": name}, **({"app": app} if app else {})) for name, app in self._seen]
