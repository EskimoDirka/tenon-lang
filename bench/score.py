#!/usr/bin/env python3
"""Score finished runs with the hidden cases, and add up what they cost.

usage: score.py OUT [--json FILE]
"""
import argparse
import json
from collections import defaultdict
from pathlib import Path

from langs import LANGS, readable
from native import run_cases
from server import ATTEMPTS
from tasks import TASKS

SEED, CASES = 20261228, 400


def hidden(lang, task, d):
    """None if every hidden case is right, else the first wrong one."""
    target = LANGS[lang].build(task, d)
    if target is None:
        return {"kind": "does not build"}
    return run_cases(task, target, task.cases(SEED, CASES))


def score(d):
    r = json.loads((d / "run.json").read_text())
    task = TASKS[r["task"]]
    tries = []
    for n in range(1, ATTEMPTS + 1):
        s = d / "work" / str(n)
        if not (s / "result.json").exists():
            break
        j = json.loads((s / "result.json").read_text())
        t = {"source": (s / LANGS[r["lang"]].file).read_text(), "output": j["output"], "tool_ok": j["tool_ok"], "examples_ok": j["examples_ok"]}
        if j["tool_ok"]:
            bad = hidden(r["lang"], task, s)
            t["hidden_ok"] = bad is None
            if bad:
                t["wrong"] = readable(bad)
        tries.append(t)
    accepted = bool(tries and tries[-1]["tool_ok"] and tries[-1]["examples_ok"])
    right = accepted and tries[-1]["hidden_ok"]
    calls = [json.loads(x) for x in (d / "work/calls.jsonl").read_text().splitlines()] if (d / "work/calls.jsonl").exists() else []
    u = r["usage"]
    split = "input_tokens" in u  # desk.py only learns one total
    fresh = u["input_tokens"] + u.get("cache_creation_input_tokens", 0) if split else 0
    return {
        **{k: r[k] for k in ("lang", "task", "model", "repeat", "seconds", "turns", "cost_usd")},
        "success": right,
        "first_try": right and len(tries) == 1,
        "accepted_wrong": accepted and not right,
        # the language's own tools alone, before any example: what its checking is worth by itself
        "tool_passed_wrong": sum(t["tool_ok"] and not t["hidden_ok"] for t in tries),
        "attempts": len(tries) if right else ATTEMPTS,
        "submissions": len(tries),
        "helper_calls": [" ".join(c.get("args", [c["tool"]])[:1]) for c in calls if c["tool"] != "submit"],
        "tokens_new_input": fresh,
        "tokens_cached_input": u.get("cache_read_input_tokens", 0),
        "tokens_output": u.get("output_tokens", 0),
        "tokens_all": fresh + u.get("cache_read_input_tokens", 0) + u["output_tokens"] if split else u["total"],
        "other_calls": r.get("other_calls", 0),
        "tries": tries,
    }


def main():
    a = argparse.ArgumentParser()
    a.add_argument("out", type=Path)
    a.add_argument("--json", type=Path)
    a = a.parse_args()
    rows = [score(p.parent) for p in sorted(a.out.glob("*/run.json"))]
    if a.json:
        a.json.write_text("".join(json.dumps(r) + "\n" for r in rows))
    groups = defaultdict(list)
    for r in rows:
        groups[r["model"], r["lang"], "all"].append(r)
        groups[r["model"], r["lang"], r["task"]].append(r)
    print(f"{'model':18} {'lang':6} {'task':12} runs right first wrong tries  output new-in  cached     all   cost  secs other")
    for (model, lang, task), rs in sorted(groups.items()):
        n = len(rs)
        mean = lambda k: sum(r[k] or 0 for r in rs) / n
        total = lambda k: sum(r[k] for r in rs)
        print(
            f"{model[:18]:18} {lang:6} {task:12} {n:4} {total('success'):5} {total('first_try'):5} {total('accepted_wrong'):5} {mean('attempts'):5.1f} "
            f"{mean('tokens_output'):7.0f} {mean('tokens_new_input'):6.0f} {mean('tokens_cached_input'):7.0f} {mean('tokens_all'):7.0f} {mean('cost_usd'):6.2f} {mean('seconds'):5.0f} {total('other_calls'):5}"
        )
    print(f"\n{len(rows)} runs, {sum(r['tokens_all'] for r in rows)} tokens, ${sum(r['cost_usd'] or 0 for r in rows):.2f}")


if __name__ == "__main__":
    main()
