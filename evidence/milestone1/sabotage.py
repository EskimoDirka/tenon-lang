"""Break the milestone 1 code on purpose, one line at a time, in a copy under /tmp, and see whether the tests notice.

With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab1")
CPU = ["--test", "hardware", "--test", "encoder"]
TERMS = ["--test", "terms"]
PROGRAMS = ["--test", "programs"]
BUGS = [
    ("src/model.rs", "let of_sub = |a, r| neg(and(xor(a, b), xor(a, r)));", "let of_sub = |a, r| neg(and(xor(a, b), xor(b, r)));", CPU, "the overflow flag of sub"),
    ("src/model.rs", "Cond::Be => disj(get(f.cf), get(f.zf))", "Cond::Be => get(f.cf)", CPU, "jbe is jb"),
    ("src/model.rs", "        32 => zx(64, v),\n", "", CPU, "a 32-bit write keeps the upper half"),
    ("src/encode.rs", "if low8 {\n        rex |= 0x40;", "if false {\n        rex |= 0x40;", CPU, "sil means dh"),
    ("src/encode.rs", "0 if m.base & 7 != 5", "0", CPU, "rbp as a base without a displacement"),
    ("src/model.rs", "conj(ule(s, bytes), ule(off, sub(bytes, s)))", "ule(add(off, s), bytes)", PROGRAMS, "the bounds rule overflows"),
    ("src/symex.rs", "                _ => forget(kinds.regs[*r as usize], reg_name((*r, 64))),", "                _ => { let _ = forget(kinds.regs[*r as usize], reg_name((*r, 64))); continue }", PROGRAMS, "a loop remembers registers that it writes"),
    ("src/symex.rs", "            st.mem[*r] = arr_var();\n", "", PROGRAMS, "a loop remembers memory that it writes"),
    ("src/symex.rs", "st.facts.push(Fact { mem: true, ..Fact::new(is) });", "st.facts.push(Fact { mem: false, ..Fact::new(is) });", PROGRAMS, "safety rests on memory contents"),
    ("src/term.rs", "        _ if a == b => bool(false),\n        _ => mk(N::Ult", "        _ if a == b => bool(true),\n        _ => mk(N::Ult", TERMS, "a number is below itself"),
    ("src/flow.rs", "if i.op.sets_flags() => 0,", "if i.op.sets_flags() => 15,", PROGRAMS, "flags are known after pointer arithmetic"),
    ("src/flow.rs", "if inside(to) && to != h && !inside(from)", "if false && inside(to) && to != h && !inside(from)", PROGRAMS, "a jump into the middle of a loop"),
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
