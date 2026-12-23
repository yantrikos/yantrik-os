"""Which desktop turn a model request of Hermes belongs to (#1888).

The gateway used to tell a turn's own request from a helper's by how its text ends. Hermes puts
recalled memory after the person's words, and the reset preface puts them after a colon, so that guess
fails for Hermes. Instead the plugin registers Hermes's own `llm_request` middleware (called in
`agent/turn_api_request.py`, in the agent's own turn loop only, with `platform`, `session_id` and
`turn_id`) and adds one header to the request: `X-Yantrik-Run: <desktop turn id>`.

The header is a label and nothing more. The gateway counts it only when that run is the harness's own,
grants nothing by it, does not send it on to the provider and does not log it. A sub-agent has a
session of its own and gets no label. Anything that goes wrong here leaves the request as it was.
"""

import logging
import weakref
from typing import Any, Callable, Dict, Optional

logger = logging.getLogger(__name__)

HEADER = "X-Yantrik-Run"
PLATFORM = "yantrik"

_adapter: Optional["weakref.ref"] = None


def bind(adapter: Any) -> None:
    """The adapter whose running turns are labelled. One per Hermes process."""
    global _adapter
    _adapter = weakref.ref(adapter)


def _bound() -> Any:
    return _adapter() if _adapter is not None else None


def _session_of_this_turn() -> "tuple[str, str]":
    """The gateway's session key and session id of the turn this request is made in."""
    from gateway.session_context import get_session_env

    return (str(get_session_env("HERMES_SESSION_KEY") or ""), str(get_session_env("HERMES_SESSION_ID") or ""))


def run_label(session_id: str, platform: str, adapter: Any = None, session_of: Callable = _session_of_this_turn) -> Optional[str]:
    """The label for a request of `session_id`, or None when it is not the desktop turn's own."""
    if platform != PLATFORM or not session_id:
        return None
    adapter = adapter if adapter is not None else _bound()
    if adapter is None:
        return None
    key, gateway_session = session_of()
    # A sub-agent runs in the parent's task, so it sees the parent's session; its own id differs.
    if not key or gateway_session != session_id:
        return None
    run = adapter.run_for_session(key)
    return run if run and run.isdigit() else None


def llm_request(request: Any = None, platform: str = "", session_id: str = "", **_: Any) -> Optional[Dict[str, Any]]:
    """Hermes's `llm_request` middleware: the request, with the run's label in its extra headers."""
    try:
        if not isinstance(request, dict):
            return None
        run = run_label(str(session_id or ""), str(platform or ""))
        if run is None:
            return None
        headers = dict(request.get("extra_headers") or {})
        headers[HEADER] = run
        return {"request": dict(request, extra_headers=headers)}
    except Exception:
        logger.debug("[yantrik] could not label a request", exc_info=True)
        return None
