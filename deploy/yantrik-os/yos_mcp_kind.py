"""What an action DOES (read, make, change, send, delete), as the bridge reads it (#1576).

The kind is declared once, on the action (`Action::kind` in `yantrik-ipc-contracts`), published in the app's `describe`
and printed by `yos describe --for-act` as one line, `kinds: name=kind, ...`, after `take_backs:`. The shell's
`Modes::decide` and the bridge's `guard_act` both read that line's source; neither keeps a list of kinds. What each kind
does in Ask me first is `make_list::asks_by_kind` in Rust, and `by_kind` here; `kind-vectors.json` holds
the two to one answer.

A table that declares no kind on any action has not moved over yet and is left to its grade (`None`). In a table that
has, an action with no kind, or a word this OS does not define, is a `change`: the rule fails closed.
"""

import re

KINDS = ("read", "make", "change", "send", "delete")


def facts(stdout):
    """`(take_backs, kinds)` from `yos describe --for-act`: the names on the last `take_backs:` line, and the
    `kinds:` line as `{action: kind}`, or `None` when the app printed none (a table that declares no kind)."""
    said = re.findall(r"^take_backs: (.*)$", stdout or "", re.M)
    take_backs = {n.strip() for n in said[-1].split(",") if n.strip()} if said else set()
    line = re.findall(r"^kinds: (.*)$", stdout or "", re.M)
    kinds = dict(p.strip().split("=", 1) for p in line[-1].split(",") if "=" in p) if line else None
    return take_backs, kinds


def by_kind(kinds, app, action, makes, unbacked):
    """Does Ask me first put a card up for `app.action` by its kind? `kinds` is [`facts`]'s; `makes` the listed makes
    (`MAKES_IF_UNREAD`); `unbacked` whether a listed make's app publishes no take-back for it (`unbacked_make`)."""
    if kinds is None:
        return False
    kind = kinds.get(action, "change")
    if kind == "read":
        return False
    if kind == "make":
        return not (any((a, x) == (app, action) for a, x, _ in makes) and not unbacked)
    return True
