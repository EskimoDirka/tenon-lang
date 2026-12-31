"""Break the first part of milestone 5 on purpose (second solver, C output, region limit, signed reviews,
the contract language and secrets),
one line at a time, in a copy under /tmp, and see whether the tests notice.

With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab5")
BUILD = ["--test", "build"]
TERMS = ["--test", "terms", "--", "fixed_places"]
LANG = ["--test", "language"]
KEYS = ["--test", "changes", "--", "issuer", "another_agent", "second_name"]


def programs(*names):
    return ["--test", "programs", "--", *names]


BUGS = [
    ("src/solve.rs", "Ok(got) if got == want => {}", "Ok(_) => {}", BUILD, "the second solver is asked but not heard"),
    ("src/solve.rs", "Ok(got) if got == want => {}", "Ok(got) if got == want || got != \"sat\" && got != \"unsat\" => {}", BUILD, "a second solver without an answer counts as agreement"),
    ("src/solve.rs", "        pinned(\"Bitwuzla\", &path, 0, BITWUZLA_VERSION)?;\n", "", BUILD, "any version of the second solver will do"),
    ("src/solve.rs", "|| var(64)), (i % 8) as u8),", "|| var(64)), 0),", TERMS, "bytes of a word are mixed up"),
    ("src/solve.rs", "word.entry(i / 8)", "word.entry(0)", TERMS, "all words of a region are one"),
    ("src/main.rs", "Solver::both()", "Solver::new()", BUILD, "build uses one solver"),
    ("src/main.rs", "    if c.ok {\n        let all: Vec<&Block>", "    if true {\n        let all: Vec<&Block>", BUILD, "build writes unproven code"),
    ("src/cabi.rs", "const ARGS: [u8; 6] = [7, 6, 2, 1, 8, 9];", "const ARGS: [u8; 6] = [7, 6, 1, 2, 8, 9];", BUILD, "two C arguments swapped"),
    ("src/cabi.rs", "[o] if o.reg.0 == crate::model::RAX =>", "[o] =>", BUILD, "a result in another register"),
    ("src/cabi.rs", "const KEPT: [u8; 6] = [3, 5, 12, 13, 14, 15];", "const KEPT: [u8; 5] = [5, 12, 13, 14, 15];", BUILD, "C's rbx is lost"),
    ("src/contract.rs", "if long {\n                    return Err(TooLong);", "if long {", programs("long_ranges"), "a long forall counts as tested"),
    ("src/check.rs", "Some(Ok(d)) if d.skipped => t.skipped += 1,", "", programs("long_ranges"), "a skipped run counts as passed"),
    ("src/check.rs", ".skip((k - 1) % PARTS).step_by(PARTS)", ".skip((k - 1) % PARTS + 1).step_by(PARTS)", programs("every_claim"), "the first claim is never proved"),
    ("src/check.rs", "if flow.is_ok() { 2 * PARTS + 1 } else { 1 }", "if flow.is_ok() { 2 * PARTS } else { 1 }", programs("every_claim"), "one part of the claims is dropped"),
    ("src/check.rs", "is_some_and(|p| o.d.msg.ends_with(p.as_str()))", "is_some_and(|_| true)", programs("ring_buffer"), "a failed run is blamed on another place"),
    ("src/keys.rs", "return if once && ", "return if ", KEYS, "an issuer may be listed twice"),
    ("src/edit.rs", "log.issuers.iter().all(|i| rest.any(|k| k == i))", "log.issuers.iter().all(|i| known.contains(i))", KEYS, "issuers in any order"),
    ("src/edit.rs", "if log.lines > 0 && (!in_order ||", "if log.lines > 0 && (false ||", KEYS, "a log may name an unknown issuer"),
    ("src/log.rs", "self.issuer = Some(issuer.clone());", "self.issuer.get_or_insert(issuer.clone());", KEYS, "old certificates still count"),
    ("src/log.rs", "(self.lines > 0 && self.issuer.is_none())", "false", KEYS, "an unsigned log becomes signed later"),
    ("src/contract.rs", "self.need(s, ult(c, b64(64)));", "", LANG, "a shift by 64 or more counts as defined"),
    ("src/contract.rs", "self.need(s, ule(i, d[0].end));", "", LANG, "a sequence has no end"),
    ("src/contract.rs", "self.need(s, not(below(&a, &c)));", "", LANG, "a wide difference may go below zero"),
    ("src/long.rs", "disj(ult(*x, *y), conj(low, eq(*x, *y))))", "disj(ult(*x, *y), low))", LANG, "wide comparison"),
    ("src/long.rs", "if as_bool(carry) == Some(false) { ult(r, *x) } else { carry_out(*x, *y, r) }", "ult(r, *x)", LANG, "a carry gets lost"),
    ("src/contract.rs", "let (a, b) = (arm(c, a), arm(not(c), b));", "let (a, b) = (arm(c, a), arm(c, b));", LANG, "else is judged as if chosen by then"),
    ("src/term.rs", "unfold_after(t, add(i, b64(u64::MAX)))", "unfold_after(t, i)", LANG, "an element comes from itself"),
    ("src/term.rs", "position(|x| x == d)", "position(|x| x.iter().zip(d).all(|(x, d)| x.step == d.step))", LANG, "sequences with another start are one"),
    ("src/term.rs", "matches!(node(t), N::Sel(..) | N::Seq(..))", "matches!(node(t), N::Sel(..))", LANG, "safety rests on a sequence"),
    ("src/check.rs", "later.extend(cx.sequence(q).1.into_iter()", "later.extend(cx.sequence(q).1.into_iter().take(0)", LANG, "definitions of sequences are not checked"),
    ("src/contract.rs", "bytes % 8 != 0 || !(2..=WIDEST).contains(&(bytes / 8))", "bytes % 8 != 0 || bytes / 8 > WIDEST", LANG, "a wide number may be empty"),
    ("src/check.rs", "good.into_iter().filter(|x| passes(&x.1, all, None, sv) == Some(true))", "good.into_iter()", ["--test", "programs", "--", "repairs", "too_far"], "a repair is offered after half a check"),
    ("src/check.rs", "runs_well(&x.1)).take(n)", "runs_well(&x.1)).take(1)", ["--test", "programs", "--", "repairs", "too_far"], "only the first repair is tried"),
    ("src/check.rs", "        sv.learn(x.into_inner().unwrap(), true);\n    }\n    if done.contains", "        drop(x);\n    }\n    if done.contains", ["--test", "programs", "--", "repairs"], "questions about repairs are not counted"),
    ("src/secret.rs", "Kind::Jcc(..) if t.flags =>", "Kind::Jcc(..) if false =>", LANG, "a jump on a secret"),
    ("src/secret.rs", "        out |= i.op.reads_flags() != 0 && t.flags;\n", "", LANG, "a carry forgets the secret"),
    ("src/secret.rs", "t.mem[p] |= out;", "", LANG, "memory forgets the secret"),
    ("src/secret.rs", "t.flags = out || keeps_some && t.flags;", "t.flags = out;", LANG, "a rotate clears the flags' secret"),
    ("src/secret.rs", "out || *w < 32 && t.regs[*r as usize]", "out", LANG, "a byte write clears a whole register"),
    ("src/secret.rs", "        self.regs.iter_mut().zip(o.regs).for_each(|(a, b)| *a |= b);\n", "", LANG, "ways that meet forget a secret"),
    ("src/secret.rs", "t.regs[r as usize] = any;", "t.regs[r as usize] = false;", LANG, "a callee launders a secret"),
    ("src/secret.rs", "if hot && !c.b.secret", "if false && !c.b.secret", LANG, "a callee need not keep the secret"),
    ("src/check.rs", "if good(&ran) { ran } else { again.next().unwrap() }", "ran", ["--test", "changes", "--", "missing_proof"], "tests count a broken `inv` as a broken contract"),
    ("tools/check-trust.py", "if fingerprint(base) != fingerprint(head):", "if False:", None, "trusted code may change without review"),
    ("tools/check-trust.py", "and show(base, f) != show(head, f):", "and False:", None, "the issuer may change without Ron"),
    ("tools/check-trust.py", "if log[0][\"do\"] != \"trust\":", "if False:", None, "a program may have an unsigned log"),
    ("tools/check-trust.py", "a[\"print\"] == want and", "", None, "any approval will do"),
    ("tools/check-trust.py", " and a[\"line\"] > old", "", None, "an old approval counts again"),
    ("tools/check-trust.py", '"--is-ancestor", base, head', '"--is-ancestor", base, base', None, "the base may have moved on"),
    ("tools/check-trust.py", 'HARMLESS = ("bench/",', 'HARMLESS = ("bench/", ".cargo/",', None, "a build setting is not trusted"),
    ("tools/check-trust.py", "programs/[A-Za-z0-9_]+", "programs/[A-Za-z0-9_/]+", None, "programs may hide in a folder below"),
    ("tools/check-trust.py", 'mode not in ("100644", "100755") or', "", None, "links are allowed"),
    ("tools/check-trust.py", "programs/[A-Za-z0-9_]+", "programs/[A-Za-z0-9_.]+", None, "programs may hide behind a dot"),
    ("src/main.rs", "match std::fs::remove_file(name) {", "match std::fs::metadata(name).map(|_| ()) {", ["--test", "build"], "a refused build leaves old code"),
    ("src/edit.rs", "if log.of_program {", "if false {", KEYS, "a program's log counts as a log of reviews"),
]


def run(d, bugs):
    out = []
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        if tests:
            r = subprocess.run(["cargo", "test", "--locked", "--no-fail-fast", *tests], cwd=d, capture_output=True, text=True, timeout=600)
            fails = re.findall(r"^test (\S+) \.\.\. FAILED", r.stdout, re.M)
        else:
            subprocess.run(["cargo", "build", "--locked"], cwd=d, check=True, capture_output=True)
            r = subprocess.run(["tests/check-trust.sh", "target/debug/tenon"], cwd=d, capture_output=True, text=True)
            fails = ["check-trust.sh"] if r.returncode else []
        out.append(("COMPILE?" if "could not compile" in r.stderr else "CAUGHT" if fails else "MISSED", why, fails[:3]))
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
        # A test keeps the path of the program it runs. Build the tests anew, or they run the unbroken one.
        for t in [*(d / "tests").glob("*.rs"), d / "src/lib.rs"]:
            t.touch()
        dirs.append(d)
    # A script that fails anyway would seem to catch everything.
    subprocess.run(["cargo", "build", "--locked"], cwd=dirs[0], check=True, capture_output=True)
    subprocess.run(["tests/check-trust.sh", "target/debug/tenon"], cwd=dirs[0], check=True)
    with ThreadPoolExecutor(n) as ex:
        res = sum(ex.map(run, dirs, [BUGS[k::n] for k in range(n)]), [])
    print(sum(r[0] == "CAUGHT" for r in res), "of", len(res), "caught")
    shutil.rmtree(WORK)
    sys.exit(any(r[0] != "CAUGHT" for r in res))
