"""Blocks as they are and with one line changed, checked by two programs in turn (D124).

usage, from the repository root: refusals.py OLD NEW EDITS SEED [WORD...]

Takes every block of the library, the samples, the tests and the benchmark solutions, and EDITS changed
versions of each, drawn with SEED: another jump, an `inv` left out, a constant one higher. With words, only
blocks or edits that contain one. Prints both times and whether the reports are the same, differ only in the
example or questions, or differ in a verdict, message or repair. No `tenon serve` may run. The three slowest
blocks are left out."""
import json
import os
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile
import time

OTHER = {"jb": "jbe", "jbe": "jb", "ja": "jae", "jae": "ja", "je": "jne", "jne": "je"}
SLOW = ("insert_byte", "reverse_bytes", "http_headers")


def edits(block, count, seed):
    lines, found = block.split("\n"), []
    for i, line in enumerate(lines):
        words = line.split()
        if not i or not words:
            continue
        if words[0] in OTHER:
            found.append((i, [line.replace(words[0], OTHER[words[0]], 1)]))
        elif words[0] == "inv":
            found.append((i, []))
        elif words[0] in ("add", "sub", "cmp", "lea", "mov") and (m := re.search(r"\b(\d+)\]?$", line)):
            found.append((i, [line[:m.start(1)] + str(int(m[1]) + 1) + line[m.end(1):]]))
    random.Random(seed).shuffle(found)
    for i, new in found[:count]:
        yield f"{lines[i].strip()} -> {new[0].strip() if new else 'removed'}", "\n".join(lines[:i] + new + lines[i + 1:])


def check(program, file, block):
    start = time.monotonic()
    out = subprocess.run([program, "check", file, block], capture_output=True).stdout
    return time.monotonic() - start, json.loads(out)


def verdict(report):
    """All but the examples."""
    said = lambda e: (e["code"], e.get("line"), e["message"], e.get("repairs"))
    return [(b.get("level"), b.get("tests"), b.get("mutants"), [said(e) for e in b.get("errors", [])]) for b in report.get("blocks", [])]


def main(old, new, count, seed, *words):
    os.environ.setdefault("TENON_Z3", str(Path("tools/z3").resolve()))
    total, kinds = [0, 0], {}
    with tempfile.TemporaryDirectory() as d:
        file = Path(d) / "x.tn"
        for place in ("bench/solutions/tenon", "tests/programs", "samples", "programs"):
            for source in sorted(Path(place).glob("*.tn")):
                whole = source.read_text()
                for block in whole.rstrip().split("\n\n"):
                    name = re.match(r"block (\w+)", block)
                    if not name or name[1] in SLOW:
                        continue
                    for what, text in [("as is", block), *edits(block, int(count), int(seed))]:
                        if words and not any(w in name[1] + " " + what for w in words):
                            continue
                        file.write_text(whole.replace(block, text))
                        (a, x), (b, y) = (check(p, file, name[1]) for p in (old, new))
                        kind = "same" if x == y else "example" if verdict(x) == verdict(y) else "DIFFERENT"
                        kinds[kind] = kinds.get(kind, 0) + 1
                        total = [total[0] + a, total[1] + b]
                        print(json.dumps([source.name, name[1], what, round(a, 1), round(b, 1), kind, "repairs" in json.dumps(x)]), flush=True)
    print(kinds, f"{total[0]:.0f} s, {total[1]:.0f} s")


if __name__ == "__main__":
    main(*sys.argv[1:])
