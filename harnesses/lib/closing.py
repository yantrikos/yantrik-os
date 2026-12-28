"""STUB (tests first, #2066): the new shape of the API, inert."""
from typing import NamedTuple


class Outcome(NamedTuple):
    text: str
    why: str
    act: str = ""

    def log(self):
        return "closing: goes on (%s)" % self.why


class Ledger:
    def record(self, calls, told, refused=False):
        pass


def close(calls, told, finishing, ledger, words="", clear=True, refused=False, now=None):
    return Outcome("", "stub")


def enabled(env=None):
    import os
    return (os.environ if env is None else env).get("YANTRIK_MIND_CLOSING", "1").strip() != "0"


def with_field(schemas):
    return schemas


def take_out(calls):
    return calls, set()
