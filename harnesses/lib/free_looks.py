"""Looking costs the person nothing, a command does (#2028).

Asked to clean up a folder, the Mind ran `ls` six times out of seven, and a card came up each time for what the desktop tells
without one. Saying so in its instructions did not change that; handing the command back does. That happens only where the desktop
says that it would ask, in `STEPS` steps of a request at most (after the names it wants the words, and took `cat` for them), and
never twice for one command: sent again, the person is asked as always.
"""

from __future__ import annotations

import re

HANDED_BACK = ("not run yet: a command needs their yes first, and looking does not. With os_act: app `shell`, files_look path gives "
               "the newest 40 entries with sizes, dates and previews or the first 40 lines of one text file, without opening tabs. files_list path gives the "
               "names in a folder (the first 60 and how many more), files_find words, path finds files by name; app `editor`, open path gives the words of a text file "
               "(each stays open there as a tab). Names are often enough to ask what they want. If none of these will do, send the same "
               "command again and they are asked.")
STEPS = 2
# What has a free way, and what may stand beside it: `du` or `grep` alone has none.
_LOOKS = {"ls", "cat", "head", "tail", "find", "tree", "less", "more"}
_BESIDE = {"cd", "pwd", "echo", "printf", "true", "for", "done", "sort", "du", "wc", "file", "stat", "xxd", "grep"}
_HARMLESS = re.compile(r"\d?>\s*/dev/null|\d>&\d")
_ELSEWHERE = re.compile(r"(?:^|[\s'\"=])/(?!home/)")            # the desktop's own ways stay in the home
_DOES_MORE = re.compile(r"[<>`]|\$\(|\s-(?:delete|exec|execdir|ok|okdir|fls|fprint\w*)\b")


def only_looks(command: object) -> bool:
    """Does this command line only show names or contents of files? When in doubt it does not, and runs as it always did."""
    if not isinstance(command, str):
        return False
    command = _HARMLESS.sub(" ", command)
    if _DOES_MORE.search(command) or _ELSEWHERE.search(command):
        return False
    looks, parts = False, re.split(r"([;&|\n]+)", command)
    for before, part in zip([""] + parts[1::2], parts[::2]):
        words = re.sub(r"^\s*(?:do|then)\s", "", part).split(None, 1)
        if words and words[0] not in _LOOKS and words[0] not in _BESIDE:
            return False
        if words and words[0] in _LOOKS and before.strip() != "|":       # `grep ... | head` looks at nothing itself
            looks = True
    return looks
