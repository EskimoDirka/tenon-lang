#!/usr/bin/env python3
"""Serve the benchmark tools to agents that have a shell, such as the subagents of a
Claude Code session. Use this where run.py cannot sign in.

usage: desk.py serve OUT CLIENT --langs L --tasks T --model M --repeats N
       desk.py finish OUT RUN TOKENS TOOL_CALLS SECONDS

`serve` writes a small client program to CLIENT, prints one line per run (its name and
the code an agent uses for it), and answers until it is stopped. An agent only ever sees
the client and its code. A shell could do more than call the client, so the client also
sends the whole shell command it was called from. `finish` adds what the session reports
about an agent. If an agent made more tool calls than the server has commands for, it did
something else as well: `other_calls` counts these, and someone must find out what they were.
The prompt to give an agent is in agent-prompt.txt.
"""
import argparse
import json
import re
import secrets
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from langs import prompt
from server import Run
from tasks import PILOT, TASKS

PORT = 8317  # the default
PART = 18000  # characters per page of the task text; a shell tool cuts longer output

CLIENT = r'''#!/usr/bin/env python3
"""The benchmark tools.

  bench CODE task N            print page N of the instructions and the task
  bench CODE submit <<'EOF'    submit the whole solution file (from standard input)
  bench CODE run '{"n": 1}'    run your last submission on one input
  bench CODE helper ARG...     only if the instructions offer `helper`
"""
import http.client, json, os, sys

def command():
    pid, seen = os.getppid(), []
    while pid > 1 and len(seen) < 6:
        with open(f"/proc/{pid}/cmdline") as f:
            args = f.read().split("\0")
        seen.append(args)
        if "-c" in args[:3] and "eval" in " ".join(args):
            break
        with open(f"/proc/{pid}/stat") as f:
            pid = int(f.read().rsplit(")", 1)[1].split()[1])
    return pid, " ".join(seen[-1])

if len(sys.argv) < 2:
    sys.exit(__doc__)
pid, text = command()
tool = sys.argv[2] if len(sys.argv) > 2 else ""
body = {"code": sys.argv[1], "tool": tool, "args": sys.argv[3:], "pid": pid, "command": text}
if body["tool"] == "submit":
    body["source"] = sys.stdin.read()
c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=600)
c.request("POST", "/", json.dumps(body))
print(c.getresponse().read().decode())
'''


def pages(text):
    out = [""]
    for line in text.splitlines(keepends=True):
        if len(out[-1]) + len(line) > PART:
            out.append("")
        out[-1] += line
    return out


class Desk:
    def __init__(self, d, about):
        self.dir, self.lock = d, threading.Lock()
        d.mkdir(parents=True, exist_ok=True)
        system, user = prompt(about["lang"], TASKS[about["task"]])
        (d / "system.txt").write_text(system)
        (d / "user.txt").write_text(user)
        (d / "about.json").write_text(json.dumps(about))
        self.pages = pages(system + "\n\n" + user)
        self.run = Run(about["lang"], about["task"], d / "work")

    def answer(self, m):
        with self.lock:
            with open(self.dir / "commands.jsonl", "a") as f:
                f.write(json.dumps({k: m[k] for k in ("tool", "args", "pid", "command")}) + "\n")
            tool, args = m["tool"], m["args"]  # a call with a mistake in it is logged too
            if tool == "task":
                n = int(args[0]) if args and args[0].isdigit() else 1
                if not 1 <= n <= len(self.pages):
                    return "no such page"
                more = f"\n\n[page {n} of {len(self.pages)}; read them all before you start]" if len(self.pages) > 1 else ""
                return self.pages[n - 1] + more
            if tool == "submit":
                return self.run.call("submit", {"source": m["source"]})
            if tool == "run":
                try:
                    return self.run.call("run", {"inputs": json.loads(" ".join(args))})
                except json.JSONDecodeError as e:
                    return f"the inputs are not JSON: {e}"
            if tool != "helper":
                return "the commands are: task N, submit, run, helper"
            if not self.run.lang.helpers:
                return "this command is not available"
            return self.run.call("helper", {"args": args})


def serve(a):
    desks = {}
    for k in range(1, a.repeats + 1):
        for task in a.tasks.split(","):
            for lang in a.langs.split(","):
                name = f"{task}-{lang}-{a.model}-{k}"
                if (a.out / name / "work").exists():
                    continue
                code = secrets.token_hex(4)
                desks[code] = Desk(a.out / name, {"lang": lang, "task": task, "model": a.model, "repeat": k})
                print(name, code, len(desks[code].pages), flush=True)

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self):
            m = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            desk = desks.get(m["code"])
            out = (desk.answer(m) if desk else "unknown code").encode()
            self.send_response(200)
            self.end_headers()
            self.wfile.write(out)

        def log_message(self, *_):
            pass

    a.client.parent.mkdir(parents=True, exist_ok=True)
    a.client.write_text(CLIENT.replace("PORT", str(a.port)))
    a.client.chmod(0o755)
    ThreadingHTTPServer(("127.0.0.1", a.port), Handler).serve_forever()


def finish(a):
    d = a.out / a.run
    # Several client calls in one shell command share the shell's process.
    commands, mixed = {}, 0
    for line in (d / "commands.jsonl").read_text().splitlines():
        m = json.loads(line)
        commands[m["pid"], m["command"]] = 1
        # The session wraps the agent's command as: ... eval 'COMMAND' ...
        own = m["command"].rsplit("&& eval ", 1)[-1].rsplit(" && pwd", 1)[0].removesuffix(" < /dev/null")
        mixed += not re.match(r"'?\S+/bench [0-9a-f]{8} ", own) or m["tool"] != "submit" and re.search(r"[;|&\n<>]", own) is not None
    r = json.loads((d / "about.json").read_text())
    r |= {"usage": {"total": a.tokens}, "turns": a.calls, "seconds": a.seconds, "cost_usd": None, "commands": len(commands), "mixed_commands": mixed}
    r["other_calls"] = a.calls - len(commands)
    (d / "run.json").write_text(json.dumps(r, indent=1))
    print(a.run, "other calls:", r["other_calls"], "mixed commands:", mixed)


def main():
    a = argparse.ArgumentParser()
    sub = a.add_subparsers(dest="do", required=True)
    s = sub.add_parser("serve")
    s.add_argument("out", type=Path)
    s.add_argument("client", type=Path)
    s.add_argument("--langs", default="tenon,zero,c,rust")
    s.add_argument("--tasks", default=",".join(PILOT))
    s.add_argument("--model", required=True)
    s.add_argument("--repeats", type=int, default=1)
    s.add_argument("--port", type=int, default=PORT)
    f = sub.add_parser("finish")
    f.add_argument("out", type=Path)
    f.add_argument("run")
    f.add_argument("tokens", type=int)
    f.add_argument("calls", type=int)
    f.add_argument("seconds", type=float)
    a = a.parse_args()
    a.out = a.out.resolve()
    serve(a) if a.do == "serve" else finish(a)


if __name__ == "__main__":
    main()
