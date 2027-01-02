"""Break the code of D159 (definitions that several blocks share) on purpose, in a copy under /tmp, and see whether
tests/sets.rs notices. Run from anywhere; about 10 minutes. With words as arguments, only the bugs whose description
contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-sets")
SETS = ["--test", "sets"]
BUGS = [
    ("src/edit.rs", "if !other.is_empty() {", "if false {", SETS, "a set can change contracts without an approval"),
    ("src/edit.rs", "Some(s) if set_rev(s) != base => {", "Some(s) if false && set_rev(s) != base => {", SETS, "a set that changed meanwhile is overwritten"),
    ("src/edit.rs", "if print_block(&f.blocks[0]) == print_block(&b) =>", "if true || f.blocks.len() == 1 =>", SETS, "an approved block gets what the sets say now"),
    ("src/edit.rs", "header, text: print_block(&new) };", "header, text: text.into() };", SETS, "a proposal does not show what it means"),
    ("src/syntax.rs", "    header(b, true) + &if b.trusted()", "    header(b, false) + &if b.trusted()", SETS, "fingerprints, the log and callers do not see what a set says"),
    ("src/syntax.rs", "if needed.contains(n) {", "if true {", SETS, "a block gets every line of a set"),
    ("src/syntax.rs", "                needs(&mut e, params, &mut needed);\n", "", SETS, "what a needed line needs itself is left out"),
    ("src/syntax.rs", "found.iter_mut().for_each(|d| aside(&mut d.1.e, &mut d.2, &taken));", "let _ = taken;", SETS, "parameters keep names that the block has"),
    ("src/syntax.rs", "if own.contains(n) || found.iter().any(|d| d.0 == *n) {", "if false {", SETS, "two meanings for one name"),
    ("src/syntax.rs", "        crate::contract::resolve(&alone)?;\n", "", SETS, "lines of a set can name what only a block has"),
    ("src/syntax.rs", "if found.len() == before {", "if false {", SETS, "a `use` line without need"),
    ("src/syntax.rs", "|| known.iter().any(|s| s.name == b.name)", "", SETS, "a block and a set with one name"),
    ("src/check.rs", "errors.push(Diag::new(\"E-PARSE\", 1, \"no blocks\").into());", "", SETS, "a file without blocks passes"),
    ("src/edit.rs", "if at.is_none() && o.sets.iter().any(|s| s.name == p.id) {", "if false {", SETS, "an approval adds a block with the name of a set"),
    ("src/syntax.rs", "needs(&mut e, params, &mut needed);", "needs(&mut e, &[], &mut needed);", SETS, "a parameter counts as a name of the set"),
    ("src/syntax.rs", "needs(&mut d.1.e, &d.2, &mut needed)", "needs(&mut d.1.e, &[], &mut needed)", SETS, "a parameter of the block's own line counts as a name of the set"),
    ("src/syntax.rs", "let inside = [own, &[var.clone()]].concat();", "let inside = own.to_vec();", SETS, "the variable of a `forall` counts as a name of the set"),
    ("src/syntax.rs", "let var = [q.var.clone()];", "let var: [String; 0] = [];", SETS, "the variable of a `seq` counts as a name of the set"),
    ("src/edit.rs", "o.blocks.iter().zip(&after).filter(", "o.blocks.iter().zip(&after).take(1).filter(", SETS, "only the first block keeps its contract"),
    ("src/syntax.rs", "        _ => parts(e).into_iter().for_each(|x| rename(x, old, new)),", "        Expr::If(c, ..) => rename(c, old, new),\n        _ => parts(e).into_iter().for_each(|x| rename(x, old, new)),", SETS, "a parameter gets its new name only in the condition of an `if`"),
    ("src/syntax.rs", "b.live.iter_mut().map(|l| (&mut l.rule, l.line)).collect()", "vec![]", SETS, "`live` lines are left out"),
]


def run(d, bugs):
    out = []
    subprocess.run(["cargo", "test", "--release", "--locked", "--no-run", "--test", "sets"], cwd=d, capture_output=True, check=True)
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        try:
            r = subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=900)
            t = r.stdout + r.stderr
        except subprocess.TimeoutExpired:
            # A right program whose proof does not end is not accepted either.
            t = "test without_an_end ... FAILED"
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append("CAUGHT" if fails else "COMPILE?" if "test result" not in t else "MISSED")
        print(out[-1], "-", why, fails[:3], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    bugs = [b for b in BUGS if not sys.argv[1:] or any(w in b[4] for w in sys.argv[1:])]
    dirs = [WORK / str(i) for i in range(2)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence", "target"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[i::2] for i in range(2)]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
