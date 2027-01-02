"""Break the code for ghost regions on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about six minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-ghosts")
TESTS = ["--test", "ghost", "--test", "list", "--test", "walk", "--", "ghost", "headers_with", "mistakes", "calls_pass", "no_instruction", "c_uses", "runs_of_lists", "code_cannot", "a_ghost", "a_loop", "only_a_ghost"]
BUGS = [
    ("src/symex.rs", "            self.obs.extend(def.into_iter().map(|d| undefined(&g.val, d, &st.facts)));\n", "            let _ = def;\n", "a new content of all elements without a meaning"),
    ("src/symex.rs", "            self.obs.extend(def.into_iter().map(|d| undefined(c, d, &st.facts)));\n        }\n        let (i, v)", "            let _ = def;\n        }\n        let (i, v)", "an element outside the ghost"),
    ("src/symex.rs", "st.facts.push(Fact { mem: true, ..is });\n            st.mem[k] = new;", "st.facts.push(Fact { mem: true, ..is });\n            let _ = new;", "`ghost forall` changes nothing"),
    ("src/symex.rs", "st.mem[k] = store_n(st.mem[k], elem_off(i, 8), v);", "let _ = v;", "`ghost` changes nothing"),
    ("src/symex.rs", "        // A ghost lies nowhere, so its length says nothing.\n        .filter(|r| !r.ghost)\n", "", "the length of a ghost is taken for small"),
    ("src/contract.rs", "Ty::Region { elem: 8, len: Len::Name(n), .. } => real(n),", "Ty::Region { elem: 8, len: Len::Name(n), .. } => real(n) || true,", "a length that no memory has"),
    ("src/contract.rs", "y.reg.0 < LOGS && matches!(&y.ty, Ty::Region { len: Len::Name(m)", "matches!(&y.ty, Ty::Region { len: Len::Name(m)", "another ghost vouches for the length"),
    ("src/contract.rs", "*n <= crate::model::MAX_REGION / 8,", "*n > 0,", "a length that wraps"),
    ("src/contract.rs", "load(new, elem_off(x, 8), 8), v)", "load(self.now[k], elem_off(x, 8), 8), v)", "the old content is as the new one should be"),
    ("src/contract.rs", "*lo != Expr::Num(0) || *hi != len ||", "*lo != Expr::Num(0) ||", "`ghost forall` over some of the elements"),
    ("src/contract.rs", "                Some(r) if r.ghost && r.mutable => {}", "                Some(r) if r.ghost => {}", "a read-only ghost changes"),
    ("src/contract.rs", "                Some(r) if r.ghost && r.mutable => {}", "                Some(r) if r.mutable => {}", "a `ghost` line changes memory"),
    ("src/contract.rs", "y.name == *to && y.reg.0 < LOGS && matches!", "y.name == *to && matches!", "a pointer into a ghost"),
    ("src/contract.rs", "enumerate().filter(|x| !x.1.ghost) {\n        let n = r.elem", "enumerate() {\n        let n = r.elem", "two results that differ in a ghost only"),
    ("src/check.rs", "filter(|(_, r)| r.mutable && !r.ghost && !all_loose(&r.name)) {", "filter(|(_, r)| r.mutable && !all_loose(&r.name)) {", "a ghost has to be fixed like a result"),
    ("src/flow.rs", "            Kind::Ghost(g) => through(b.ins", "            Kind::Ghost(g) if false => through(b.ins", "a loop forgets that it changes a ghost"),
    ("src/flow.rs", "                used.into_iter().for_each(|r| s.int(k, r));\n            }\n            Kind::Loop", "                let _ = used;\n            }\n            Kind::Loop", "a `ghost` line reads a register that holds nothing"),
    ("src/flow.rs", "self.bad(\"E-CALL\", format!(\"`{name}` takes the ghost", "(|_: &str, _: String| ())(\"E-CALL\", format!(\"`{name}` takes the ghost", "a call without the ghost that it needs"),
    ("src/symex.rs", "filter(|(_, r)| r.mutable) {\n            now[k] = arr_var();", "filter(|(_, r)| r.mutable && !r.ghost) {\n            now[k] = arr_var();", "a call leaves the ghosts of the block called as they were"),
    ("src/syntax.rs", "            r if r.0 >= GHOSTS => err(no,", "            r if r.0 >= GHOSTS => Ok(r),\n            r if r.0 > 99 => err(no,", "code names a ghost register"),
    ("src/interp.rs", "                        m.mem[k] = new;", "                        let _ = k;", "a run leaves ghosts as they are"),
    ("src/cabi.rs", " if self.b.ins.iter().any(|i| i.name == *region && i.reg.0 >= LOGS) => return None,", " if false && self.b.ins.iter().any(|i| i.name == *region && i.reg.0 >= LOGS) => return None,", "C is asked for a ghost"),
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
