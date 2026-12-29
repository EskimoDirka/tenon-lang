#!/usr/bin/env python3
"""How long an edit of a real routine takes, from the new text to the full answer.

usage: edits.py TENON KEYFILE

Each routine is copied with its log. A harmless edit (compare turned around, order of
two lines) goes back and forth ten times through `tenon edit`: checked, proven, tested,
mutated, signed and written. Then each wrong edit is refused three times by `tenon check`."""
import json
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parents[2] / "programs"
GOOD = {
    "parse_u64": ("cmp rax, rsi\n  jb @next", "cmp rsi, rax\n  ja @next"),
    "mod_add256": ("cmovae r8, rbx\n  cmovae r9, rbp", "cmovae r9, rbp\n  cmovae r8, rbx"),
    "crc32": ("cmp rcx, rsi\n  jb @byte", "cmp rsi, rcx\n  ja @byte"),
}
WRONG = [
    ("parse_u64", "cmp r8, 5", "cmp r8, 6"),
    ("parse_u64", "add rax, 1", "add rax, 2"),
    ("mod_add256", "sbb rax, 0", "sub rax, 0"),
    ("mod_add256", "cmovae r10, r12", "cmovb r10, r12"),
    ("crc32", "shr eax, 1", "shr eax, 2"),
    ("crc32", "xor eax, edx\n  add rcx", "add eax, edx\n  add rcx"),
]


def timed(*cmd, text=None):
    t = time.perf_counter()
    r = subprocess.run(cmd, input=text, capture_output=True, text=True)
    return time.perf_counter() - t, json.loads(r.stdout)


def main(tenon, key):
    with tempfile.TemporaryDirectory() as d:
        shutil.copy(HERE / "tenon.trust", d)
        for name, (a, b) in GOOD.items():
            f = Path(d) / f"{name}.tn"
            shutil.copy(HERE / f.name, f)
            shutil.copy(HERE / f"{f.name}.log", d)
            src = f.read_text()
            assert src.count(a) == 1
            took = []
            for k in range(10):
                rev = timed(tenon, "read", str(f))[1]["blocks"][0]["rev"]
                text = src if k % 2 else src.replace(a, b)
                s, j = timed(tenon, "edit", str(f), name, "--id", key, "--base", rev, "--why", "timing", text=text)
                assert j["ok"] and j["block"]["level"] == "L2", j
                took.append(s)
            print(f"{name}: edit accepted at L2, median {statistics.median(took):.2f} s, longest {max(took):.2f} s")
            print(f"{name}: build with both solvers {timed(tenon, 'build', str(f), d + '/out')[0]:.2f} s")
        for name, a, b in WRONG:
            f = Path(d) / "wrong.tn"
            src = (HERE / f"{name}.tn").read_text()
            assert a in src
            f.write_text(src.replace(a, b, 1))
            took, j = zip(*[timed(tenon, "check", str(f)) for _ in range(3)])
            assert not j[0]["ok"]
            r = (j[0].get("blocks") or [j[0]])[0]
            codes = ", ".join(dict.fromkeys(e["code"] for e in r["errors"]))
            print(f"{name}: `{a.split(chr(10))[0]}` made `{b.split(chr(10))[0]}`, refused with {codes}, median {statistics.median(took):.2f} s")


main(*sys.argv[1:])
