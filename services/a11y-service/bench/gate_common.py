"""What the gate's modules share."""


class Skip(Exception):
    """A check that cannot run here: printed as SKIP with why."""


def is_gap(e):
    return e["kind"] == "gap"


def shape(events):
    """The evidence for an event: its kind and the last digits of its at_ms (ms, mod 100 s)."""
    return [f"{e['kind']}@{e['at_ms'] % 100000}" for e in events]
