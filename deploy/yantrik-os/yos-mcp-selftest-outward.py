#!/usr/bin/env python3
"""Outward acts ask by effect (#164): the bridge's side of the rule.

    python3 deploy/yantrik-os/yos-mcp-selftest-outward.py

The shell's gate is the guard (`always_asked.rs`, with its own tests). This file checks what the
bridge hands the taint: only the named silent set is not outbound, and an action nobody named is
outbound (it fails closed). Command output taints too, as a second message and never the guard.
"""
import importlib.util
import os
import re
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


def check(name, ok, detail=None):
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

# #1666: on the mind door the bridge raises no card and takes no approval id: it hands the whole mail
# to the shell's `send_mail_asked`, which asks the person and sends after their Allow.
import subprocess
asked, ran = [], []
saved = (mcp.guard_act, mcp.run_yos, os.environ.get("YANTRIK_MIND_RUN"))
mcp.guard_act = lambda a: asked.append(a) or (None, None, None, "grant-x")
mcp.run_yos = lambda argv, timeout, **kw: ran.append((argv, timeout, kw)) or subprocess.CompletedProcess(argv, 0, "sent", "")
os.environ["YANTRIK_MIND_RUN"] = "/run/yantrik/mind"
try:
    answer, failed = mcp.run_tool({"name": "os_act", "argv": lambda a: ["act", a["app"], a["action"], "args=" + str(a["args"])], "timeout": 5},
                                  {"app": "shell", "action": "send_mail", "args": dict(base, to=["a@b.example", "c@d.example"])})
finally:
    mcp.guard_act, mcp.run_yos = saved[0], saved[1]
    if saved[2] is None:
        os.environ.pop("YANTRIK_MIND_RUN", None)
    else:
        os.environ["YANTRIK_MIND_RUN"] = saved[2]
check("on the door, the bridge asks for no approval itself", not asked)
argv, timeout, kw = ran[0] if ran else ([], 0, {})
import json as _json
check("on the door, the call is the shell's send_mail_asked and not `yos send-mail`", "send_mail_asked" in argv and "send-mail" not in argv)
check("on the door, the mail goes by `--args-stdin` and no key=value rides beside it",
      "--args-stdin" in argv and not [a for a in argv[argv.index("--args-stdin") + 1:] if "=" in a])
sent = _json.loads(kw.get("input") or "{}")
check("on the door, the mail is on stdin, whole, as one object", sent.get("body") == base["body"] and sent.get("to") == "a@b.example, c@d.example"
      and sent.get("subject") == base["subject"] and sent.get("account") == base["account"], sent)
secrets = [base["body"], base["subject"], "a@b.example", "c@d.example"]
check("on the door, no field, address or body text is in the child's argv", not any(t in " ".join(argv) for t in secrets), argv)
check("on the door, none of it is in the child's environment", not any(t in " ".join(map(str, mcp.yos_env().values())) for t in secrets))
check("on the door, no approval id is taken or given", "approval_id" not in " ".join(argv) and "--grant" not in argv and "approval_id" not in sent)
check("on the door, the call is given the card's whole life to answer in", timeout >= 200)
check("on the door, what comes back is the shell's answer", answer == "sent" and not failed)
check("the bridge's wire form is the mail, whole", mcp.mail_wire(mcp.mail_request(dict(base))[0])["body"] == base["body"])

# #1672 C: the shell's whole send (card 125 s + service 90 s) is shorter than what yos waits, which is
# shorter than what the bridge waits, so a mail never goes out after the Mind was told it failed.
yos_wait = float(re.search(r'"send_mail_asked": (\d+)', yos_src).group(1))
check("yos waits for the whole send, plus its margin, and the bridge waits longer still",
      yos_wait >= 215 and yos_wait + 20 < mcp.MAIL_ASKED_TIMEOUT)

sys.exit(1 if FAILED else 0)
