#!/usr/bin/env python3
"""read_file and change_file take the road run_command takes, and no other (#1956, step 4).

    python3 deploy/yantrik-os/yos-mcp-selftest-file-tools.py

The desktop is faked at the one seam both tools end in, `run_tool` on `os_act`: what reaches it is what
the shell would be sent. A file tool must arrive as the very act `run_command` makes (`shell.agent_run`, one
command, no reach, no workshop), with the helper as the program and the request as data in the line.
"""
import importlib.util
import os
import subprocess
import sys
import tempfile
from importlib.machinery import SourceFileLoader

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
loader = SourceFileLoader("yosmcp_file_tools", os.path.join(HERE, "yos-mcp"))
spec = importlib.util.spec_from_loader("yosmcp_file_tools", loader)
mcp = importlib.util.module_from_spec(spec)
loader.exec_module(mcp)
import yos_file_tool as ft  # noqa: E402

FAILED = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + ("" if ok else "  -- " + str(detail)))
    if not ok:
        FAILED.append(name)


ANSWER = 'ok\n{\n"job": "j1", "exit_code": 0, "elapsed_ms": 40, "cwd_after": "/work", "tail": "6\\tdone\\n"\n}'


def with_bridge(token, flag, fn):
    saved = (mcp.AGENT_TOKEN, mcp.refresh_agent_token, mcp.run_tool, os.environ.get("YOS_MCP_FILE_TOOLS"))
    mcp.AGENT_TOKEN, mcp.refresh_agent_token = token, lambda: None
    if flag is None:
        os.environ.pop("YOS_MCP_FILE_TOOLS", None)
    else:
        os.environ["YOS_MCP_FILE_TOOLS"] = flag
    seen = []

    def fake(tool, args, present=None):
        seen.append((tool["name"], args))
        return (present(ANSWER) if present else ANSWER), False

    mcp.run_tool = fake
    try:
        return fn(seen)
    finally:
        mcp.AGENT_TOKEN, mcp.refresh_agent_token, mcp.run_tool = saved[:3]
        if saved[3] is None:
            os.environ.pop("YOS_MCP_FILE_TOOLS", None)
        else:
            os.environ["YOS_MCP_FILE_TOOLS"] = saved[3]


names = lambda: [t["name"] for t in mcp.offered()]
check("not offered to a bridge with no agent token", with_bridge("", "1", lambda s: "read_file" not in names()))
check("not offered to an agent that did not ask (every harness but the Mind's plain front)",
      with_bridge("t", None, lambda s: "read_file" not in names() and "change_file" not in names()))
check("not offered when the flag is anything but 1", with_bridge("t", "0", lambda s: "read_file" not in names()))
check("offered to the Mind's plain front, beside run_command",
      with_bridge("t", "1", lambda s: {"read_file", "change_file", "run_command"} <= set(names())))
check("those two are all that is added, and none twice",
      with_bridge("t", "1", lambda s: set(names()) - {t["name"] for t in mcp.TOOLS + mcp.AGENT_TOOLS} == {"read_file", "change_file"}
                  and len(names()) == len(set(names()))))


def listed():
    return {t["name"]: mcp.listing(t) for t in mcp.offered()}


info = with_bridge("t", "1", lambda s: listed())
check("both are marked exactly as run_command is: not read-only (a client may treat a read as free; this one is graded as a command)",
      all(info[n]["annotations"] == info["run_command"]["annotations"] for n in ("read_file", "change_file")),
      [info[n].get("annotations") for n in ("read_file", "change_file", "run_command")])
check("the descriptions say the person is asked as for a command",
      all("run_command" in info[n]["description"] for n in ("read_file", "change_file")))
check("path is required; content and old/new are not both required",
      info["read_file"]["inputSchema"]["required"] == ["path"] and info["change_file"]["inputSchema"]["required"] == ["path"])


def call(name, args):
    def go(seen):
        out = mcp.call_tool({t["name"]: t for t in mcp.offered()}[name], args)
        return out, seen
    return with_bridge("t", "1", go)


def command_act(args):
    return with_bridge("t", "1", lambda seen: (mcp.run_agent_tool(mcp.AGENT_BY_NAME["run_command"], args), seen)[1])


(out, seen) = call("change_file", {"path": "src/a'b.py", "old": "x = 1", "new": "x = 2", "cwd": "/work"})
check("a file tool reaches the shell once, as os_act", len(seen) == 1 and seen[0][0] == "os_act", seen)
act = seen[0][1] if seen else {}
check("it is shell.agent_run, the action run_command is", act.get("app") == "shell" and act.get("action") == "agent_run", act)
plain = command_act({"command": "echo", "cwd": "/work"})[0][1]
check("the act has the very same shape as run_command's", set(act) == set(plain) and set(act["args"]) == set(plain["args"]), (act, plain))
check("no reach and no workshop: it is not run_command_with_reach or sealed",
      "reach" not in act["args"] and "workshop" not in act["args"] and act["action"] not in ("agent_run_reach", "agent_run_sealed"))
check("the cwd travels as run_command's does", act["args"].get("cwd") == "/work", act)
line = act["args"]["command"]
check("one command: the helper beside the bridge, the request as data after it",
      line.startswith("python3 -I ") and os.path.join(HERE, "yos_file_tool.py") in line, line)
check("the line shows the tool, the path and the change", all(w in line for w in ("change_file", "src/a'b.py", "x = 1", "x = 2")), line)
check("an answer is the command's answer", "exit code 0" in out[0] and "done" in out[0], out)

(out, seen) = call("read_file", {"path": "/etc/hostname", "from_line": 5, "lines": 20})
act = seen[0][1]
check("read_file is the same road", act["action"] == "agent_run" and "read_file" in act["args"]["command"]
      and '"from_line": 5' in act["args"]["command"], act)
(out, seen) = call("read_file", {})
check("a call with no path runs nothing and says so", seen == [] and "path" in out[0], (out, seen))

# The command is what a shell would run: the request comes out of it intact, even for the nasty names.
d = tempfile.mkdtemp()
for text in ("it's", "$(touch PWNED)", "-rf", "a\nb", '"q"', "`x`"):
    (out, seen) = call("change_file", {"path": "f.txt", "content": text})
    done = subprocess.run(["bash", "-c", seen[0][1]["args"]["command"].replace(
        os.path.join(HERE, "yos_file_tool.py"), os.path.join(HERE, "yos_file_tool.py"))], cwd=d, capture_output=True, text=True)
    check("the line for %r runs as data" % text, done.returncode == 0 and open(os.path.join(d, "f.txt")).read() == text
          and not os.path.exists(os.path.join(d, "PWNED")), (done.stdout, done.stderr))

# The tool a bridge does not offer cannot be called by name.
check("a file tool by name on a bridge that does not offer it is not a tool",
      with_bridge("t", None, lambda s: {t["name"]: t for t in mcp.offered()}.get("read_file") is None))

# Nothing in the bridge writes or reads a file for them, or runs the helper itself.
body = open(os.path.join(HERE, "yos-mcp")).read()
start = body.index("def run_file_tool")
stop = body.index("\ndef ", start + 10)
func = body[start:stop]
check("run_file_tool does not run anything itself", all(w not in func for w in ("subprocess", "open(", "os.system", "Popen")), func)
check("it ends in run_agent_tool(run_command)", 'AGENT_BY_NAME["run_command"]' in func and "run_agent_tool" in func)

for script in ("build-release.sh", "deploy-to-vm.sh"):
    check("%s ships yos_file_tool.py" % script, "yos_file_tool.py" in open(os.path.join(HERE, script)).read())
sys.exit(1 if FAILED else 0)
