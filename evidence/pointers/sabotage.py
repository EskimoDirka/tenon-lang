"""Break the code for `ptr` on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about four minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-pointers")
TESTS = ["--test", "pointers", "--", "--exact", "accepted", "rejected", "a_false_promise_holds_the_caller_back", "allocators_are_proven_and_used"]
BUGS = [
    ("src/symex.rs", "            self.ob(st, true, Diag::new(\"E-NULL\", it.line, m), goal.clone(), &[]);\n", "            let _ = m;\n", "null is not asked about"),
    ("src/symex.rs", "conj(eq(and(off, b64(elem as u64 - 1)), b64(0)), ult(off, bytes))", "{ let _ = elem; ult(off, bytes) }", "the middle of an element counts"),
    ("src/symex.rs", "b64(0)), ult(off, bytes))", "b64(0)), ule(off, bytes))", "the end of the region counts as an element"),
    ("src/symex.rs", "zf: Some(null), ..", "zf: Some(not(null)), ..", "the test is the wrong way round"),
    ("src/symex.rs", "st.regs[d as usize] = Val::Int(sub(a, b));", "st.regs[d as usize] = Val::Int(sub(b, a));", "the distance is negative"),
    ("src/symex.rs", "let off = sub(off, parts[k].0);", "", "an argument counts from the caller's region"),
    ("src/symex.rs", "self.ob(st, true, bad(m), goal.clone(), &show);\n            st.facts.push(Fact::new(goal));\n            names.insert(x.name", "let _ = m;\n            st.facts.push(Fact::new(goal));\n            names.insert(x.name", "where an argument leads is not asked about"),
    ("src/symex.rs", "near(at[k].0, v, rs[k].elem, at[k].1)", "near(at[k].0, v, rs[k].elem, b64(0))", "a result counts from the start of the caller's region"),
    ("src/symex.rs", "Val::Near(p, eq(var(8), bv(8, 0)), v),", "Val::Near(p, bool(false), v),", "a loop turns null into a pointer"),
    ("src/symex.rs", "Val::Int(v) => (bool(true), b64(0), eq(v, b64(0))),", "Val::Int(_) => (bool(true), b64(0), bool(true)),", "any number counts as null"),
    ("src/symex.rs", "            self.ob(&st, true, Diag::new(\"E-OUT\", o.line, m), Formula::plain(goal), &[]);\n", "            let _ = m;\n", "where a result leads is not asked about"),
    ("src/symex.rs", "ite(null, b64(u64::MAX), shr(off", "ite(null, b64(0), shr(off", "null counts as element 0"),
    ("src/symex.rs", "conj(eq(x, y), conj(implies(n, m), implies(m, n)))", "{ let _ = (n, m, x, y); bool(true) }", "a changed pointer is not noticed"),
    ("src/contract.rs", "disj(eq(p, b64(u64::MAX)), ult(p, len))", "ult(p, len)", "a result is never null for the caller"),
    ("src/flow.rs", "if home.is_some() && home != at.region() {", "if false && home != at.region() {", "an argument may lead into another region"),
    ("src/flow.rs", "at if to.is_some() && at.region() == to => {}", "at if to.is_some() && at.region().is_some() => {}", "a result may lead into another region"),
    ("src/flow.rs", "k.flags = ZF;", "k.flags = crate::model::ALL_FLAGS;", "the sign of an address is known"),
    ("src/flow.rs", "            if a == b {\n                k.regs", "            if a == b || a != b {\n                k.regs", "the distance of two regions is known"),
    ("src/flow.rs", "                if let Opnd::Reg((s, 64)) = x.src {\n                    out.push(s);\n                }\n", "", "distance from null is not noticed"),
    ("src/flow.rs", "            out.extend(regions.map(|x| x.reg.0));", "            let _ = regions;", "null as a region is not noticed"),
    ("src/flow.rs", "Know::Ptr(p) | Know::Near(p) if write && !self.rs[p].mutable", "Know::Ptr(p) if write && !self.rs[p].mutable", "a write through a pointer into a read-only region"),
    ("src/flow.rs", "for r in [Some(RDI), copy.then_some(RSI)]", "for r in [None, copy.then_some(RSI)]", "a filled pointer is still asked for null"),
    ("src/flow.rs", "for r in [Some(RDI), copy.then_some(RSI)]", "for r in [Some(RDI), None]", "a copied pointer is still asked for null"),
    ("src/contract.rs", "        if matches!(x.ty, Ty::Ptr(_)) {\n            return bad(*line", "        if false {\n            return bad(*line", "a secret address"),
    ("src/interp.rs", "V::Ptr(at[k].0, at[k].1.wrapping_add(off))", "V::Ptr(at[k].0, off)", "the interpreter forgets where the part began"),
    ("src/native.rs", "u64::MAX => 0,", "u64::MAX => 1,", "null is 1 on the CPU"),
]


def run(d, bugs):
    out = []
    for f, a, b, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        r = subprocess.run(["cargo", "test", "--release", "--locked", *TESTS], cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append("CAUGHT" if fails else "COMPILE?" if "could not compile" in t else "MISSED")
        print(out[-1], "-", why, fails[:3], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    bugs = [b for b in BUGS if not sys.argv[1:] or any(w in b[3] for w in sys.argv[1:])]
    dirs = [WORK / str(i) for i in range(3)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[i::3] for i in range(3)]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
