"""What the desktop has to tell Hermes with a message (#1893).

The turn's context may carry `notes`: how things are now, "What's going on", a command that ended
after its call had returned. Pi has always put them in front of the person's message
(`Turn.notes_before` in harnesses/lib); Hermes dropped them. This folder is installed on its own,
without harnesses/lib, so the few lines stand here too, and a test holds the two to one wording.
"""

from __future__ import annotations

import json
from typing import Any


def notes_before(context: Any, text: str) -> str:
    """`text` with the context's notes in front of it, or `text` alone when there are none."""
    try:
        found = json.loads(context) if isinstance(context, str) and context else None
    except ValueError:
        return text
    notes = found.get("notes") if isinstance(found, dict) else None
    if not isinstance(notes, list):
        return text
    said = [str(note).strip() for note in notes if str(note).strip()]
    if not said:
        return text
    listed = "\n".join("- " + note.replace("\n", "\n  ") for note in said)
    return "[From the desktop, since your last turn:\n%s]\n\n%s" % (listed, text)
