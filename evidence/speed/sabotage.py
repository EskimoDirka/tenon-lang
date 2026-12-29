"""Break the code for wide writes, `tenon repair` and `rep` on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about two minutes. With words as arguments, only the bugs whose description contains one of them.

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
REP = ["--test", "rep"]
BUGS = [
    ("src/solve.rs", "b64(at.len() as u64))", "b64(at.len() as u64 + 1))", TERMS, "one byte after the written run is not asked about"),
    ("src/solve.rs", "if !at.iter().all(|j| self.prove_at", "if false && !at.iter().all(|j| self.prove_at", TERMS, "the written bytes are not asked about"),
    ("src/solve.rs", "self.prove_at(facts, l0, &rest, cands, &[], false) == Verdict::Proved\n", "{ let _ = rest; true }\n", TERMS, "all other places are not asked about"),
    ("src/term.rs", "i.0 == j.0 && i.1 != j.1", "i.1 != j.1", TERMS, "different terms count as never equal"),
    ("src/edit.rs", "(print_header(&new) == print_header(b)).then_some(text)", "Some(text)", REPAIR, "a repair may change the header"),
    ("src/edit.rs", "if l.trim() != from {", "if false {", REPAIR, "a repair lands on another line"),
    ("src/symex.rs", "x.ob(st, true, Diag::new(\"E-BOUNDS\", line, text), goal.clone(), &[count]);", "let _ = (text, line);", REP, "rep: bounds are not asked about"),
    ("src/symex.rs", "if from == to {", "if false {", REP, "rep: overlap is not asked about"),
    ("src/symex.rs", "Val::Ptr(p, add(off, n));", "Val::Ptr(p, off);", REP, "rep: the pointers stay"),
    ("src/symex.rs", "moved(st.mem[from], sub(src, at))", "moved(st.mem[from], sub(at, src))", REP, "rep: the copy is taken from the wrong place"),
    ("src/symex.rs", "splice(st.mem[to], at, n, new)", "splice(st.mem[to], at, add(n, b64(1)), new)", REP, "rep: one byte too many counts as written"),
    ("src/symex.rs", "st.regs[model::RCX as usize] = Val::Int(b64(0));", "", REP, "rep: rcx stays"),
    ("src/term.rs", "N::Moved(a, k) => sel(a, add(i, k)),", "N::Moved(a, _) => sel(a, i),", REP, "rep: a moved copy is read at the old place"),
    ("src/calls.rs", "r.extend(copy.then_some(crate::model::RSI));", "let _ = copy;", REP, "rep: rsi counts as unchanged"),
    ("src/flow.rs", "self.mem(k, &at(RDI), true);", "self.mem(k, &at(RDI), false);", REP, "rep: writes to a read-only region"),
    ("src/flow.rs", "self.int(k, (RCX, 64));\n        k.regs", "k.regs", REP, "rep: a junk count is not noticed"),
    ("src/flow.rs", "self.int(k, (RAX, 8));", "", REP, "rep: a junk value is not noticed"),
    ("src/flow.rs", "Kind::Rep { .. } => through(RDI),", "Kind::Rep { .. } => {}", REP, "rep: a loop does not forget what it fills"),
    ("src/secret.rs", "if t.regs[RCX as usize] {", "if false {", REP, "rep: a secret count is not noticed"),
    ("src/secret.rs", "t.mem[p] |= hot;\n        }\n        t.regs[RCX", "let _ = (p, hot);\n        }\n        t.regs[RCX", REP, "rep: a copied secret counts as public"),
    ("src/encode.rs", "if *copy { 0xa4 } else { 0xaa }", "if *copy { 0xaa } else { 0xa4 }", REP, "rep: the two are swapped in the encoder"),
    ("src/interp.rs", "src.start.max(at.start) < src.end.min(at.end)", "src.start == at.start", REP, "rep: the interpreter allows overlap"),
]


def run(d, bugs):
    out = []
    for tests in (TERMS, REPAIR, REP):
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
    dirs = [WORK / str(i) for i in range(3)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[i::3] for i in range(3)]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
