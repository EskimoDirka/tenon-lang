#!/usr/bin/env python3
"""How strong are the statements that Zero accepted? Zero proves them, but does not say if they fix the result.

usage: ZERO_HOME=DIR spec_strength.py RUN_DIR...

Zero's own `spec-eval` gets every case with the right result (must hold) and with one thing changed: the returned
number, or one byte of a region that the task may write (must fail). A changed result that holds is a hole.
"""
import json
import random
import sys
import tempfile
from pathlib import Path

from langs import LANGS, NODE, ZERO, sh
from tasks import MAX, TASKS

Z = LANGS["zero-proof"]


def changed(task, case, ret, after, rng):
    """Every result that differs from the right one in one place, up to six bytes per region."""
    if task.ret:
        for r in {0, 1, MAX, (ret + 1) & MAX, (ret - 1) & MAX} - {ret}:
            yield f"{task.ret} = {r:#x}", r, after
    for name, b in after.items():
        for i in rng.sample(range(len(b)), min(6, len(b))):
            b2 = bytearray(b)
            b2[i] ^= 1 << rng.randrange(8)
            yield f"byte {i} of {name}", ret, {**after, name: bytes(b2)}


def as_json(task, case, name, ret, after):
    given = {p.name + "_hex" if p.elem else p.name: case[p.name].hex() if p.elem else hex(case[p.name]) for p in task.params}
    want = {k + "_post_hex": v.hex() for k, v in after.items()}
    return {"name": name, "inputs": given, "expected": want | ({task.ret: hex(ret)} if task.ret else {})}


def strength(run):
    task = TASKS[json.loads((run / "run.json").read_text())["task"]]
    last = max((d for d in (run / "work").iterdir() if d.name.isdigit()), key=lambda d: int(d.name))
    if not json.loads((last / "result.json").read_text())["tool_ok"]:
        return None
    rng, cases = random.Random(task.id), []
    picked = [c for c in task.cases(7, 40) if all(len(v) <= 64 for v in c.values() if isinstance(v, bytes))]
    for c in picked:
        ret, after = task.model(c)
        cases.append(as_json(task, c, "right", ret, after))
        cases += [as_json(task, c, "changed: " + what, r, a) for what, r, a in changed(task, c, ret, after, rng)]
    with tempfile.TemporaryDirectory() as t:
        t = Path(t)
        (t / "cases.json").write_text(json.dumps({"cases": cases}))
        extra = ["--contract", last / "contract.json"] if (last / "contract.json").exists() else []
        out = sh([NODE, ZERO / "src/cli.ts", "--experimental=prove", "spec-eval", "--spec", last / "spec.json", "--cases", t / "cases.json", "--max-iters", 10**6, *extra], t)[1]
    j = json.loads(out)
    if len(j.get("cases", [])) != len(cases):
        raise SystemExit(f"{run.name}: {out[:600]}")
    odd = {o["code"] for o in j["cases"]} - {"ok", "ensures-failed"}
    right = [o["ok"] for c, o in zip(cases, j["cases"]) if c["name"] == "right"]
    holes = [c for c, o in zip(cases, j["cases"]) if c["name"] != "right" and o["ok"]]
    return right, len(cases) - len(right), holes, odd


for run in map(Path, sys.argv[1:]):
    if s := strength(run):
        right, n, holes, odd = s
        print(f"{run.name}: right results held {sum(right)}/{len(right)}, changed results refused {n - len(holes)}/{n}" + (f", other codes {odd}" if odd else ""), flush=True)
        if holes:
            print("   accepted although wrong:", json.dumps(min(holes, key=lambda c: len(json.dumps(c)))))
