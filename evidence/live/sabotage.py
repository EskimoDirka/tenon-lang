"""Break the code for `live` lines on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about five minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-live")
TESTS = ["--test", "live"]
BUGS = [
    ("src/symex.rs", "        self.touch(st, r, &meets, line);\n", "        let _ = meets;\n", "loads and stores are not asked about"),
    ("src/symex.rs", "            meets.push(m.size - 1);\n", "", "the last element of an access is forgotten"),
    ("src/symex.rs", "(0..m.size).step_by(elem as usize).collect()", "vec![0]", "only the first and last element count"),
    ("src/symex.rs", "        if elem > 1 {\n            meets", "        if elem > 8 {\n            meets", "a word that crosses into the next one"),
    ("src/symex.rs", "            x.touch_all(st, p, off, n, line);\n", "", "`rep` is not asked about"),
    ("src/symex.rs", "        st.facts.push(Fact::new(Formula::plain(ult(k, n))));\n", "        st.facts.push(Fact::new(Formula::plain(eq(k, b64(0)))));\n", "only the first byte of a fill counts"),
    ("src/symex.rs", "        self.pass_on(st, name, &names, (&rs, &at, &parts, &views), line);\n", "", "calls are not asked about"),
    ("src/symex.rs", "self.live(p, add(off, byte), &st.mem) else", "self.live(p, off, &st.mem) else", "only the first byte lent counts"),
    ("src/symex.rs", "let goal = eq(parts[j].1, b64(0));", "let goal = { let _ = j; bool(true) };", "a callee may change what the line reads"),
    ("src/symex.rs", "conj(implies(ours.m, theirs.m), implies(theirs.m, ours.m))", "implies(ours.m, theirs.m)", "our line may be stricter than the callee's"),
    ("src/symex.rs", "conj(implies(ours.m, theirs.m), implies(theirs.m, ours.m))", "implies(theirs.m, ours.m)", "our line may allow more than the callee's"),
    ("src/symex.rs", "None => (Formula::plain(bool(true)), format!(\"this", "None => (theirs.clone(), format!(\"this", "a missing line counts as the callee's"),
    ("src/symex.rs", "match self.live(p, add(off, byte), &now)", "match self.live(p, byte, &now)", "a part counts from the start of our region"),
    ("src/symex.rs", "let now: Vec<T> = self.e.regions.iter().map(|_| arr_var()).collect();\n            let its", "let now: Vec<T> = st.mem.to_vec();\n            let its", "lines are compared for memory as it is now"),
    ("src/symex.rs", "        for off in offs {\n            let Some((l, goal)) = self.live(r, *off, &st.mem)", "        for off in offs {\n            let Some((l, goal)) = self.live(r, *off, &self.e.mem)", "the line is about memory on entry"),
    ("src/symex.rs", "defined.extend(cx.live(l, i).1.into_iter()", "defined.extend(cx.live(l, i).1.into_iter().take(0)", "a line that makes no sense"),
    ("src/symex.rs", "names: &names, reg: &|_| unreachable!(), now: &later, entry: &mem, view: &[] };\n        let mut given", "names: &names, reg: &|_| unreachable!(), now: &mem, entry: &mem, view: &[] };\n        let mut given", "a line that makes sense only on entry"),
    ("src/contract.rs", "        if let Some((n, ..)) = b.defs.iter().find(|(n, c, _)| names_in", "        if let Some((n, ..)) = b.defs.iter().take(0).find(|(n, c, _)| names_in", "a `def` hides memory on entry"),
    ("src/contract.rs", "if b.live[..i].iter().any(", "if b.live[..0].iter().any(", "a second line for a region is ignored"),
    ("src/contract.rs", "            out.push(region.clone());\n            regions_read(ix, out)", "            regions_read(ix, out)", "what a line reads is not known"),
    ("src/interp.rs", "for (r, off, n) in m.touches(&b.body[i].kind).into_iter().filter(|_| !b.live.is_empty())", "for (r, off, n) in m.touches(&b.body[i].kind).into_iter().filter(|_| false)", "runs do not notice"),
    ("src/interp.rs", "                if we != they {\n", "                if false && we != they {\n", "runs do not notice at calls"),
    ("src/symex.rs", "Formula::plain(ult(n, b64(2)))", "{ let _ = n; Formula::plain(bool(true)) }", "`rep` may change the line under way"),
    ("src/interp.rs", "filter(|_| !parts[k].is_empty()).find(changed)", "find(changed)", "an empty part counts"),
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
