"""Break the code for wide writes and for `tenon repair` on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about one minute. With words as arguments, only the bugs whose description contains one of them.

Left out because the same thing is checked twice: the `rev` in `repair` (src/main.rs), which `edit` compares again."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-speed")
TERMS = ["--test", "terms"]
REPAIR = ["--test", "changes", "repair"]
BUGS = [
    ("src/solve.rs", "b64(at.len() as u64))", "b64(at.len() as u64 + 1))", TERMS, "one byte after the written run is not asked about"),
    ("src/solve.rs", "if !at.iter().all(|j| self.prove_at", "if false && !at.iter().all(|j| self.prove_at", TERMS, "the written bytes are not asked about"),
    ("src/solve.rs", "self.prove_at(facts, l0, &rest, cands, &[], false) == Verdict::Proved\n", "{ let _ = rest; true }\n", TERMS, "all other places are not asked about"),
    ("src/term.rs", "i.0 == j.0 && i.1 != j.1", "i.1 != j.1", TERMS, "different terms count as never equal"),
    ("src/edit.rs", "(print_header(&new) == print_header(b)).then_some(text)", "Some(text)", REPAIR, "a repair may change the header"),
    ("src/edit.rs", "if l.trim() != from {", "if false {", REPAIR, "a repair lands on another line"),
]


def run(d, bugs):
    out = []
    for tests in (TERMS, REPAIR):
        subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, check=True)
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        r = subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append("CAUGHT" if fails else "COMPILE?" if "could not compile" in t else "MISSED")
        print(out[-1], "-", why, fails[:3], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    bugs = [b for b in BUGS if not sys.argv[1:] or any(w in b[4] for w in sys.argv[1:])]
    dirs = [WORK / str(i) for i in range(2)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[0::2], bugs[1::2]]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
