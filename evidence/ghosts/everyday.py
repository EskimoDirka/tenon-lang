"""Everyday code: prompts, help pages and reports in the old and the new version (D170). usage: everyday.py OLD NEW, two checkouts with their own builds"""
import json, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
ASK = """
import sys, json; sys.path.insert(0, 'bench')
from langs import LANGS; from tasks import TASKS
t = LANGS['tenon']
print(json.dumps({'ref': t.reference(), **{'help ' + x: t.help(x) for x in [str(i) for i in range(1, 19)] + ['vectors', 'avx2', 'pointers', 'sha']},
 **{'task ' + n: [t.start(k), k.text] for n, k in TASKS.items()}}))"""
old, new = map(Path, sys.argv[1:3])
a, b = (json.loads(subprocess.run([sys.executable, "-c", ASK], cwd=d, capture_output=True, text=True, check=True).stdout) for d in (old, new))
print(len(a), "texts; not the same:", [k for k in a if a[k] != b[k]])
files = [f for d in ("programs", "samples", "tests/programs", "bench/solutions/tenon", "bench/speed/tenon") for f in sorted((new / d).glob("*.tn")) if not re.search(r"\bghost0\b", f.read_text())]
def report(f):
    return [subprocess.run([str(d / "target/release/tenon"), "check", str(f)], capture_output=True).stdout for d in (old, new)]
with ThreadPoolExecutor(2) as pool:
    done = list(zip(files, pool.map(report, files)))
print(len(files), "files; other reports:", [str(f.relative_to(new)) for f, (x, y) in done if x != y])
