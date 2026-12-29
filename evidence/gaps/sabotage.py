"""Plant bugs that both solvers would miss, in a copy under /tmp, and see whether `tests/walk.rs` and `tests/rules.rs` notice.

Run from anywhere; about ten minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-gaps")
WALK = ["--test", "walk"]
RULES = ["--test", "rules"]
BUGS = [
    ("src/symex.rs", "            st.mem[*r] = arr_var();\n", "", WALK, "a loop remembers memory that it writes"),
    ("src/symex.rs", "                _ => forget(kinds.regs[*r as usize], reg_name((*r, 64))),", "                _ => { let _ = forget(kinds.regs[*r as usize], reg_name((*r, 64))); continue }", WALK, "a loop remembers registers that it writes"),
    ("src/symex.rs", "yes.facts.push(Fact::new(Formula::plain(t)));", "yes.facts.push(Fact::new(Formula::plain(not(t))));", WALK, "a jump is taken when it is not"),
    ("src/symex.rs", "            b = zx(32, b);", "            b = sx(32, b);", WALK, "movzx copies the sign"),
    ("src/symex.rs", "        st.flags = out.flags;", "        if x.op != Op::Neg { st.flags = out.flags; }", WALK, "neg leaves the flags"),
    ("src/symex.rs", "moved(st.mem[from], sub(src, at))", "moved(st.mem[from], sub(at, src))", WALK, "rep movsb reads from the wrong place"),
    ("src/symex.rs", "st.regs[model::RCX as usize] = Val::Int(b64(0));", "let _ = n;", WALK, "rep leaves the count"),
    ("src/symex.rs", "st.mem[p] = splice(st.mem[p], parts[k].0, parts[k].1, now[k]);", "let _ = p;", WALK, "memory written by a callee is remembered"),
    ("src/symex.rs", "            st.regs[model::RDX as usize] = Val::Int(h);", "            let _ = h;", WALK, "mul leaves rdx"),
    ("src/symex.rs", "store(mem, add(off, b64(k as u64)), b)", "store(mem, add(off, b64(15 - k as u64)), b)", WALK, "a vector is stored backwards"),
    ("src/symex.rs", "Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { sub(off, v) })", "Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { add(off, v) })", WALK, "sub moves a pointer up"),
    ("src/term.rs", "        N::Moved(a, k) => sel(a, add(i, k)),", "        N::Moved(a, k) => sel(a, sub(i, k)),", RULES, "moved memory goes the wrong way"),
    ("src/term.rs", "if x == y && m == n + 1 =>", "if x == y && m > n =>", RULES, "parts with a hole between them are joined"),
    ("src/term.rs", "N::Zx(_, x) if lo >= width(x) => bv(hi - lo + 1, 0),", "N::Zx(_, x) if hi >= width(x) => bv(hi - lo + 1, 0),", RULES, "low bits of a widened number are lost"),
    ("src/term.rs", "        (Some(x), _) if x == mask(width(a)) => bool(false),", "        (Some(x), _) if x >= mask(width(a)) - 1 => bool(false),", RULES, "nothing is above the second largest number"),
    ("src/term.rs", "        _ if matches!(node(b), N::Sub(_, q) if q == a) => kids(node(b))[0],", "        _ if matches!(node(b), N::Sub(p, _) if p == a) => kids(node(b))[1],", RULES, "a sum with a difference"),
    ("src/term.rs", "i.0 == j.0 && i.1 != j.1", "i.0 != j.0 || i.1 != j.1", RULES, "places with other names count as different"),
]


def run(d, bugs):
    out = []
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
