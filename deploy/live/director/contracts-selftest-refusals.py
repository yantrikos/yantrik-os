#!/usr/bin/env python3
"""The contracts service's refusals, for real on a scratch socket (split from contracts-selftest.py,
which was past the file-size rule): a caller past its workers is told busy at once; a refusal waits
for a request that is late and the late caller still reads it; a refused caller that keeps sending
is cut off within the bound (#1462). Run as root only (the service is started as the person's
account would see it); otherwise it skips. Exit 0 when every check holds.
"""
import contextlib
import importlib.util
import io
import json
import os
import socket
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("contracts", os.path.join(HERE, "contracts.py"))
c = importlib.util.module_from_spec(spec)
spec.loader.exec_module(c)

tmp = tempfile.mkdtemp()
failed = 0


def check(name, ok, said=""):
    global failed
    print(("ok    " if ok else "FAIL  ") + name + ("" if ok else ": " + str(said)[:300]))
    failed += not ok


if os.geteuid() != 0:
    print("skip  the service's refusals: needs root, as the person's command does")
    sys.exit(0)

c.SOCKET = os.path.join(tmp, "contracts.sock")
c.DB = os.path.join(tmp, "store-dir", "contracts.db")
os.mkdir(os.path.dirname(c.DB), 0o700)
c.MIND_ACCOUNT = "nobody"
threading.Thread(target=c.serve, daemon=True).start()
for _ in range(50):
    if os.path.exists(c.SOCKET):
        break
    time.sleep(0.1)
check("the service starts and listens", os.path.exists(c.SOCKET))


def run_cli(*args):
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = c.cli(list(args), c.SOCKET)
    return code, out.getvalue(), err.getvalue()


# Past its workers a caller is told the service is busy at once, never queued behind the slow.
hold = []
for _ in range(c.WORKERS["person"]):
    hold.append(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM))
    hold[-1].connect(c.SOCKET)
time.sleep(0.3)
t0 = time.monotonic()
busy = run_cli("list")
busy_secs = time.monotonic() - t0
for h in hold:
    h.close()
time.sleep(0.3)
check("with every person's worker held, the next person is told busy at once; workers come back",
      busy[0] == 1 and "busy" in busy[2] and busy_secs < 2 and run_cli("list")[0] == 0, repr((busy, busy_secs)))

# A refusal waits for a request that is late, and the late caller still reads it (#1462): the
# service answered and closed before the request came, the send hit EPIPE, the answer was lost.
hold = []
for _ in range(c.WORKERS["person"]):
    hold.append(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM))
    hold[-1].connect(c.SOCKET)
time.sleep(0.3)
late = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
late.settimeout(5)
late.connect(c.SOCKET)
time.sleep(1)
late.sendall(json.dumps({"op": "list"}).encode())
late.shutdown(socket.SHUT_WR)
told = b""
try:
    while chunk := late.recv(4096):
        told += chunk
except OSError as why:
    told = repr(why).encode()
late.close()
for h in hold:
    h.close()
time.sleep(0.3)
check("a refusal waits for a request that is late, and the late caller still reads it",
      b"busy" in told and run_cli("list")[0] == 0, repr(told))

# A refused caller that keeps sending is cut off within the bound, not waited on for ever, and
# the people past their workers are told busy again once they are.
hold = []
for _ in range(c.WORKERS["person"]):
    hold.append(socket.socket(socket.AF_UNIX, socket.SOCK_STREAM))
    hold[-1].connect(c.SOCKET)
time.sleep(0.3)
cut = []

def keep_sending():
    t1 = time.monotonic()
    k = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    k.connect(c.SOCKET)
    try:
        while time.monotonic() - t1 < c.REQUEST_SECS + 5:
            k.sendall(b"x" * 512)
            time.sleep(0.02)
    except OSError:
        cut.append(time.monotonic() - t1)
    k.close()

senders = [threading.Thread(target=keep_sending) for _ in range(c.REFUSERS)]
for t in senders:
    t.start()
for t in senders:
    t.join()
for h in hold:
    h.close()
hold = [socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) for _ in range(c.WORKERS["person"])]
for h in hold:
    h.connect(c.SOCKET)
time.sleep(0.3)
busy = run_cli("list")
for h in hold:
    h.close()
time.sleep(0.3)
check("refused callers that keep sending are cut off within the bound, and busy is answered again",
      len(cut) == c.REFUSERS and max(cut) < c.REQUEST_SECS + 2 and busy[0] == 1 and "busy" in busy[2]
      and run_cli("list")[0] == 0, repr((cut, busy)))

sys.exit(1 if failed else 0)
