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
# The lead byte of a 3- or 4-byte UTF-8 character (0xE0-0xF4), then its continuation bytes. A
# 2-byte character is never repaired: its Latin-1 reading is also real text ("Ã©" quoted in an
# answer about encodings, "Ö’s"), and emoji, quotes and dashes are all 3 or 4 bytes.
_LATIN1 = re.compile("[à-ô][" + _CONT + "]{2,3}")


def _is_garbled_kind(ch: str) -> bool:
    """A character Hermes really garbles: punctuation, arrows and symbols, VS16, emoji. Anything
    else (CJK, say) is far likelier correct text such as "café’”" than a repaired character."""
    code = ord(ch)
    return 0x2000 <= code <= 0x206F or 0x2190 <= code <= 0x2BFF or code == 0xFE0F or code >= 0x1F000


def _byte_of(ch: str) -> int:
    code = ord(ch)
    return code if code < 0x100 else ch.encode("cp1252")[0]


def repair(text: str) -> str:
    """`text` with each 3- or 4-byte UTF-8 character that was read as Latin-1 put back."""

    def fix(match: "re.Match[str]") -> str:
        run = match.group(0)
        try:
            raw = bytes(_byte_of(ch) for ch in run)
        except (UnicodeEncodeError, IndexError):
            return run
        # The longest prefix that is one whole character; what is left is the original characters.
        for used in range(len(run), 2, -1):
            try:
                fixed = raw[:used].decode("utf-8")
            except UnicodeDecodeError:
                continue
            if not all(_is_garbled_kind(c) for c in fixed):
                return run
            return fixed + run[used:]
        return run

    return _LATIN1.sub(fix, text) if _LATIN1.search(text) else text


def _pictograph_end(line: str) -> int:
    """Where the pictograph that starts `line` ends (0 if it starts with none)."""
    i = len(line) - len(line.lstrip())
    start = i
    while i < len(line):
        ch = line[i]
        if ord(ch) >= 0x2190 and not ch.isalnum() and ch not in "—–‘’“”•…":
            i += 1
        else:
            break
    return i if i > start else 0


# Hermes's tool-progress line is a pictograph, a space, then the tool's own identifier at once, or
# "Reading skill <slug>" and nothing else. Words like "terminal:" or "process:" are ordinary in an
# answer and are never taken as progress.
_PROGRESS = re.compile(
    r"\s+(?:(?:mcp__\w+|tool_search|tool_describe|skill_view|skills_list|execute_code|session_search)\b"
    r"|Reading skill\s+[\w.]*[-_/][\w./-]*\W*$)"
)


def is_progress(line: str) -> bool:
    """Hermes's one-line tool progress: a pictograph, then a tool or skill identifier."""
    end = _pictograph_end(line)
    return bool(end) and bool(_PROGRESS.match(line, end))


def clean(text: str) -> str:
    """`text` as the answer: decoded right, and without Hermes's progress lines."""
    text = repair(text)
    if not any(is_progress(line) for line in text.splitlines()):
        return text
    kept = [line for line in text.splitlines(keepends=True) if not is_progress(line)]
    return "".join(kept).lstrip("\n")
