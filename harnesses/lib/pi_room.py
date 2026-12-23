"""Pi reads its models.json and settings.json at its start; the desktop rewrites them when the
model picked in the ask bar changes (#1402), and Pi, which runs with `--no-session`, keeps its
conversation only in its process, so it is never restarted for that. Between turns this sends it
`/yantrik-room` (extension/yantrik-room.ts), which makes the running Pi read them again."""

import json
import os
import threading
import time
from typing import Any, Callable, Dict, Optional, Tuple

COMMAND = "/yantrik-room"
# How long a turn waits for Pi to answer the command before going on without it.
WAIT = 20.0
FILES = ("models.json", "settings.json")


class RoomReload:
    def __init__(self, env: Dict[str, str], enabled: bool) -> None:
        home = env.get("HOME") or os.path.expanduser("~")
        self.dir = env.get("PI_CODING_AGENT_DIR") or os.path.join(home, ".pi", "agent")
        self.enabled = enabled
        self.loaded: Tuple[Any, ...] = ()
        self._asked: Optional[int] = None
        self._answered = threading.Event()

    def stamp(self) -> Tuple[Any, ...]:
        out = []
        for name in FILES:
            try:
                st = os.stat(os.path.join(self.dir, name))
                out.append((st.st_mtime_ns, st.st_size))
            except OSError:
                out.append(None)
        return tuple(out)

    def before_turn(self, was_alive: bool, send: Callable[[Dict[str, Any]], int],
                    log: Callable[[str], None]) -> None:
        """Pi is idle here: it was started just now (it read the files), or a turn ended."""
        now = self.stamp()
        if not was_alive or not self.enabled or now == self.loaded:
            self.loaded = now if not was_alive else self.loaded
            return
        # Taken before Pi reads, so a write during the reload shows again at the next turn.
        self.loaded = now
        self._answered.clear()
        self._asked = send({"type": "prompt", "message": COMMAND})
        if not self._answered.wait(WAIT):
            log("pi did not answer %s in %d seconds; this turn goes on" % (COMMAND, int(WAIT)))

    def saw(self, event: Dict[str, Any]) -> bool:
        """Pi's answer to the command, on Pi's reader thread: true when it was that one."""
        if event.get("type") == "response" and self._asked is not None and str(event.get("id")) == str(self._asked):
            self._answered.set()
            return True
        return False


class Idle:
    """RPC equivalent of Pi's isIdle. Never wait on the stdout reader."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._reply = threading.Event()
        self._id: Optional[int] = None
        self._idle = False

    def saw(self, event: Dict[str, Any]) -> bool:
        if event.get("type") != "response" or event.get("command") != "get_state":
            return False
        with self._lock:
            if self._id is not None and str(event.get("id")) == str(self._id):
                data = event.get("data") or {}
                self._idle = (event.get("success") is True and isinstance(data, dict)
                              and data.get("isStreaming") is False
                              and data.get("isCompacting") is False)
                self._reply.set()
        return True

    def wait(self, send: Callable[[Dict[str, Any]], int], cancelled: threading.Event,
             timeout: float) -> bool:
        deadline = time.monotonic() + timeout
        while not cancelled.is_set():
            if time.monotonic() >= deadline:
                raise RuntimeError("Pi did not become idle. Stop the turn or start a new chat.")
            with self._lock:
                self._reply.clear()
                self._id = send({"type": "get_state"})
            if self._reply.wait(0.5) and self._idle:
                return not cancelled.is_set()
            cancelled.wait(0.2)
        return False


# What a model call carries before the person's words (Pi's prompt, ours and every tool's schema:
# about 21,800 bytes at most, measured in test_pi_budget), the window assumed for a model whose
# size is not written down (the desktop's own, #1876), and the answer room assumed with it.
FIXED_TOKENS = 6000
UNKNOWN_WINDOW = 16384
UNKNOWN_ANSWER = 2048
CHARS_PER_TOKEN = 3


def chat_room(agent_dir: str, provider: str, model: str, message_chars: int, ceiling: int) -> int:
    """How many characters of the earlier chat a fresh Pi's first call can take (#1897): half of
    what is left of the model's window after the answer room, the fixed part of the call and the
    person's message, at three characters a token, and never more than `ceiling`. The window is
    the one the desktop wrote into Pi's models.json for the model (#1876); 16,384 when it is not
    there. Read each time, for the model picked now."""
    window, answer = UNKNOWN_WINDOW, UNKNOWN_ANSWER
    try:
        with open(os.path.join(agent_dir, "models.json"), encoding="utf-8") as handle:
            providers = json.load(handle).get("providers") or {}
        listed = []
        for name in ([provider] if provider in providers else []) + ["yantrik"]:
            models = (providers.get(name) or {}).get("models") or []
            listed += [m for m in models if isinstance(m, dict)
                       and (not model or m.get("id") == model or name == "yantrik" and len(models) == 1)]
            if listed:
                break
        sized = [m for m in listed if isinstance(m.get("contextWindow"), int) and m["contextWindow"] > 0]
        if sized:
            pick = min(sized, key=lambda m: m["contextWindow"])
            window = pick["contextWindow"]
            if isinstance(pick.get("maxTokens"), int) and pick["maxTokens"] > 0:
                answer = pick["maxTokens"]
    except (OSError, ValueError, AttributeError, TypeError):
        pass
    tokens = window - answer - FIXED_TOKENS - message_chars // CHARS_PER_TOKEN
    return max(0, min(ceiling, tokens // 2 * CHARS_PER_TOKEN))
