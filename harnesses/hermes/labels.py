"""Which desktop turn a model request of Hermes belongs to (#1888).

The gateway used to tell a turn's own request from a helper's by how its text ends. Hermes puts
recalled memory after the person's words, and the reset preface puts them after a colon, so that guess
fails for Hermes. Instead the plugin registers Hermes's own `llm_request` middleware (called in
`agent/turn_api_request.py`, in the agent's own turn loop only) and adds one header to the request:
`X-Yantrik-Run: <desktop turn id>.<attempt>`.

The adapter puts that mark in the message's own source (`source.message_id`), and Hermes binds it for
every message it works on, as HERMES_SESSION_MESSAGE_ID, in a context variable of that message's task.
So it is right from the second message of a chat on, when Hermes takes the agent from its cache, and
for two chats at once. (Hermes's session id is not: it is empty for a cached agent.)

The header is a label and nothing more. The gateway counts it only when that run is the harness's own,
grants nothing by it, does not send it on to the provider and does not log it. A sub-agent runs as
another platform and gets none. Anything that goes wrong here leaves the request as it was.
"""

import logging
import re
import weakref
from typing import Any, Callable, Dict, Optional

from .gateway_model import _is_loopback_http

logger = logging.getLogger(__name__)

HEADER = "X-Yantrik-Run"
PLATFORM = "yantrik"
_MARK = re.compile(r"[0-9]{1,20}(\.[0-9]{1,9})?")

_adapter: Optional["weakref.ref"] = None


def bind(adapter: Any) -> None:
    """The adapter whose turns are labelled. One per Hermes process."""
    global _adapter
    _adapter = weakref.ref(adapter)


def mark(turn_id: Any, generation: Optional[int]) -> Optional[str]:
    """`<turn>.<attempt>`, `<turn>` for a desktop without attempts, None for an id that is no number."""
    said = str(turn_id) if generation is None else "%s.%d" % (turn_id, generation)
    return said if _MARK.fullmatch(said) else None


def _message_of_this_task() -> str:
    from gateway.session_context import get_session_env

    return str(get_session_env("HERMES_SESSION_MESSAGE_ID") or "")


def run_label(platform: str, base_url: str, message_of: Callable[[], str] = _message_of_this_task) -> Optional[str]:
    """The label for a request, or None when it is not a desktop turn's own, or does not go to this
    machine's gateway (Hermes may call another account itself, and that is told nothing)."""
    if platform != PLATFORM or not _is_loopback_http(base_url):
        return None
    said = message_of()
    if not _MARK.fullmatch(said):
        return None
    adapter = _adapter() if _adapter is not None else None
    # A run that asked a question goes on in the turn that answered it.
    return adapter.label_now(said) if adapter is not None else said


def llm_request(request: Any = None, platform: str = "", base_url: str = "", **_: Any) -> Optional[Dict[str, Any]]:
    """Hermes's `llm_request` middleware: the request, with the run's label in its extra headers."""
    try:
        if not isinstance(request, dict):
            return None
        run = run_label(str(platform or ""), str(base_url or ""))
        if run is None:
            return None
        headers = dict(request.get("extra_headers") or {})
        headers[HEADER] = run
        return {"request": dict(request, extra_headers=headers)}
    except Exception:
        logger.debug("[yantrik] could not label a request", exc_info=True)
        return None
