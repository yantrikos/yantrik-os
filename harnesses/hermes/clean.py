"""What Hermes's text is made fit to read before it is streamed as the answer (#1523).

Two things reached `conversation[].text` that are not the answer: Hermes's tool-progress lines
("📖 Reading skill yantrik-os-apps", "⚙️ mcp__yantrik_os__os_describe…"), and emoji whose UTF-8 bytes
had been read as Latin-1 ("ð\x9f\x93\x96", "âï¸"). The first are dropped here; the panel shows tool
use as its own steps. The second are repaired run by run, so text that is already right, or is a
mixture, is never touched. The gateway unit also names UTF-8 now (config/systemd), so the repair is
the second line of defence.
"""

from __future__ import annotations

import re

# The characters bytes 0x80-0x9f are in Windows-1252, which is what a "Latin-1" read often is.
_CP1252 = "".join(bytes([b]).decode("cp1252", "ignore") for b in range(0x80, 0xA0))
_CONT = "\u0080-¿" + re.escape(_CP1252)
_LATIN1 = re.compile("[Â-ô][" + _CONT + "]+")


def _bytes_of(run: str) -> bytes:
    out = bytearray()
    for ch in run:
        code = ord(ch)
        if code < 0x100:
            out.append(code)
        else:
            out.extend(ch.encode("cp1252"))
    return bytes(out)


def repair(text: str) -> str:
    """`text` with each run of UTF-8 read as Latin-1 turned back into what it was."""

    def fix(match: "re.Match[str]") -> str:
        run = match.group(0)
        try:
            raw = _bytes_of(run)
        except UnicodeEncodeError:
            return run
        # Take the longest prefix that is whole characters, so a run that swallowed a following
        # accented letter still repairs the emoji before it.
        for end in range(len(raw), 1, -1):
            try:
                fixed = raw[:end].decode("utf-8")
            except UnicodeDecodeError:
                continue
            return fixed + raw[end:].decode("latin-1")
        return run

    return _LATIN1.sub(fix, text) if _LATIN1.search(text) else text


# A tool or skill name, which is Hermes's internals: never part of an answer.
_TOOL = re.compile(
    r"mcp__\w+|\btool_search\b|\bReading skill\b|\bskill_view\b|\bskills_list\b|\bexecute_code\b"
    r"|\bsession_search\b|\bterminal:|\bprocess:|\bsearching tools\b",
    re.IGNORECASE,
)


def _starts_with_pictograph(line: str) -> bool:
    for ch in line.lstrip():
        code = ord(ch)
        return code >= 0x2190 and not ch.isalnum() and ch not in "—–‘’“”•…"
    return False


def is_progress(line: str) -> bool:
    """Hermes's one-line tool progress: a pictograph, then a tool or skill name."""
    return _starts_with_pictograph(line) and bool(_TOOL.search(line))


def clean(text: str) -> str:
    """`text` as the answer: decoded right, and without Hermes's progress lines."""
    text = repair(text)
    if not any(is_progress(line) for line in text.splitlines()):
        return text
    kept = [line for line in text.splitlines(keepends=True) if not is_progress(line)]
    return "".join(kept).lstrip("\n")
