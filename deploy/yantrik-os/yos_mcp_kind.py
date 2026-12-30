"""What an action DOES (read, make, change, send, delete), as the bridge reads it (#1576).

The kind is declared once, on the action (`Action::kind` in `yantrik-ipc-contracts`), published in the app's `describe`
and printed by `yos describe --for-act` as one line, `kinds: name=kind, ...`, after `take_backs:`. The shell's
`Modes::decide` and the bridge's `guard_act` both read that line's source; neither keeps a list of kinds. What each kind
does in Ask me first is `make_list::asks_by_kind` in Rust, and `by_kind` here; `kind-vectors.json` holds
the two to one answer.

An app on the shell's published `kinds_not_declared` list is left to its grade. For every other app an action with no
kind, or a word this OS does not define, is a `change`: the rule fails closed.
"""

import json
import re

KINDS = ("read", "make", "change", "send", "delete")


def facts(stdout):
    """`(take_backs, kinds, surface)` from `yos describe --for-act`: the names on the last `take_backs:` line, the
    `kinds:` line as `{action: kind}` (`None` when the app printed none), and the id the app publishes (`surface:`, last
    line), which is the name every check compares: `container-manager` is `containers` here as it is in the shell."""
    said = re.findall(r"^take_backs: (.*)$", stdout or "", re.M)
    take_backs = {n.strip() for n in said[-1].split(",") if n.strip()} if said else set()
    line = re.findall(r"^kinds: (.*)$", stdout or "", re.M)
    kinds = dict(p.strip().split("=", 1) for p in line[-1].split(",") if "=" in p) if line else None
    ids = re.findall(r"^surface: (.*)$", stdout or "", re.M)
    return take_backs, kinds, (ids[-1].strip() if ids else "")


def by_kind(kinds, app, action, makes, unbacked, state):
    """Does Ask me first put a card up for `app.action` by its kind? ; `makes` the listed makes
    (`MAKES_IF_UNREAD`); `unbacked` whether a listed make's app publishes no take-back for it (`unbacked_make`); `state`
    the shell's, whose `mind_mode.kinds_not_declared` names the apps still under the old rule (`NOT_YET_DECLARED`). An app
    on that list is left to its grade. For any other app an action with no kind is a `change`, and so is the answer when
    the list could not be read: nothing is assumed to be exempt."""
    listed = ((state or {}).get("mind_mode") or {}).get("kinds_not_declared")
    if app in (listed if isinstance(listed, list) else ()):
        return False
    kind = (kinds or {}).get(action, "change")
    if kind == "read":
        return False
    if kind == "make":
        return not (any((a, x) == (app, action) for a, x, _ in makes) and not unbacked)
    return True


def raised(stdout):
    """`{action: (types, grade)}` from the `raised:` lines of `yos describe --for-act`: calls of the action that name a file of
    one of `types` in any argument are graded `grade` (`Action::raised_for_types`, #2153). The line is
    `raised: <action>=<type,type>;<grade>`, one per action."""
    table = {}
    for line in re.findall(r"^raised: (.*)$", stdout or "", re.M):
        action, _, rest = line.partition("=")
        parts = rest.split(";")
        if action.strip() and len(parts) == 2:
            table[action.strip()] = (tuple(t for t in parts[0].split(",") if t), parts[1].strip())
    return table


def _names(value, types):
    """Whether `value`, or anything in it, names a file of one of `types`: the slashes, spaces and dots at its end taken off,
    case aside. Text that holds a list or an object is read as one (what `sent_args` makes of a list)."""
    if isinstance(value, str):
        if value.lstrip()[:1] in ("[", "{"):
            try:
                if _names(json.loads(value), types):
                    return True
            except ValueError:
                pass
        name = re.sub(r"[/.\s]+$", "", value).strip().lower()
        return any(name.endswith(t) for t in types)
    if isinstance(value, dict):
        value = list(value.values())
    return isinstance(value, list) and any(_names(v, types) for v in value)


def raised_call(table, action, args):
    """Whether this call names a file of a type the action raises."""
    declared = (table or {}).get(action)
    return bool(declared and _names(args if isinstance(args, (dict, list, str)) else None, declared[0]))


def raised_level(table, action, args, level, ladder=("safe", "standard", "sensitive", "dangerous")):
    """The grade of this call: `level`, or the raised grade where the call names a file of a raising type in any argument.
    Only ever higher; a grade this OS does not define raises nothing."""
    if not raised_call(table, action, args):
        return level
    to = table[action][1]
    return to if to in ladder and level in ladder and ladder.index(to) > ladder.index(level) else level


def raised_purpose(table, action, args, purpose, sentence="What it is given may leave this machine."):
    """The purpose of this call: a call that names a page also says what it is given may leave the machine, as the shell's
    `Action::description_for_call` does; a call that names a picture or a PDF does not."""
    if not raised_call(table, action, args) or sentence.lower() in (purpose or "").lower():
        return purpose
    return ((purpose or "").rstrip() + " " + sentence).strip()
