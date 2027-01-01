"""Break the milestone 4 code on purpose, one line at a time, in a copy under /tmp, and see whether the tests notice.

With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab4")
PROOFS = ["--test", "programs"]
EDITS = ["--test", "changes"]
BUGS = [
    ("src/solve.rs", "if again && self.prove_at(facts, false, goal, cands, &[], Use::Shifted) == Verdict::Proved {", "if again {", PROOFS, "a shifted fact counts as proof by itself"),
    ("src/solve.rs", "        if !out.contains(&back) {\n            out.push(back);", "        if false {\n            out.push(back);", PROOFS, "shifted facts are not used"),
    ("src/solve.rs", "if apart && self.prove(facts, true, goal, cands, &[]) == Verdict::Proved {", "if apart {", PROOFS, "every goal about numbers counts as proved"),
    ("src/solve.rs", "let apart = !l0 &&", "let apart = false && !l0 &&", PROOFS, "facts about memory use up the budget"),
    ("src/check.rs", 'errors.push(Problem::from(Diag::new("E-CANON"', 'let _ = (Problem::from(Diag::new("E-CANON"', PROOFS, "another spelling is accepted by check"),
    ("src/edit.rs", "let (given, text) = (text, &print_source(&read_as)[..]);", "let given = text;", EDITS, "edit refuses another spelling"),
    ("src/edit.rs", "if print_source(&b) != src {", "if false {", EDITS, "a file in another spelling can be edited"),
    ("src/edit.rs", "        swap_in(&file, &want)?;\n", "", EDITS, "fmt writes nothing"),
    ("src/edit.rs", "        lock(&log, libc::LOCK_EX, &at)?;\n        (src", "        (src", EDITS, "fmt does not wait for an edit"),
]


def run(d, bugs):
    out = []
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        cmd = ["cargo", "test", "--release", "--locked", "--no-fail-fast", *tests, "--", "--skip", "accepted_mutants", "--skip", "solver_seed", "--skip", "iced_agrees", "--skip", "objdump_agrees", "--skip", "memory_forms"]
        r = subprocess.run(cmd, cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append(("CAUGHT" if fails else "COMPILE?" if "could not compile" in t else "MISSED", why, fails[:3]))
        print(*out[-1], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    n = 2
    if sys.argv[1:]:
        BUGS = [b for b in BUGS if any(w in b[4] for w in sys.argv[1:])]
    dirs = []
    for k in range(n):
        d = WORK / str(k)
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git"), symlinks=True)
        dirs.append(d)
    with ThreadPoolExecutor(n) as ex:
        res = sum(ex.map(run, dirs, [BUGS[k::n] for k in range(n)]), [])
    print(sum(r[0] == "CAUGHT" for r in res), "of", len(res), "caught")
    shutil.rmtree(WORK)
    sys.exit(any(r[0] != "CAUGHT" for r in res))
