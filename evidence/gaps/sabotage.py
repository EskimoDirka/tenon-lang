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
ENC = ["--test", "encoder"]
NAMES = ["--test", "changes"]
PROG = ["--test", "programs", "--", "rejected", "loose"]
LANG = ["--test", "language", "--", "wipe", "secret"]
REP = ["--test", "rep"]
# Scripts, not Rust tests.
COMMITS = "tests/check-commits.sh"
TRUST = "cargo build -q --release --locked && tests/check-trust.sh target/release/tenon"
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
    # The checker changes of D93 to D95.
    ("src/decode.rs", "if !same {", "if false {", ENC, "bytes that say something else are confirmed"),
    ("src/decode.rs", "c == d && label(l) == Some(end + far)", "c == d", ENC, "a jump may lead anywhere"),
    ("src/decode.rs", "block(n) == Some(end + far)", "true", ENC, "a call may lead anywhere"),
    ("src/decode.rs", "if at != image.len() || ", "if ", ENC, "code behind the last block"),
    ("src/decode.rs", "(self.r + self.x == 0).then_some(n + self.b)", "Some(n + self.b)", ENC, "an unneeded prefix byte"),
    ("src/log.rs", "if let Some(n) = other {", "if let (Some(n), false) = (other, true) {", NAMES, "a key signs under two names"),
    ("src/log.rs", "self.keys.get(name).is_some_and(|k| k != key)", "false", NAMES, "a name has two keys"),
    ("src/log.rs", "                st.met(&e.by, &key).map_err(bad)?;", "                let _ = &key;", NAMES, "a log written by hand may break the rule"),
    ("src/keys.rs", "mode() & 0o077 != 0", "mode() & 0o007 != 0", NAMES, "the group may read a key file"),
    ("src/keys.rs", "if l != line && (n == name || k == key) {", "if l != line && n == name {", NAMES, "the issuer gives a key a second name"),
    ("src/keys.rs", "if l != line && (n == name || k == key) {", "if l != line && k == key {", NAMES, "the issuer gives a name a second key"),
    ("src/check.rs", "let others: Vec<&Loose> = b.loose.iter().filter(|x| !std::ptr::eq(*x, l)).collect();", "let others: Vec<&Loose> = b.loose.iter().collect();", NAMES, "every `loose` line counts as unneeded"),
    ("src/check.rs", "if without.all(", "if false && without.all(", PROG, "unneeded `loose` lines pass"),
    ("src/log.rs", ' || l.starts_with("  reveal ")', "", NAMES, "`reveal` needs no approval in a log"),
    ("src/syntax.rs", "loose.or(b.reveal.first().map(|x| (x.1, \"reveal\")))", "loose", LANG, "`reveal` needs no approval without a log"),
    ("src/secret.rs", "        if !copy && t.regs[RAX as usize] {", "        if false {", REP, "a fill with a secret byte"),
    ("src/secret.rs", "            t.flags = c.b.wipe.is_none();", "            t.flags = false;", LANG, "a callee leaves its flags"),
    ("src/secret.rs", "            *s = n > 0 && (*s || c.b.wipe.is_none());", "            *s = n > 0 && *s;", LANG, "a callee leaves its stack"),
    ("src/secret.rs", "            *s = n > 0 && (*s || c.b.wipe.is_none());", "            *s = n > 0 && c.b.wipe.is_none();", LANG, "a callee did not use its stack"),
    ("src/secret.rs", "        if c.b.clobber_flags {\n            t.flags", "        if true {\n            t.flags", LANG, "a callee did not touch the flags"),
    ("src/secret.rs", "        start.flags = true;\n", "", LANG, "flags of the caller stay as they were"),
    ("src/secret.rs", "            t.old[r as usize] = c.b.wipe.is_none() && !", "            t.old[r as usize] = false && !", LANG, "a callee leaves its registers"),
    ("src/secret.rs", "filter(|r| t.regs[**r as usize] || t.old[**r as usize])", "filter(|r| t.regs[**r as usize])", LANG, "a register of the caller is left behind"),
    ("src/secret.rs", "any(|x| x.reg == (r as u8, 64))", "any(|x| x.reg.0 as usize == r)", LANG, "the rest of a narrow input"),
    ("src/secret.rs", "            if self.rs[p].len == Len::Num(*len) && self.rs[p].elem == *elem {", "            if true {", LANG, "a part of a region is revealed"),
    ("src/secret.rs", "self.rs[p].len == Len::Num(*len) && self.rs[p].elem == *elem", "self.rs[p].len == Len::Num(*len)", LANG, "a part of a region with longer elements is revealed"),
    ("src/contract.rs", "b.outs.iter().find(|o| o.reg.1 != 64)", "b.outs.iter().find(|o| o.reg.1 > 64)", LANG, "the rest of a narrow result"),
    ("src/secret.rs", ".take(1 + c.b.stack as usize / 8)", ".take(1)", LANG, "only the return address of a callee counts"),
    ("src/secret.rs", "t.regs[*r as usize] || t.old[*r as usize];", "t.regs[*r as usize];", LANG, "the caller's registers stay on the stack"),
    ("src/secret.rs", "            t.old[*r as usize] &= *w < 32;", "            t.old[*r as usize] = false;", LANG, "a narrow write replaces the register"),
    ("src/secret.rs", "                t.old[*r as usize] = t.slots.get(t.stack.len()).is_some_and(|s| *s);\n", "", LANG, "a popped register is known"),
    ("src/secret.rs", "        self.slots.iter_mut().zip(&o.slots).for_each(|(a, b)| *a |= b);\n", "", LANG, "slots differ between two ways"),
    ("src/secret.rs", "        if t.flags && self.b.clobber_flags {\n            self.bad(\"the flags may", "        if false {\n            self.bad(\"the flags may", LANG, "flags are left behind"),
    ("tools/check-commits.py", '"GIT_NO_REPLACE_OBJECTS": "1", ', "", COMMITS, "a replace ref hides a commit"),
    ("tools/check-commits.py", '"GIT_GRAFT_FILE": os.devnull + "/none"', '"X": ""', COMMITS, "a graft hides a commit"),
    ("tools/check-trust.py", "if n > old and issuer != issuers[-1]:", "if False:", TRUST, "an old issuer still counts"),
    ("tools/check-trust.py", "if names.setdefault(e[\"key\"], e[\"by\"]) != e[\"by\"]:", "if False:", TRUST, "one key signs under two names in two logs"),
]


def run(d, bugs):
    out = []
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        script = isinstance(tests, str)
        r = subprocess.run(["sh", "-c", tests] if script else ["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = [t.strip().splitlines()[-1]] if script and r.returncode else re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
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
