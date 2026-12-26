"""What a careful worker does without being told (#1956): something whole stands early, nothing is called done that was
never tried, and the finished work is looked at once with fresh eyes.

Rules over words, no model in them. `plain_loop.PlainLoop` asks them for a mind that is `diligent`.
"""

from __future__ import annotations

import json
import re
from typing import Any, Dict, List, Sequence

# Measured on 98 runs of coding tasks with a model at home: where a run was solved, the file that was asked for was there by
# step 6 in all but one task and by step 11 in every one; of the runs that failed a third never wrote it at all.
FIRST_STEPS, FIRST_SECONDS = 8, 240
AGAIN_STEPS, AGAIN_SECONDS, MOST_WORDS = 10, 300, 3

DESK = "[from the desktop, not the person] "
NOTHING_YET = DESK + "What was asked for is not there yet: "
NEVER_MADE = DESK + "You are ending, and this was asked for and never written: "
UNTRIED = (DESK + "By your own words this was not run. Try it for real before you end. What is missing for that can often be had without "
           "changing this machine for good: a virtual environment, a temporary folder, a small test program of your own. If it truly cannot "
           "be tried, say what you did to try.")
LAST_TRIAL = DESK + "That was the last trial. Say HOLDS or FAILS now, and after FAILS what you saw."

_LINK = re.compile(r"\w+://\S+")
_FILE = re.compile(r"(?<![\w:/.+-])(~?/?(?:[\w.+-]+/)*[\w][\w.+-]*\.(?:[a-z][a-z0-9]{0,5}|[A-Z]{1,4})|/(?:[\w.+-]+/)+[\w.+-]+)(?![\w/])")
_MAKES = re.compile(r"\b(?:creat|writ|sav|put|implement|produc|generat|output|build|install|call|nam|stor|plac|provid|mak)\w*", re.I)
_READS = re.compile(r"\b(?:read|reads|from|given|provided|using|uses?|input|reference|modify|like|existing|exists|contains?|inside|see)\b", re.I)
_WRITES = re.compile(r">|\btee\b|\bcp\b|\bmv\b|\binstall\b|\bsed -i|\s-o\s|open\(|write|touch|\"(?:content|new|text)\"")
_MISSING = re.compile(r"no such file|not found|cannot|can't|does not exist", re.I)
_UNTRIED = re.compile(
    r"\b(?:could|can|was|am|were)(?: not|n[’']t) (?:be |able to |actually |fully )*(?:run|test|verif|execut|compil|try|check)\w*"
    r"|\bunable to (?:run|test|verify|execute|compile|try)\w*|\bby inspection\b|\b(?:un|not (?:been |yet )?)tested\b"
    r"|\bwithout (?:being able to |actually )?(?:run|test|execut)\w*|\bno (?:python|compiler|interpreter|runtime)\b", re.I)


# A web address is no file: "example.com" in a request is not to be written.
_SITE = re.compile(r"[\w-]+(?:\.[\w-]+)*\.(?:com|org|net|io|dev|app|ai|edu|gov|info|co|in|uk|de|eu|fr)", re.I)
# Its last words wait for the person: a question, or a word that says so.
_WAITING = re.compile(r"\?|\b(?:tell|let) me (?:which|what|whether|where|when|how)\b|\bwhich (?:one|of (?:the|them|these)) (?:do|should|would)\b"
                      r"|\bplease (?:choose|confirm|pick|decide|say|approve)\b|\b(?:i'll|i will|i am|i'm) wait(?:ing)?\b|\bwaiting for (?:you|your)\b"
                      r"|\b(?:shall|should|may) i\b", re.I)


def waits(words: str) -> bool:
    """Whether its last words leave the next step to the person."""
    return bool(_WAITING.search(words.strip()[-240:]))


def works_with_files(calls: Sequence[str]) -> bool:
    """Whether this turn is work with commands or files, and not an everyday request: by the names of the tools it called."""
    return any(name.startswith("run_") or name == "change_file" for name in calls)


def asked_files(request: str) -> List[str]:
    """The files the request asks to be made, four at most: a name right after a word of making in its sentence, and not after
    one of reading ("convert a.cbl", "from data.csv")."""
    text = _LINK.sub(" ", request)
    found: List[str] = []
    for m in _FILE.finditer(text):
        near = re.split(r"(?<=[.!?:])\s|\n\s*\n", text[max(0, m.start() - 90):m.start()])[-1]
        makes = [x.start() for x in _MAKES.finditer(near)]
        reads = [x.start() for x in _READS.finditer(near)]
        name = m.group(1).rstrip(".")
        if makes and (not reads or makes[-1] > reads[-1]) and name not in found and not _SITE.fullmatch(name):
            found.append(name)
    return found[:4]


