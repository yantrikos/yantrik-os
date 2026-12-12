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
# These cases drive a bridge with no agent token against a fake desktop; the token gate (#1685)
# has its own cases in yos-mcp-selftest.py. Without this every outward case is refused at the gate.
mcp._TOKENLESS_ACT_FOR_TESTS = True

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
check("the bridge no longer runs `yos send-mail` or raises a mail card of its own: the shell asks (#1672)",
      'argv = [YOS, "send-mail"]' not in src and "mail_card(mail)" not in src.split("def run_tool")[1] and "approval_id=grant" not in src)
yos_src = open(os.path.join(HERE, "yos"), encoding="utf-8").read()
send_mail = yos_src.split("def cmd_send_mail(argv):")[1].split("\n# ── The browser")[0]
check("yos send-mail reads stdin and refuses an argument", "sys.stdin.read()" in send_mail and "if argv not in" in send_mail)
check("yos send-mail sends the agent token beside the params", 'params["agent_token"] = token' in send_mail)
check("the mail is in no environment variable of the child", "mail_input" in src and "env[" not in src.split("mail_input = json.dumps")[1][:200])

# #1666 / #1672: one mail action for a Mind. Whatever it calls it (`send_mail` or `send_mail_asked`), whatever spelling
# of the shell, on the door or off it, the bridge raises no card and takes no approval id: it hands the whole mail
# to the shell's `send_mail_asked` on stdin, which asks the person and sends after their Allow.
import json as _json
import subprocess


def mind_sends(name, app, door, args):
    asked, ran = [], []
    saved = (mcp.guard_act, mcp.run_yos, os.environ.get("YANTRIK_MIND_RUN"))
    mcp.guard_act = lambda a: asked.append(a) or (None, None, None, "grant-x")
    mcp.run_yos = lambda argv, timeout, **kw: ran.append((argv, timeout, kw)) or subprocess.CompletedProcess(argv, 0, "sent", "")
    if door:
        os.environ["YANTRIK_MIND_RUN"] = "/run/yantrik/mind"
    else:
        os.environ.pop("YANTRIK_MIND_RUN", None)
    try:
        # The generic act path's own argv builder: key=value pairs, which is what a mail must never ride on.
        answer, failed = mcp.run_tool(dict(mcp.BY_NAME["os_act"], timeout=5), {"app": app, "action": name, "args": args})
    finally:
        mcp.guard_act, mcp.run_yos = saved[0], saved[1]
        if saved[2] is None:
            os.environ.pop("YANTRIK_MIND_RUN", None)
        else:
            os.environ["YANTRIK_MIND_RUN"] = saved[2]
    return asked, ran, answer, failed


secrets = [base["body"], base["subject"], "a@b.example", "c@d.example"]
for name in ("send_mail", "send_mail_asked"):
    for app in ("shell", "app-shell", "Shell", "yantrik"):
        for door in (True, False):
            tag = "%s as %r, %s" % (name, app, "on the door" if door else "off the door")
            asked, ran, answer, failed = mind_sends(name, app, door, dict(base, to=["a@b.example", "c@d.example"]))
            argv, timeout, kw = ran[0] if ran else ([], 0, {})
            sent = _json.loads(kw.get("input") or "{}")
            check(tag + ": the bridge asks for no approval itself", not asked)
            check(tag + ": the call is `act shell send_mail_asked --args-stdin`, with no key=value beside it",
                  argv[1:2] == ["act"] and "send_mail_asked" in argv and "--args-stdin" in argv and "send-mail" not in argv
                  and not [a for a in argv[argv.index("--args-stdin") + 1:] if "=" in a] if argv else False)
            check(tag + ": the mail is on stdin, whole", sent.get("body") == base["body"] and sent.get("to") == "a@b.example, c@d.example"
                  and sent.get("subject") == base["subject"] and sent.get("account") == base["account"])
            check(tag + ": no field, address or body text is in argv or env",
                  not any(t in " ".join(argv) for t in secrets) and not any(t in " ".join(map(str, mcp.yos_env().values())) for t in secrets))
            check(tag + ": no approval id, no --grant", "approval_id" not in " ".join(argv) and "--grant" not in argv and "approval_id" not in sent)
            check(tag + ": given the whole life of the card", timeout >= 200)
            check(tag + ": the answer is the shell's", answer == "sent" and not failed)

# The exact call that failed on VM 541 (ux15b): the generic act, `send_mail_asked`, the arguments as key=value text
# a model writes. It reaches the stand-in with --args-stdin, not a refused argv.
asked, ran, answer, failed = mind_sends("send_mail_asked", "shell", True, _json.dumps(
    {"account": base["account"], "to": "a@b.example", "subject": "ux15b step seven", "body": "hello from the gate"}))
argv, timeout, kw = ran[0] if ran else ([], 0, {})
check("the call that failed on the machine reaches `yos` with --args-stdin and the mail on stdin",
      "--args-stdin" in argv and _json.loads(kw.get("input") or "{}").get("subject") == "ux15b step seven"
      and not any("ux15b" in a or "hello from the gate" in a for a in argv), (argv, answer))

# The catalogue a Mind reads: one mail action, with its fields, said to ask the person; no second form.
catalogue = (
    "  act: open_app(name)  [safe, settles now]\n       Opens.\n         name: text\n"
    "  act: send_mail(account?, to?)  [sensitive, settles now]\n       Question; cannot be undone.\n         account?: text\n"
    "  act: send_mail_asked(account, to, subject, body)  [safe, settles now]\n       Asks the person with a card.\n         account: text\n         to: text\n"
    "  act: zap()  [safe, settles now]\n")
one = mcp.one_mail_action(catalogue)
check("the catalogue lists one mail action, named send_mail, with the fields of the asking one",
      one.count("act: send_mail") == 1 and "send_mail_asked" not in one and "act: send_mail(account, to, subject, body)" in one
      and "Asks the person with a card." in one and "Question; cannot be undone." not in one and "act: zap()" in one and "act: open_app(name)" in one)

# Every client in the repo that turns a Mind's act into a `yos` call goes through this bridge: none builds its own `yos act`.
import glob
direct = []
for path in glob.glob(os.path.join(os.path.dirname(os.path.dirname(HERE)), "harnesses", "**", "*"), recursive=True):
    if not path.endswith((".py", ".ts", ".js")) or "/tests/" in path or "__pycache__" in path:
        continue
    text = open(path, encoding="utf-8", errors="replace").read()
    if re.search(r"""["']yos["']\s*,\s*["']act["']|\byos act\b.*subprocess|subprocess.*\byos act\b""", text):
        direct.append(path)
check("no harness builds its own `yos act`: they all call the bridge's os_act", not direct, direct)
check("the bridge's wire form is the mail, whole", mcp.mail_wire(mcp.mail_request(dict(base))[0])["body"] == base["body"])

# #1672 C: the shell's whole send (card 125 s + service 90 s) is shorter than what yos waits, which is
# shorter than what the bridge waits, so a mail never goes out after the Mind was told it failed.
yos_wait = float(re.search(r'"send_mail_asked": (\d+)', yos_src).group(1))
check("yos waits for the whole send, plus its margin, and the bridge waits longer still",
      yos_wait >= 215 and yos_wait + 20 < mcp.MAIL_ASKED_TIMEOUT)

sys.exit(1 if FAILED else 0)
