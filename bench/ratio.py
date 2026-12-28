#!/usr/bin/env python3
"""Compare two languages by the tokens that a task adds (DECISIONS D45): the mean over tasks of the logarithm of the
ratio, with its 95% interval over tasks.

usage: ratio.py A B FILE.jsonl... [--tasks a,b]
"""
import argparse
import json
import math
from collections import defaultdict

SESSION = {"claude-opus-5-6": 36591, "claude-haiku-5-5": 37824}  # measured with an agent that did nothing
T95 = [0, 12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228]

a = argparse.ArgumentParser()
a.add_argument("a")
a.add_argument("b")
a.add_argument("files", nargs="+")
a.add_argument("--tasks")
a = a.parse_args()
rows = [json.loads(x) for f in a.files for x in open(f)]
for model, base in SESSION.items():
    logs, right = defaultdict(dict), {}
    for lang in (a.a, a.b):
        mine = [r for r in rows if r["model"] == model and r["lang"] == lang and (not a.tasks or r["task"] in a.tasks.split(","))]
        right[lang] = f"{sum(r['success'] for r in mine)}/{len(mine)} right, {sum(r['first_try'] for r in mine)} at once, {sum(r['tokens_all'] - base for r in mine) / max(1, len(mine)):.0f} tokens added"
        for t in {r["task"] for r in mine}:
            x = [math.log(r["tokens_all"] - base) for r in mine if r["task"] == t]
            logs[t][lang] = sum(x) / len(x)
    d = {t: v[a.a] - v[a.b] for t, v in logs.items() if len(v) == 2}
    n, m = len(d), sum(d.values()) / len(d)
    half = T95[n - 1] * math.sqrt(sum((x - m) ** 2 for x in d.values()) / (n - 1) / n)
    print(f"{model}: {a.a} {right[a.a]}; {a.b} {right[a.b]}")
    print(f"  {a.a} / {a.b} = {math.exp(m):.2f} [{math.exp(m - half):.2f}, {math.exp(m + half):.2f}] over {n} tasks: " + ", ".join(f"{t} {math.exp(x):.2f}" for t, x in sorted(d.items())))
