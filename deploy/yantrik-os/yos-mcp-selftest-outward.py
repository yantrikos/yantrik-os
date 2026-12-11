#!/usr/bin/env python3
"""Outward acts ask by effect (#164): the bridge's side of the rule.

    python3 deploy/yantrik-os/yos-mcp-selftest-outward.py

The shell's gate is the guard (`always_asked.rs`, with its own tests). This file checks what the
bridge hands the taint: only the named silent set is not outbound, and an action nobody named is
outbound (it fails closed). Command output taints too, as a second message and never the guard.
"""
import importlib.util
import os
import sys
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
os.environ.setdefault("YOS_MCP_NO_TAINT", "0")
loader = SourceFileLoader("yosmcp_outward", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_outward", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)

FAILED = []


def check(name, ok):
    print(("ok   " if ok else "FAIL ") + name)
    if not ok:
        FAILED.append(name)


def outbound(action, args=None):
    tool = {"name": "os_act"}
    call = {"app": "browser", "action": action, "args": args or {}}
    return mcp.outbound_of(tool, call)[0]


for action in sorted(mcp.BROWSER_SILENT):
    check("silent browser action %s is not outbound" % action, outbound(action) == "os_act")
for action in ("click", "type", "select", "dialog", "drag", "context_click", "commit", "forward",
               "reload", "switch_tab", "close_tab", "an_action_added_later"):
    check("browser %s is outbound: it asks" % action, outbound(action) == "web_type")
check("a key with no text is silent", outbound("press", {"key": "Enter"}) == "os_act")
check("a key with a letter is outbound", outbound("press", {"key": "s"}) == "web_type")
check("go is read as an address", outbound("go", {"url": "https://a.example/"}) == "web_go")

# ── A mail an agent sends (#1348 a): the card is the one the email service spends the grant on.
import json
vectors = json.load(open(os.path.join(HERE, "mail-card-vectors.json"), encoding="utf-8"))
for v in vectors["cards"]:
    mail, refusal = mcp.mail_request(dict(v["mail"]))
    check("mail %r is accepted" % v["mail"]["subject"], refusal is None and mail is not None)
    check("the bridge's card for %r is the contract's, byte for byte" % v["mail"]["subject"],
          mcp.mail_card(mail) == v["card"])
base = dict(vectors["cards"][0]["mail"])
for bad in vectors["refused_header_values"]:
    for key in ("subject", "account"):
        check("a control character %r in %s is refused, not cleaned" % (bad, key),
              mcp.mail_request(dict(base, **{key: bad}))[1] is not None)
    check("%r in in_reply_to is refused" % bad, mcp.mail_request(dict(base, in_reply_to=bad))[1] is not None)
    for key in ("to", "cc", "bcc"):
        check("%r in %s is refused" % (bad, key), mcp.mail_request(dict(base, **{key: ["a@b.example" + bad]}))[1] is not None)
for fine in vectors["accepted_header_values"]:
    check("%r is fine in a subject" % fine, mcp.mail_request(dict(base, subject=fine))[1] is None)
for good in vectors["accepted_addresses"]:
    check("%r is a bare address" % good, mcp.bare_address(good) is None and mcp.mail_request(dict(base, to=[good]))[1] is None)
for bad in vectors["refused_addresses"]:
    check("%r is not a bare address" % bad, mcp.bare_address(bad) is not None)
    for key in ("to", "cc", "bcc"):
        check("%r in %s is refused early" % (bad, key), mcp.mail_request(dict(base, **{key: [bad]}))[1] is not None)
check("no recipient is refused", mcp.mail_request(dict(base, to=[]))[1] is not None)
check("an unknown field is refused", mcp.mail_request(dict(base, attachments=["/etc/passwd"]))[1] is not None)
check("a string recipient is one recipient", mcp.mail_request(dict(base, to="a@b.example"))[0]["to"] == ["a@b.example"])
src = open(os.path.join(HERE, "yos-mcp"), encoding="utf-8").read()
check("send_mail goes to `yos send-mail` on STDIN with the id unspent, never argv or `--grant`",
      'argv = [YOS, "send-mail"]' in src and "mail_input = json.dumps(dict(mail, approval_id=grant))" in src
      and '{"input": mail_input}' in src and 'json.dumps(dict(mail, approval_id=grant))]' not in src)
yos_src = open(os.path.join(HERE, "yos"), encoding="utf-8").read()
send_mail = yos_src.split("def cmd_send_mail(argv):")[1].split("\n# ── The browser")[0]
check("yos send-mail reads stdin and refuses an argument", "sys.stdin.read()" in send_mail and "if argv not in" in send_mail)
check("yos send-mail sends the agent token beside the params", 'params["agent_token"] = token' in send_mail)
check("the mail is in no environment variable of the child", "mail_input" in src and "env[" not in src.split("mail_input = json.dumps")[1][:200])

# #1666: on the mind door the bridge asks nothing for a mail it cannot send.
asked = []
saved = (mcp.guard_act, os.environ.get("YANTRIK_MIND_RUN"))
mcp.guard_act = lambda a: asked.append(a) or (None, None, None, "grant-x")
os.environ["YANTRIK_MIND_RUN"] = "/run/yantrik/mind"
try:
    answer, failed = mcp.run_tool({"name": "os_act", "argv": lambda a: [], "timeout": 5},
                                  {"app": "shell", "action": "send_mail", "args": dict(base)})
finally:
    mcp.guard_act = saved[0]
    if saved[1] is None:
        os.environ.pop("YANTRIK_MIND_RUN", None)
    else:
        os.environ["YANTRIK_MIND_RUN"] = saved[1]
check("on the door, os_act shell.send_mail asks for no approval and says nothing was sent",
      not asked and "nothing was sent" in answer)
sys.exit(1 if FAILED else 0)
