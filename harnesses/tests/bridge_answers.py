"""What the bridge tells a mind of an act, made by the bridge's own code (#2066): `yos act` prints the shell's reply, `yos-mcp`
filters it (`answer_of`). Nothing here is copied from what such an answer looks like; the shell's reply is the only thing given."""

import contextlib
import importlib.util
import io
from importlib.machinery import SourceFileLoader
from pathlib import Path

DEPLOY = Path(__file__).resolve().parents[2] / "deploy" / "yantrik-os"
_LOADED = {}


def _load(name):
    if name not in _LOADED:
        loader = SourceFileLoader("bridge_answers_" + name.replace("-", "_"), str(DEPLOY / name))
        spec = importlib.util.spec_from_loader(loader.name, loader)
        module = importlib.util.module_from_spec(spec)
        loader.exec_module(module)
        _LOADED[name] = module
    return _LOADED[name]


def told(app, action, result=None, summary="Done", settled=True, shown=None, args=()):
    """The text of `os_act` for `app.action` when the shell replied with `result` (and `shown` at the top of its reply, if given)."""
    yos, bridge = _load("yos"), _load("yos-mcp")
    reply = {"summary": summary, "accepted": True, "settled": settled, "revision": "3f"}
    if result is not None:
        reply["result"] = result
    if shown is not None:
        reply["shown"] = shown
    saved = yos.start_framework_app, yos.declared_types, yos.request
    yos.start_framework_app, yos.declared_types, yos.request = (lambda *a, **k: None, lambda *a, **k: {}, lambda *a, **k: reply)
    out = io.StringIO()
    try:
        with contextlib.redirect_stdout(out):
            yos.cmd_act([app, action] + list(args))
    finally:
        yos.start_framework_app, yos.declared_types, yos.request = saved
    return bridge.answer_of(bridge.surface_name(app), action, out.getvalue())
