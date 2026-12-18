#!/usr/bin/env python3
"""A CLI coding agent attached with "Give it the desktop's tools" acts as itself (#1791).

    python3 deploy/yantrik-os/yos-mcp-selftest-attached-cli.py

The bridge reads the identity from the file named by YANTRIK_AGENT_TOKEN_FILE (0600, the agent's
own config dir) at start and before each call. With no press there is no file: an act is refused
with the #1685 sentence. After Take back the file is gone: the next act is refused again.
"""
import importlib.util
import os
import subprocess
import sys
import tempfile
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        failed.append(name)


def load(env):
    os.environ.pop("YANTRIK_AGENT_TOKEN", None)
    os.environ.update(env)
    loader = SourceFileLoader("yosmcp_attached", os.path.join(HERE, "yos-mcp"))
    spec = importlib.util.spec_from_loader("yosmcp_attached", loader)
    mod = importlib.util.module_from_spec(spec)
    loader.exec_module(mod)
    return mod


sent = []


def fake_run(argv, **kw):
    fd = kw.get("env", {}).get("YANTRIK_AGENT_TOKEN_FD")
    token = None
    if fd:
        # The token travels on a pipe the child inherits, never in its environment.
        token = os.read(int(fd), 512).decode()
    sent.append((argv, token, dict(kw.get("env", {}))))
    return subprocess.CompletedProcess(argv, 0, "{}", "")


tmp = tempfile.mkdtemp()
tokfile = os.path.join(tmp, "yantrik-agent-token")
ACT = ["yos", "act", "notes", "list"]
subprocess.run = fake_run

# No press: no file. The act is refused with the sentence and nothing is sent.
mcp = load({"YANTRIK_AGENT_TOKEN_FILE": tokfile})
r = mcp.run_yos(ACT, 5)
check("no press: refused with the sentence", r.returncode == 1 and r.stderr == mcp.NOT_ATTACHED, r)
check("and nothing was sent", sent == [], sent)

# The press: the shell minted a token and wrote the file.
with open(os.open(tokfile, os.O_WRONLY | os.O_CREAT, 0o600), "w") as f:
    f.write("tok-codex-1")
mcp.refresh_agent_token()
r = mcp.run_yos(ACT, 5)
check("pressed: the act is sent", r.returncode == 0 and len(sent) == 1, r)
check("carrying the minted token, by pipe", sent and sent[0][1] == "tok-codex-1", sent)
check("never in the environment", sent and not any("tok-codex-1" in str(v) for v in sent[0][2].values()))
check("the file's path is not passed on to yos", sent and "YANTRIK_AGENT_TOKEN_FILE" not in sent[0][2])
check("the token is scrubbed from anything returned", mcp.scrub("x tok-codex-1 y") == "x [agent token] y")

# A file others can read is not believed.
os.chmod(tokfile, 0o644)
mcp.refresh_agent_token()
check("a world-readable identity file is no token", mcp.AGENT_TOKEN == "", mcp.AGENT_TOKEN)
os.chmod(tokfile, 0o600)

# A link is not followed.
link = os.path.join(tmp, "link")
os.symlink(tokfile, link)
check("a symlink is no token", mcp.read_token_file(link) == "")

# Take back: the file is deleted. The very next act is refused.
os.remove(tokfile)
sent.clear()
mcp.refresh_agent_token()
r = mcp.run_yos(ACT, 5)
check("after Take back: refused with the sentence", r.returncode == 1 and r.stderr == mcp.NOT_ATTACHED, r)
check("and nothing was sent", sent == [], sent)

# Reads still work with no identity (yos ls and readings, as on the Mac mini).
r = mcp.run_yos(["yos", "ls"], 5)
check("a read still goes through with no identity", r.returncode == 0 and len(sent) == 1, r)

# show_to_person from an attached CLI agent: a card in Ask, none under Bypass (which writes it down).
def guard(mode, bridge):
    cards = []

    def ask(app_, action_, grade, purpose_, bound, requester, must_ask=False):
        cards.append((app_, action_))
        return True, "", "grant-1"

    mine = {k: getattr(bridge, k) for k in ("shell_state", "mind_mode", "machine_ceiling", "standing_rules",
            "action_detail", "carries_private", "ask_the_person", "shell_call")}
    bridge.shell_state = lambda: {"mind_mode": {"kinds_not_declared": ["shell"]}}
    bridge.mind_mode = lambda state: (mode, [])
    bridge.machine_ceiling = lambda state: "dangerous"
    bridge.standing_rules = lambda state: []
    bridge.action_detail = lambda a, b: ("safe", "Show an app to the person.")
    bridge.carries_private = lambda *a, **k: ""
    bridge.ask_the_person = ask
    bridge.shell_call = lambda name, payload, timeout=None: ({"status": "not_needed"}, None)
    try:
        out = bridge.guard_act({"app": "shell", "action": "show_to_person", "args": {"name": "system-monitor"}})
    finally:
        for k, v in mine.items():
            setattr(bridge, k, v)
    return out, cards


with open(os.open(tokfile, os.O_WRONLY | os.O_CREAT, 0o600), "w") as f:
    f.write("tok-codex-2")
cli = load({"YANTRIK_AGENT_TOKEN_FILE": tokfile})
(refusal, note, audit, grant), cards = guard("ask", cli)
check("Ask: an attached CLI agent's show raises a card", refusal is None and cards == [("shell", "show_to_person")] and grant == "grant-1", (refusal, cards))
(refusal, note, audit, grant), cards = guard("auto", cli)
check("Auto: still a card", len(cards) == 1, cards)
(refusal, note, audit, grant), cards = guard("bypass_all", cli)
check("Bypass: shown with no card, and written down", refusal is None and cards == [] and bool(audit), (refusal, cards, audit))

# A bridge that is no attached CLI agent (the person's own, or another harness's) is as it was: safe, no card.
plain = load({})
plain.AGENT_TOKEN = "tok-other"
(refusal, note, audit, grant), cards = guard("ask", plain)
check("a bridge with no identity file is unchanged: no card", refusal is None and cards == [], (refusal, cards))
sys.exit(1 if failed else 0)
