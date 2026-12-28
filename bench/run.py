#!/usr/bin/env python3
"""Run benchmark agents with the Claude Code command line. This spends tokens.

usage: run.py OUT --langs tenon,zero,c,rust --tasks a,b --model MODEL --repeats N [--jobs N]

Each agent starts fresh. It has the tools of server.py and no others: no shell,
no files, no web. Runs that already have a result are skipped, so an
interrupted series can be started again.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from langs import LANGS, prompt
from tasks import PILOT, TASKS

HERE = Path(__file__).resolve().parent
LIMIT_S = 2400


def one(out, lang, task, model, k):
    d = out / f"{task}-{lang}-{model}-{k}"
    if (d / "run.json").exists():
        return
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    system, user = prompt(lang, TASKS[task])
    (d / "system.txt").write_text(system)
    (d / "user.txt").write_text(user)
    server = {"command": sys.executable, "args": [str(HERE / "server.py"), lang, task, str(d / "work")]}
    (d / "mcp.json").write_text(json.dumps({"mcpServers": {"bench": server}}))
    names = ["submit", "run"] + (["helper"] if LANGS[lang].helpers else [])
    cmd = ["claude", "-p", "--model", model, "--system-prompt-file", str(d / "system.txt"), "--tools", "", "--strict-mcp-config",
        "--mcp-config", str(d / "mcp.json"), "--allowedTools", ",".join(f"mcp__bench__{n}" for n in names),
        "--setting-sources", "", "--disable-slash-commands", "--no-session-persistence", "--output-format", "stream-json", "--verbose"]
    env = {k: v for k, v in os.environ.items() if not k.startswith("CLAUDECODE")}
    env["MCP_TOOL_TIMEOUT"] = "300000"
    start = time.time()
    with tempfile.TemporaryDirectory() as empty, open(d / "stream.jsonl", "w") as log, open(d / "stderr.txt", "w") as err:
        try:
            code = subprocess.run(cmd, input=user, text=True, stdout=log, stderr=err, cwd=empty, env=env, timeout=LIMIT_S).returncode
        except subprocess.TimeoutExpired:
            code = "timeout"
    end = None
    for line in (d / "stream.jsonl").read_text().splitlines():
        m = json.loads(line)
        if m.get("type") == "result":
            end = m
        if m.get("type") == "system" and m.get("subtype") == "init":
            extra = [t for t in m.get("tools", []) if not t.startswith("mcp__bench__")]
            assert not extra, f"the agent has other tools: {extra}"
    r = {"lang": lang, "task": task, "model": model, "repeat": k, "exit": code, "seconds": round(time.time() - start, 1)}
    if end is None or end.get("is_error"):
        # Not a result about the language: keep the evidence, and run it again next time.
        (d / "failed.json").write_text(json.dumps({**r, "end": end}))
        print("FAILED TO RUN", d.name, (end or {}).get("result"), flush=True)
        return
    r |= {"usage": end["usage"], "models": end.get("modelUsage"), "cost_usd": end.get("total_cost_usd"), "turns": end.get("num_turns")}
    (d / "run.json").write_text(json.dumps(r, indent=1))
    print("done", d.name, f"{r['seconds']}s", flush=True)


def main():
    a = argparse.ArgumentParser()
    a.add_argument("out", type=Path)
    a.add_argument("--langs", default="tenon,zero,c,rust")
    a.add_argument("--tasks", default=",".join(PILOT))
    a.add_argument("--model", required=True)
    a.add_argument("--repeats", type=int, default=1)
    a.add_argument("--jobs", type=int, default=3)
    a = a.parse_args()
    out = a.out.resolve()
    jobs = [(out, lang, t, a.model, k) for k in range(1, a.repeats + 1) for t in a.tasks.split(",") for lang in a.langs.split(",")]
    with ThreadPoolExecutor(a.jobs) as pool:
        for f in [pool.submit(one, *j) for j in jobs]:
            f.result()


if __name__ == "__main__":
    main()
