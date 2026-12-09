#!/usr/bin/env python3
"""Self-test for yantrik-report's refusals (#1462): a refusal is sent after the body is read, so a
sender whose body is late still reads it.

    python3 deploy/yantrik-os/server/report_selftest.py
"""
import importlib.machinery
import importlib.util
import pathlib
import socket
import sys
import threading
import time
from http.server import ThreadingHTTPServer

HERE = pathlib.Path(__file__).resolve().parent
loader = importlib.machinery.SourceFileLoader("yantrik_report", str(HERE / "yantrik-report"))
spec = importlib.util.spec_from_loader("yantrik_report", loader)
report = importlib.util.module_from_spec(spec)
loader.exec_module(report)

failed = 0


def check(name, ok, said=""):
    global failed
    print(("ok    " if ok else "FAIL  ") + name + ("" if ok else ": " + str(said)[:300]))
    failed += not ok


def late_sender(port, length):
    """POST with the head now and the body in two parts, late; what the sender reads, or the error."""
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=10) as s:
            s.sendall(b"POST /v1/report HTTP/1.1\r\nHost: x\r\nContent-Length: %d\r\n\r\n" % length)
            time.sleep(0.5)
            s.sendall(b"x" * (length // 2))
            time.sleep(0.2)
            s.sendall(b"x" * (length - length // 2))
            got = b""
            while chunk := s.recv(4096):
                got += chunk
            return got.split(b"\r\n", 1)[0].decode()
    except OSError as why:
        return repr(why)


server = ThreadingHTTPServer(("127.0.0.1", 0), report.Handler)
threading.Thread(target=server.serve_forever, daemon=True).start()
port = server.server_address[1]

report.rate_limited = lambda address: True
check("a rate-limited sender whose body is late reads the 429",
      late_sender(port, 2000) == "HTTP/1.0 429 Too Many Requests", late_sender(port, 2000))
check("a sender over the size limit, whose body is late, reads the 413",
      late_sender(port, report.MAX_BODY + 1000) == "HTTP/1.0 413 Request Entity Too Large",
      late_sender(port, report.MAX_BODY + 1000))
server.shutdown()
sys.exit(1 if failed else 0)
