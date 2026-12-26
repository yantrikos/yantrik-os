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

MOST_READ = 12_000     # of a request: what is asked for stands in its first pages, and a pasted log is not searched for it
DESK = "[from the desktop, not the person] "
NOTHING_YET = DESK + "What was asked for is not there yet: "
NEVER_MADE = DESK + "You are ending, and this was asked for and never written: "
UNTRIED = (DESK + "By your own words this was not run. Try it for real before you end. What is missing for that can often be had without "
           "changing this machine for good: a virtual environment, a temporary folder, a small test program of your own. If it truly cannot "
           "be tried, say what you did to try.")
LAST_TRIAL = DESK + "That was the last trial. Say HOLDS or FAILS now, and after FAILS what you saw."

_LINK = re.compile(r"\b[a-z][a-z0-9+.-]{1,12}://\S+", re.I)
_FILE = re.compile(r"(?<![\w:/.+-])(~?/?(?:[\w.+-]+/)*[\w][\w.+-]*\.(?:[a-z][a-z0-9]{0,5}|[A-Z]{1,4})|/(?:[\w.+-]+/)+[\w.+-]+)(?![\w/])")
# An order to make something stands at the beginning of a clause ("..., and save it as x"): "the installer put x there",
# "the stored x" and "the output of x" are none. Or it is said that the thing is to be.
_CLAUSE = (r"(?:^|[,;:(]\s*|\b(?:and|then|to|please|you|now|also|first|finally|next|just|instead|should|must|will|or|by)\s+)"
           r"(?:please\s+|then\s+|also\s+|just\s+)?")
_MAKES = re.compile(_CLAUSE + r"(?:create|write|rewrite|save|put|implement|produce|generate|output|build|install|store|place|make|export|name|"
                    r"call|construct|design|develop|draw|render|add|creating|writing|saving|putting|producing|generating)\b"
                    r"|\b(?:should|must|shall|will|needs? to|has to|have to|is to|are to) be (?:\w+ )?(?:created|written|saved|put|produced|"
                    r"generated|installed|stored|placed|made|compiled|called|named|located|in|at)\b", re.I)
# Of these the first name is what it is made from: only what follows a "to" or an "as" is to be made.
_TURNS = re.compile(_CLAUSE + r"(?:convert|compile|translate|port|turn|rename|copy|move|print|record|dump|extract)\b(?=.*\b(?:to|into|as)\s+\W*$)", re.I | re.S)
# A question, or an order that is about a file and not for one.
_ASKS = re.compile(r"^\W*(?:is|are|was|were|does|do|did|has|have|had|can|could|would|will|which|what|what's|whats|where|where's|who|whose|why|how|"
                   r"when|find|search|look|show|open|read|list|delete|remove|tell|explain|summari[sz]e|check|count|compare|describe|rename|move|"
                   r"print|cat|view|display)\b", re.I)
_ENDS = re.compile(r"(?<=[.!?])\s+|\n\s*\n|\n\s*[-*\d]")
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
_WAITING = re.compile(
    r"\?|\b(?:tell|let|show|give|send) me (?!know if\b)(?:know )?(?:the|your|a|which|what|whether|where|when|how|who)\b"
    r"|\bwhich (?:one|of (?:the|them|these)) (?:do|should|would)\b"
    r"|\bplease (?:choose|confirm|pick|decide|say|approve|provide|tell|send|give|enter|type|share|specify|let)\b"
    r"|\b(?:i'll|i will|i am|i'm) wait(?:ing)?\b|\bwaiting for (?:you|your)\b|\b(?:shall|should|may) i\b"
    r"|\bi (?:still )?need (?:the|your|a|an|you)\b|\bsay (?:yes|no|so|the word|when)\b|\b(?:to|before i|and i(?:'ll| will)) (?:go on|continue|proceed)\b", re.I)


def waits(words: str) -> bool:
    """Whether its last words leave the next step to the person."""
    return bool(_WAITING.search(words.strip()[-240:]))


def works_with_files(calls: Sequence[str]) -> bool:
    """Whether this turn is work with commands or files, and not an everyday request: by the names of the tools it called."""
    return any(name.startswith("run_") or name == "change_file" for name in calls)


def asked_files(request: str) -> List[str]:
    """The files the request asks to be made, four at most: a name right after a word of making in its sentence, and not after
    one of reading ("convert a.cbl", "from data.csv")."""
    text = _LINK.sub(" ", request[:MOST_READ])
    found: List[str] = []
    for m in _FILE.finditer(text):
        # Its sentence, so far as it goes: what it opens with, and whether it ends as a question.
        begins = max([e.end() for e in _ENDS.finditer(text, max(0, m.start() - 600), m.start())] or [max(0, m.start() - 600)])
        ends = _ENDS.search(text, m.end())
        sentence = text[begins:ends.start() if ends else m.end() + 300]
        if sentence.rstrip().endswith("?") or _ASKS.match(sentence):
            continue
        near = text[max(begins, m.start() - 160):m.start()].lstrip()
        makes = [x.start() for x in _MAKES.finditer(near)] + [x.start() for x in _TURNS.finditer(near)]
        reads = [x.start() for x in _READS.finditer(near)]
        name = m.group(1).rstrip(".")
        if makes and (not reads or max(makes) > reads[-1]) and name not in found and not _SITE.fullmatch(name):
            found.append(name)
    return found[:4]


def makes(arguments: str, names: Sequence[str]) -> bool:
    """Whether this call writes one of them, as far as its arguments tell."""
    return bool(_WRITES.search(arguments)) and any(n.rsplit("/", 1)[-1] in arguments for n in names)


def was_read(names: Sequence[str], arguments: str, result: str) -> List[str]:
    """Those of them this command named and found: a file that can be read is there already."""
    if _MISSING.search(result) or re.match(r"exit code (?!0\b)", result):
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
