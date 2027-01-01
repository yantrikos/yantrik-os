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
         "no more than five lines of a list. From here you only look things up. Nothing can be made, changed, opened, sent or run, no card can be "
         "raised, and mail and the web cannot be read: if they ask for that, say in one sentence that it has to wait until they are at the computer. "
         "Look with os_act: `calendar` events_between from, to, `notes` read_notes query, "
         "`shell` files_find words, files_list path, files_look path, time_in city. For the weather: os_describe `weather`. For what they told you: memory_recall. "
         "Describe no other app: an answer after that stays on the computer.")
LOCKED = ("Their computer is locked, and these are shut to you, so you do not try them. When they ask about one of them, your whole answer is the "
          "sentence beside it, word for word.")
AGAIN = "[from the desktop, not the person] Again from their phone: a short answer, and only looking."

NO_TOOL = ("REFUSED — nothing was run. refused: this was asked from their phone, where you only look things up, and %s is not for that. "
           "Say in one sentence that it has to wait until they are at the computer.")

SHUT = "REFUSED — nothing was run. refused: their computer is locked. Your whole answer about this is, word for word: %s"

# How the bridge begins an answer that came from no app: turned away before anything ran. Any other answer, an error too, can hold an app's words.
_NOTHING_READ = ("REFUSED — nothing was run.", "REFUSED — not done.")
# The most reads that are told. Past it the desktop is told of one that it does not know, and nothing more goes out of this chat.
MOST = 60
UNTOLD = "more_than_was_told"


def before(text: str, first: bool, shut: Dict[str, str]) -> str:
    told = FIRST if first else AGAIN
    if shut:
        told = "\n".join([told, LOCKED] + ["`%s`: %s" % (app, shut[app]) for app in sorted(shut)])
    return "%s\n\n%s" % (told, text)


def shut_of(origin: Dict[str, Any]) -> Dict[str, str]:
    """The apps the lock shuts to this turn, each with the desktop's sentence about it (protocol.rs `Origin::shut`)."""
    shut = origin.get("shut")
    return {app: say for app, say in shut.items() if isinstance(app, str) and isinstance(say, str)} if isinstance(shut, dict) else {}


def refusal(name: str, arguments: Optional[Dict[str, Any]], shut: Dict[str, str]) -> Optional[str]:
    """Why this call is not made from a phone, or None."""
    if name not in TOOLS:
        return NO_TOOL % name
    if app_of(arguments) in shut:
        return SHUT % shut[app_of(arguments)]
    if name == "os_describe" and app_of(arguments) in CLOSED:
        return NO_TOOL % ("a look at " + (app_of(arguments) or "the desktop"))
    return None


def app_of(arguments: Optional[Dict[str, Any]]) -> str:
    app = (arguments or {}).get("app")
    app = app.strip().lower() if isinstance(app, str) else ""
    return app[4:] if app.startswith("app-") else app


class Reads:
    """What one turn has read, by name. `shut`: what it may not (`shut_of`)."""

    def __init__(self, shut: Optional[Dict[str, str]] = None) -> None:
        self.shut = shut or {}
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
