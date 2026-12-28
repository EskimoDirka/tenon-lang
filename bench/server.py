#!/usr/bin/env python3
"""MCP server with the only tools a benchmark agent has. One server, one run.

usage: server.py LANG TASK DIR

Every submission is kept in DIR/N/, every call is a line in DIR/calls.jsonl.
"""
import json
import shutil
import sys
import time
from pathlib import Path

from langs import LANGS, read_inputs, readable
from native import run_cases
from tasks import TASKS

ATTEMPTS = 8
MOST = 24000  # characters of tool output an agent gets back


class Run:
    def __init__(self, lang, task, d):
        self.lang, self.task, self.dir = LANGS[lang], TASKS[task], Path(d).resolve()
        self.dir.mkdir(parents=True, exist_ok=True)
        self.n = 0
        self.done = False

    def tools(self):
        text = {"type": "string"}
        out = [
            {
                "name": "submit",
                "description": "Submit the whole solution file for checking. Counts as one attempt.",
                "inputSchema": {"type": "object", "properties": {"source": text}, "required": ["source"]},
            },
            {
                "name": "run",
                "description": "Run your last submission on one input. Numbers, or bytes as 0x hex with the lowest address "
                "first. A writable region you leave out starts as zeros.",
                "inputSchema": {"type": "object", "properties": {"inputs": {"type": "object"}}, "required": ["inputs"]},
            },
        ]
        if self.lang.helpers:
            out.append(
                {
                    "name": "helper",
                    "description": self.lang.helper_note,
                    "inputSchema": {"type": "object", "properties": {"args": {"type": "array", "items": text}}, "required": ["args"]},
                }
            )
        return out

    def call(self, name, args):
        start = time.time()
        try:
            out, note = getattr(self, "do_" + name)(**args)
        except (TypeError, ValueError) as e:
            out, note = f"bad arguments: {e}", {"bad": True}
        with open(self.dir / "calls.jsonl", "a") as f:
            f.write(json.dumps({"tool": name, "seconds": round(time.time() - start, 2), "chars": len(out), **note}) + "\n")
        return out if len(out) <= MOST else out[:MOST] + f"\n... {len(out) - MOST} more characters"

    def last(self):
        if not self.n:
            raise ValueError("submit something first")
        return self.dir / str(self.n)

    def do_submit(self, source):
        if self.done or self.n >= ATTEMPTS:
            return ("already accepted, stop here" if self.done else "no attempts left, stop here"), {"late": True}
        self.n += 1
        d = self.last()
        d.mkdir()
        (d / self.lang.file).write_text(source)
        r = self.lang.judge(self.task, d)
        self.done = bool(r["tool_ok"] and r["examples_ok"])
        (d / "result.json").write_text(json.dumps(r))
        left = ATTEMPTS - self.n
        head = "ACCEPTED. Stop here." if self.done else f"REJECTED. Attempts left: {left}." + ("" if left else " Stop here.")
        return head + "\n" + r["output"], {"attempt": self.n, "tool_ok": r["tool_ok"], "examples_ok": r["examples_ok"]}

    def do_run(self, inputs):
        d = self.last()
        case = read_inputs(self.task, inputs)
        # Work on a copy, so that building again cannot disturb what was judged.
        tmp = self.dir / "run"
        shutil.rmtree(tmp, ignore_errors=True)
        shutil.copytree(d, tmp)
        target = self.lang.build(self.task, tmp)
        if target is None:
            return "the last submission cannot be turned into machine code; fix the errors first", {}
        r = run_cases(self.task, target, [case], show=True)
        r.pop("case", None)
        return json.dumps(readable(r)), {}

    def do_helper(self, args):
        if not self.lang.helpers or not args or args[0] not in self.lang.helpers:
            raise ValueError("this command is not available")
        if any("/" in a or a.startswith("~") or ".." in a and "." in a.strip("0123456789.") for a in args[1:]):
            raise ValueError("paths are not allowed")
        d = self.dir if args[0] == "help" else self.last()
        return self.lang.helper(self.task, d, args)[1], {"args": args}


def main():
    run = Run(*sys.argv[1:4])
    for line in sys.stdin:
        m = json.loads(line)
        if "id" not in m:
            continue
        method, p = m["method"], m.get("params", {})
        if method == "initialize":
            r = {"protocolVersion": p["protocolVersion"], "capabilities": {"tools": {}}, "serverInfo": {"name": "bench", "version": "1"}}
        elif method == "tools/list":
            r = {"tools": run.tools()}
        elif method == "tools/call":
            if p["name"] not in [t["name"] for t in run.tools()]:
                r = {"content": [{"type": "text", "text": "no such tool"}], "isError": True}
            else:
                r = {"content": [{"type": "text", "text": run.call(p["name"], p.get("arguments", {}))}]}
        else:
            r = {}
        print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)


if __name__ == "__main__":
    main()
