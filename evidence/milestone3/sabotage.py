"""Break the milestone 3 code on purpose, one line at a time, in a copy under /tmp, and see whether the tests notice.

With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab3")
CALLS = ["--test", "calls"]
CPU = ["--test", "hardware", "--test", "encoder"]
TERMS = ["--test", "terms"]
BUGS = [
    ("src/symex.rs", "self.ob(st, true, bad(m), Formula::plain(goal), &show);", "", CALLS, "a passed region may leave ours"),
    ("src/symex.rs", "can overlap\", rs[j].name, rs[i].name);\n                self.ob(st, true, bad(m), goal.clone(), &show);", "can overlap\", rs[j].name, rs[i].name);\n                let _ = m;", CALLS, "passed regions may overlap"),
    ("src/symex.rs", "self.ob(st, !reads_memory(f.m), bad(m), f.clone(), &show);", "", CALLS, "a callee's need is not checked"),
    ("src/symex.rs", "st.mem[p] = splice(st.mem[p], parts[k].0, parts[k].1, now[k]);", "let _ = p;", CALLS, "memory written by a callee is remembered"),
    ("src/symex.rs", "now: &now, entry: &before, view: &views", "now: &now, entry: &now, view: &views", CALLS, "old in a callee's give means after the call"),
    ("src/symex.rs", "for s in info.slots.iter().filter(|s| **s < depth) {", "for s in info.slots.iter().filter(|_| false) {", CALLS, "a loop remembers a stack slot it replaced"),
    ("src/symex.rs", "Fact { promised: true, mem", "Fact { promised: false, mem", CALLS, "callers do not notice that they rely on a promise"),
    ("src/symex.rs", "mem: is.mem || !firm", "mem: is.mem", CALLS, "safety rests on a need that L0 does not check"),
    ("src/calls.rs", "if reaches(n, &b.name, all, &mut vec![]) {", "if false {", CALLS, "recursion"),
    ("src/flow.rs", "(self.stack.len() == o.stack.len()).then_some(r)", "Some(r)", CALLS, "different stack depths meet"),
    ("src/flow.rs", "deepest = deepest.max(c.b.stack.saturating_add(saved + 8));", "deepest = deepest.max(saved + 8);", CALLS, "stack used by a callee is not counted"),
    ("src/flow.rs", "k.regs[*r as usize] = Know::Int(0);", "let _ = r;", CALLS, "clobbered registers are still known"),
    ("src/flow.rs", "        k.flags = 0;\n    }\n", "    }\n", CALLS, "flags survive a call"),
    ("src/flow.rs", "(Ty::Region { mutable: true, .. }, Know::Ptr(p) | Know::Near(p)) if !self.rs[p].mutable => {", "(Ty::Region { mutable: true, .. }, Know::Ptr(p) | Know::Near(p)) if false && !self.rs[p].mutable => {", CALLS, "a read-only region is passed as writable"),
    ("src/flow.rs", "callees[n].b.ins.iter().filter(mutable).for_each(|x| through(x.reg.0));", "callees[n].b.ins.iter().filter(mutable).take(0).for_each(|x| through(x.reg.0));", CALLS, "a loop forgets that its call writes memory"),
    ("src/check.rs", "let most = if relies && !h { Level::None } else { l };", "let most = l;", CALLS, "safety rests on an unproven promise"),
    ("src/check.rs", "level = level.min(most);", "let _ = most;", CALLS, "a caller keeps its level whatever it calls"),
    ("src/model.rs", "Op::Imul | Op::Mul => CF | OF,", "Op::Imul | Op::Mul => ALL_FLAGS,", CPU, "zf is called known after imul"),
    ("src/model.rs", "known(disj(ult(r, a), conj(carry(), eq(r, a))), r, of_add(a, r))", "known(ult(r, a), r, of_add(a, r))", CPU, "adc loses a carry"),
    ("src/model.rs", "disj(get(f.zf), differ(get(f.sf), get(f.of)))", "differ(get(f.sf), get(f.of))", CPU, "jle is jl"),
    ("src/model.rs", "Op::Sar => (sx(w, ext(w - 1, k, a)), bit(k - 1, a)),", "Op::Sar => (zx(w, ext(w - 1, k, a)), bit(k - 1, a)),", CPU, "sar shifts in zeros"),
    ("src/encode.rs", "i32::try_from(start(c) as i64 - end as i64).unwrap()", "i32::try_from(start(c) as i64 - end as i64 + 1).unwrap()", CPU, "call lands one byte late"),
    ("src/term.rs", "N::Splice(old, lo, len, new) => ite(ult(sub(i, lo), len), sel(new, i), sel(old, i)),", "N::Splice(old, lo, len, new) => ite(ule(sub(i, lo), len), sel(new, i), sel(old, i)),", CALLS + TERMS, "a callee's memory is one byte too long"),
    ("src/term.rs", "N::Store(a, j, v) if spliced(a) => ite(eq(i, j), v, sel(a, i)),", "N::Store(a, _, _) if spliced(a) => sel(a, i),", CALLS + TERMS, "a store after a call is lost"),
    ("src/edit.rs", "    check_uses(uses, &o.blocks)?;\n", "", CALLS, "stale callee headers are accepted"),
    ("src/main.rs", "if d.new_header {", "if false && d.new_header {", CALLS, "callers are not checked after a header change"),
]


def run(d, bugs):
    out = []
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        cmd = ["cargo", "test", "--locked", "--no-fail-fast", *tests, "--", "--skip", "accepted_mutants", "--skip", "solver_seed", "--skip", "iced_agrees", "--skip", "objdump_agrees", "--skip", "memory_forms"]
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
