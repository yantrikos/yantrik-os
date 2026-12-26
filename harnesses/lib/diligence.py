"""What a careful worker does without being told (#1956): something whole stands early, nothing is called done that was
never tried, and the finished work is looked at once with fresh eyes. Which files a request asks for: `orders.asked_files`.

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
# The request was read by a rule, and a rule can be wrong: a wrong reading must cost a sentence and never a file.
UNLESS = "If it is there already, or they never asked for it, change nothing and say so."
UNTRIED = (DESK + "By your own words this was not run. Try it before you end, only on a copy or on made-up data in a temporary folder. "
           "What is missing for that can often be had without changing this machine for good: a virtual environment, a small test program of "
           "your own. If trying it would delete, send or change something of theirs, do not, and say so; the same if it truly cannot be tried. If you asked them something, leave that to them.")
LAST_TRIAL = DESK + "That was the last trial. Say HOLDS or FAILS now, and after FAILS what you saw."

_WRITES = re.compile(r">|\btee\b|\bcp\b|\bmv\b|\binstall\b|\bsed -i|\s-o\s|open\(|write|touch|\"(?:content|new|text)\"")
_LEFT = re.compile(r"\b(?:already|exists?|is there|unchanged|untouched|as it (?:is|was)|did(?: not|n['’]t) (?:touch|change|write))\b", re.I)
_MISSING = re.compile(r"no such file|not found|cannot|can't|does not exist", re.I)
_UNTRIED = re.compile(
    r"\b(?:could|can|was|am|were)(?: not|n[’']t) (?:be |able to |actually |fully )*(?:run|test|verif|execut|compil|try|check)\w*"
    r"|\bunable to (?:run|test|verify|execute|compile|try)\w*|\bby inspection\b|\b(?:un|not (?:been |yet )?)tested\b"
    r"|\bwithout (?:being able to |actually )?(?:run|test|execut)\w*|\bno (?:python|compiler|interpreter|runtime)\b", re.I)


# Its last words wait for the person: a question, or a word that says so.
_WAITING = re.compile(
    r"\?|\b(?:tell|let|show|give|send) me (?!know if\b)(?:know )?(?:the|your|a|which|what|whether|where|when|how|who)\b"
    r"|\bwhich (?:one|of (?:the|them|these)) (?:do|should|would)\b"
    r"|\bplease (?:choose|confirm|pick|decide|say|approve|provide|tell|send|give|enter|type|share|specify|let)\b"
    r"|\b(?:i'll|i will|i am|i'm) wait(?:ing)?\b|\bwaiting for (?:you|your)\b|\b(?:shall|should|may) i\b"
    r"|\bi (?:still )?need (?:the|your|a|an|you)\b|\bsay (?:yes|no|so|the word|when)\b|\b(?:to|before i|and i(?:'ll| will)) (?:go on|continue|proceed)\b", re.I)


def waits(words: str) -> bool:
    """Whether its last words leave the next step to the person."""
    return bool(_WAITING.search(words.strip()[-240:]))


# A politeness at the end of finished work: more is offered, or help should it fail. Nothing waits for an answer to it.
_OFFER = re.compile(
    r"\bsay the word\b|\bjust (?:say|ask|tell me|let me know)\b|\bwould you like (?:a|an|another|more|some)\b|\bhappy to\b|\blet me know if\b"
    r"|\bif (?:you(?:['’]d| would)? (?:like|want|rather|prefer|need|run|see|hit|try|find)|(?:some|any)thing (?:fails|breaks|goes wrong)|it (?:fails|breaks))\b", re.I)
# And what only sounds like one: a choice, something they must give, or leave for a deed of its own. Whatever the deed is: a list of
# deeds missed the commonest question of all, "want me to go ahead?".
_ASKS = re.compile(
    r"\b(?:which|what|where|when|who|whose)\b(?! (?:you see|happens|it (?:says|prints)))|\bsay yes\b|\bgo ahead\b|\b(?:proceed|continue)\b"
    r"|\bme to\b|\b(?:that|if|rather|should|shall|may|can|could) i\b|\bi (?:can|could|may|should|do|did)\b|\bif (?:that|this|it) is (?:fine|ok|okay|all right)\b"
    r"|\bi(?:['’]ll| will) (?!fix|adjust|mend|help|explain|look)|\b(?:password|passphrase|(?:api |access )?key|token|code|login|permission)\b|\bplease (?:enter|give|send me the (?:pass|key|tok))", re.I)


def leaves_it_open(words: str) -> bool:
    """Whether finished work still waits for the person, its offers left out: whether to look at it a second time, or to have an
    untried thing tried. A sentence that asks for a yes, a choice or a secret is no offer, however politely it is put."""
    end = words.strip()[-240:]
    sentences = re.split(r"(?<=[.!?])\s+", end)
    return waits(" ".join(s for s in sentences if not _OFFER.search(s))) or any(_OFFER.search(s) and _ASKS.search(s) for s in sentences)


_PROGRAM = re.compile(r"[\w-]\.(?:py|js|mjs|ts|tsx|jsx|sh|bash|c|h|cc|cpp|rs|go|java|kt|rb|php|pl|lua|r|sql|hs|ml|jl|swift|v|asm|s)\b", re.I)


def is_a_program(calls: Sequence[Dict[str, Any]], names: Sequence[str]) -> bool:
    """Whether what was made or changed is a program: something that can be wrong however quickly it was written."""
    return any(_PROGRAM.search(n) for n in names) or any(_PROGRAM.search(str(c["function"].get("arguments"))) for c in calls)


def works_with_files(calls: Sequence[str]) -> bool:
    """Whether this turn is work with commands or files, and not an everyday request: by the names of the tools it called."""
    return any(name.startswith("run_") or name == "change_file" for name in calls)


def makes(arguments: str, names: Sequence[str]) -> bool:
    """Whether this call writes one of them, as far as its arguments tell."""
    return bool(_WRITES.search(arguments)) and any(n.rsplit("/", 1)[-1] in arguments for n in names)


def was_read(names: Sequence[str], arguments: str, result: str) -> List[str]:
    """Those of them this command named and found: a file that can be read is there already. A command that ended badly may have
    missed it; the text of a file that was read says nothing about that, whatever words are in it."""
    if re.match(r"(?:failed|refused|(?:the command finished: )?exit code (?!0\b))", result, re.I):
        return []
    return [n for n in names if n.rsplit("/", 1)[-1] in arguments]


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
            "where you are unsure, so that something stands. Try it, and then make it better. %s" % (steps, _how_long(seconds), UNLESS))


def never_made(names: Sequence[str]) -> str:
    return (NEVER_MADE + ", ".join(names) + ". Write the best version you can now, even if it is not complete, and say what it lacks. " + UNLESS)


def has_spoken_of(names: Sequence[str], words: str) -> bool:
    """Whether its last words say that one of them is there already, or was left as it is."""
    return bool(_LEFT.search(words)) and any(n.rsplit("/", 1)[-1] in words for n in names)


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
