"""STUB: the closing sentence with the act (#2066)."""
from __future__ import annotations

from typing import Any, Dict, List, NamedTuple, Optional

FIELD = "then_say"


class Outcome(NamedTuple):
    text: str
    how: str
    why: str


def enabled(env: Optional[Dict[str, str]] = None) -> bool:
    return True


def with_field(schemas: List[Dict[str, Any]]) -> List[Dict[str, Any]]:
    return schemas


def take_out(calls: List[Dict[str, str]]):
    return calls, {}


class Ledger:
    def record(self, *a: Any, **k: Any) -> None:
        pass


def close(calls, told, said, ledger, clear=True, refused=False, now=None) -> Outcome:
    return Outcome("", "dropped", "stub")
