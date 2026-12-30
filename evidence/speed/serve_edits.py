"""One-line edits of blocks that `tenon serve` has seen, with two programs in turn (D125).

usage, from the repository root: serve_edits.py OLD NEW EDITS FILE [BLOCK...]

Each program gets a server of its own and an empty memory for each block. It checks the block, checks it again, and
then the EDITS that `refusals.py` would draw with seed 7. Prints how many questions were new, both times, and whether
the reports differ."""
import json
import os
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
from refusals import edits


def times(program, whole, block, name, count):
    with tempfile.TemporaryDirectory() as d:
        run, file = Path(d) / "run", Path(d) / "x.tn"
        run.mkdir(mode=0o700)
        env = {**os.environ, "TENON_RUN": str(run)}
        subprocess.run([program, "serve"], env=env, capture_output=True, check=True)
        for what, text in [("first", block), ("again", block), *edits(block, count, 7)]:
            file.write_text(whole.replace(block, text))
            start = time.monotonic()
            report = json.loads(subprocess.run([program, "check", file, name, "--stats"], env=env, stdout=subprocess.PIPE).stdout)
            took, stats = time.monotonic() - start, report.pop("stats", {"queries": 0, "remembered": 0})
            yield what, stats["queries"] - stats["remembered"], took, report
        subprocess.run([program, "serve", "--stop"], env=env, capture_output=True)


def main(old, new, count, file, *only):
    os.environ.setdefault("TENON_Z3", str(Path("tools/z3").resolve()))
    whole = Path(file).read_text()
    for block in whole.rstrip().split("\n\n"):
        name = re.match(r"block (\w+)", block)
        if not name or only and name[1] not in only:
            continue
        order = [0, 1]
        random.shuffle(order)
        got = {k: list(times((old, new)[k], whole, block, name[1], int(count))) for k in order}
        for a, b in zip(got[0], got[1]):
            print(json.dumps([name[1], a[0], a[1], round(a[2], 2), round(b[2], 2), "same" if a[3] == b[3] else "DIFFERENT"]), flush=True)


main(*sys.argv[1:])
