"""Which files does a request ask to be made? (#1956)

A sentence counts only when it opens as an order and the name in it is what is made, or where it goes. Everything else is left
out: a question, a fault that is told, a quotation, a list of what was done, "write tests for main.py". A missed order is a
small loss, a request read wrongly could cost the person a file. The sentences it was made against are in
`tests/test_orders.py`, most of them written to trap it.
"""

from __future__ import annotations

import re
from typing import List

MOST_READ = 12_000      # of a request: what is asked for stands in its first pages

_LINK = re.compile(r"\b[a-z][a-z0-9+.-]{1,12}://\S+", re.I)
_CODE = re.compile(r"```.*?(?:```|\Z)", re.S)
_KINDS = (
    "txt|md|rst|csv|tsv|json|jsonl|yaml|yml|toml|ini|conf|cfg|xml|html|htm|css|scss|js|mjs|jsx|ts|tsx|py|ipynb|sh|bash|c|h|cc|cpp|hpp|rs|go|"
    "java|kt|swift|rb|php|pl|lua|r|sql|tex|svg|png|jpg|jpeg|gif|pdf|docx|xlsx|pptx|odt|ods|ics|log|dat|bin|red|vim|cbl|asm|s|v|vo|hs|ml|scm|"
    "ex|exs|jl|m|proto|service|diff|patch|out|stl|pov|ppm|wav|mp3")
_NAME = (r"[`'\"*]*(?P<n>(?:~?/)?(?:[\w.+-]+/)*[\w][\w.+-]*\.(?:" + _KINDS + r")|(?:~?/)(?:[\w.+-]+/)*bin/[\w+-]+)(?![\w/-]|\.\w)")
# Names of things that only look like files.
_THINGS = re.compile(r"(?:node|next|nuxt|vue|react|angular|express|three|d3|p5|ember|backbone|chart|moment|nest|deno|bun|electron|alpine|socket|"
                     r"discord|ext)\.js", re.I)

_LEAD = (r"^\W*(?:(?:ok(?:ay)?|now|then|next|first|second|third|finally|also|and|so|please|just)\b[,:]?\s+)*"
         r"(?:(?:your (?:task|job|goal) is to|you (?:must|should|need to|have to|are to)|i (?:want|need) you to|i(?:'d| would) like you to)\s+)?")
_ANY = (r"(?:read|take|use|convert|translate|compile|port|turn|look|find|get|fetch|download|sort|merge|solve|compute|calculate|count|parse|"
        r"extract|export|render|draw|record|dump|copy|list|collect|analy[sz]e|go|run|check|fix|recover|call|write|create|make|generate|produce|"
        r"implement|re-implement|build|design|develop|save|put|store|place|output|print|install|i need|i want|i'd like)")
_FILE = r"(?:file|script|note|page|document|module|program|class|report|test)"
_OBJECT = (r"(?:me\s+|us\s+)?(?:(?:a|an|the|one|new|short|small|simple|single|empty|little|first|text|python|shell|bash|c|rust|html|json|web)\s+)*"
           r"(?:" + _FILE + r"\s+)?(?:(?:called|named)\s+)?")