def makes(arguments: str, names: Sequence[str]) -> bool:
    """Whether this call writes one of them, as far as its arguments tell."""
    return bool(_WRITES.search(arguments)) and any(n.rsplit("/", 1)[-1] in arguments for n in names)


def there_before(names: Sequence[str], arguments: str, result: str) -> List[str]:
    """Those of them a look around lists (`ls`, `find`): they were there before the work, so they are not what is to be made."""
    listed = {line.split()[-1].rstrip("*").rsplit("/", 1)[-1] for line in result.splitlines() if line.strip() and not _MISSING.search(line)}
    return [n for n in names if n.rsplit("/", 1)[-1] in listed and n.rsplit("/", 1)[-1] not in arguments]


def changes_files(name: str, arguments: str) -> bool:
    """Whether this call makes or changes a file of any name."""
    return name == "change_file" or (name.startswith("run_") and bool(re.search(
        r"(?<![0-9&])>{1,2}\s*(?!/dev/|&|/tmp/)[\w~/.$\"']|\btee\s+(?!/dev|/tmp)|\bsed -i|\bpatch\b|\bgit (?:commit|merge|rebase|cherry-pick|am)\b|"
        r"\bmake\b|\s-o\s+(?!/tmp|/dev)|\b(?:cp|mv|install)\s", arguments)))


def says_untried(words: str) -> bool:
    """Whether its last words own that the thing was never run."""
    return bool(_UNTRIED.search(words[-1500:]))


def _how_long(seconds: float) -> str:
    minutes = int(seconds // 60)
    return "a minute" if minutes <= 1 else "%d minutes" % minutes


def nothing_yet(names: Sequence[str], steps: int, seconds: float) -> str:
    return (NOTHING_YET + ", ".join(names) + ". This is step %d, %s in. Write a first whole version of it now, simple, with your best guess "
            "where you are unsure, so that something stands. Try it, and then make it better." % (steps, _how_long(seconds)))


def never_made(names: Sequence[str]) -> str:
    return (NEVER_MADE + ", ".join(names) + ". Write the best version you can now, even if it is not complete, and say what it lacks. "
            "If it is there under another name, say so.")


# ── fresh eyes ──────────────────────────────────────────────────────────

LOOK_STEPS = 10
LOOK_THINKS = 1500
HOLDS, FAILS = "HOLDS", "FAILS"


# What the second look is asked, after the request itself. It never sees the work being done, only what was asked and where to look.
LOOK = (DESK + "Someone has just finished the work asked for above and believes it is right. You did not see how. Try to prove them wrong, by "
        "running it, not by reading it: first exactly what was asked, then the cases it says or implies that are easy to forget (more than the "
        "limit, none, the wrong order, interrupted half way, another folder, the second time). Join your trials in few commands. Work in a "
        "temporary folder: change nothing of theirs. When you have one real failure, or have tried what matters, end with one line that begins "
        + HOLDS + " or " + FAILS + ", and after " + FAILS + " the command, what came out and what was asked for.")
STARTS = (NOTHING_YET, NEVER_MADE, UNTRIED, LAST_TRIAL, LOOK)


def finding(words: str) -> str:
    """What the second look found wrong, or "" when it holds or did not come to a word."""
    at = max(words.rfind(FAILS), words.rfind("**" + FAILS))
    if at < 0 or words.rfind(HOLDS) > at:
        return ""
    return words[at:].strip(" *\n")[:1500]


def touched(calls: Sequence[Dict[str, Any]], names: Sequence[str]) -> List[str]:
    """The files to look at: those asked for, and the paths of the file tool, as data: a name can hold anything."""
    found = list(names)
    for call in calls:
        try:
            path = json.loads(call["function"]["arguments"]).get("path")
        except (ValueError, KeyError, AttributeError, TypeError, RecursionError):
            continue
        if isinstance(path, str) and call["function"].get("name") == "change_file" and path not in found:
            found.append(path)
    return [f for f in found if len(f) <= 200 and f.isprintable()][:8]