_WHERE = r"(?:to|into|as|called|named)\s+(?:(?:a|the|this|that)\s+)?(?:new\s+)?(?:file\s+)?(?:(?:called|named)\s+)?"
_IN = r"(?:in|at)\s+(?:(?:a|the)\s+)?(?:new\s+)?(?:file\s+)?(?:(?:called|named)\s+)?"
_FEW = r"(?:[\w'()/-]+,?\s+){0,16}?"
_IT = r"(?:it|them|this|that|the\s+(?:\w+\s+){1,3}?|your\s+\w+|all)"
_FORMS = [re.compile(p, re.I) for p in (
    # write plan.md; create a file called x.py
    _LEAD + r"(?:write|create|generate|produce|implement)\s+" + _OBJECT + _NAME,
    _LEAD + r"make\s+(?:me\s+)?(?:a|an|the)\s+(?:\w+\s+){0,2}" + _FILE + r"\s+(?:(?:called|named)\s+)?" + _NAME,
    # write me a single file in x; create a new script located at x
    _LEAD + r"(?:write|create|make|generate|produce|implement)\s+" + _FEW + _FILE + r"\s+(?:located\s+)?(?:in|at)\s+" + _NAME,
    # write the best move to x; implement an interpreter called x (and not: create a shortcut to x)
    _LEAD + r"(?:write|save|put|store|place|export|install)\s+" + _FEW + _WHERE + _NAME,
    _LEAD + r"(?:create|make|generate|produce|implement|build|design|develop)\s+" + _FEW + r"(?:called|named)\s+" + _NAME,
    _LEAD + r"(?:save|put|store|place|implement)\s+" + _IT + r"\s*" + _IN + _NAME,
    # call your program x
    _LEAD + r"(?:call|name)\s+(?:it|this|(?:your|the)\s+(?:\w+\s+)?" + _FILE + r")\s+" + _NAME,
    # read data.csv, add up the sales and write the total to x; ... and put it in a file called x
    _LEAD + _ANY + r"\b[^\"“:?]*?\b(?:write|save|put|store|place|export|output|print|record|dump|render|draw|convert|translate|compile|turn|install)\s+"
                   r"(?:[\w'-]+\s+){0,8}?" + _WHERE + _NAME,
    _LEAD + _ANY + r"\b[^\"“:?]*?\b(?:write|save|put|store|place|implement)\s+" + _IT + r"\s*" + _IN + _NAME,
    _LEAD + _ANY + r"\b[^\"“:?]*?\b(?:write|create|make|generate|produce)\s+(?:a|an|the|one)\s+(?:\w+\s+){0,3}?" + _FILE + r"\s+(?:located\s+)?(?:in|at|called|named)\s+" + _NAME,
    # your solution must be in x
    _LEAD + r"(?:the|your|its?)\s+(?:final\s+)?(?:result|output|answer|solution|script|code|program|report|file)s?\s+(?:should|must|shall|needs? to|"
            r"has to|have to|is to|are to)\s+be\s+(?:\w+\s+)?(?:to|into|in|at|as)?\s*" + _NAME)]
# In the same sentence before the name, any of these and it is no order for it.
_VETO = re.compile(r"\b(?:not|never|no|without|avoid|instead|unless|fails?|failed|crash\w*|errors?|wrong|says?|said|tells?|told|tries|tried|"
                   r"forgot|wonder|whether|how|why|what|which|back|e\.g|i\.e|when|if)\b|n['’]t\b", re.I)
_AFTER = re.compile(r"\b(?:but|fails?|crash\w*|nothing|does)\b|^[`'\"*]*\s+(?:is|was|has|had|are|were)\b", re.I)
# "the change to config.yaml", "a link to readme.md": there the "to" belongs to the word before it.
_ABOUT = re.compile(r"\b(?:changes?|links?|shortcuts?|paths?|references?|pointers?|answers?|repl(?:y|ies)|access|updates?|fix(?:es)?|edits?|"
                    r"additions?|key|keys|introduction|alternatives?|next|close|similar|due|according|compared)\s+(?:to|into)\s+"
                    r"(?:(?:a|the|this|that)\s+)?(?:new\s+)?(?:file\s+)?[`'\"*]*$", re.I)
_AND = re.compile(r"^\s*[`'\"*]*\s*(?:,|and|,\s*and)\s+" + _NAME, re.I)
_ITEM = re.compile(r"\s*(?:[-*>]|\d+[.)])\s+")
# The line a list hangs on, when the list is what is to be done and not what was.
_TO_DO = re.compile(r"\b(?:you (?:need|have|are) to|please|your (?:task|job) is|do the following|i (?:need|want) you to|to do)\b[^.?!]*$", re.I)


def asked_files(request: str) -> List[str]:
    """The files the request asks to be made, four at most."""
    text = _CODE.sub(" ", _LINK.sub(" ", request[:MOST_READ]))
    found: List[str] = []
    to_do = False
    for line in text.split("\n"):
        item = _ITEM.match(line)
        if item and not to_do:
            continue                # a list may tell what was done
        if not item and line.strip():
            to_do = bool(_TO_DO.search(line))
        # Not after a number: "1. install node 2. create server.js" tells steps, in one line.
        for part in re.split(r"(?<=[^\d\s][.!?])\s+", line[item.end():] if item else line):
            for name in _in_sentence(part[:600]):
                if name not in found:
                    found.append(name)
    return found[:4]


def _in_sentence(part: str) -> List[str]:
    if not part.strip() or part.rstrip(" \"')!").endswith("?"):
        return []
    for form in _FORMS:
        m = form.search(part)
        if (m and not _VETO.search(part[:m.start("n")]) and not _ABOUT.search(part[:m.start("n")])
                and not _AFTER.search(part[m.end("n"):])):
            rest, names = part[m.end("n"):], [m.group("n")]
            while True:
                more = _AND.match(rest)
                if not more:
                    break
                names.append(more.group("n"))
                rest = rest[more.end("n"):]
            return [n for n in names if not _THINGS.fullmatch(n)]
    return []
