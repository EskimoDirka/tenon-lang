"""Break the code of D156 (long computations done in two ways, sequences that go the same way) and D158 (the SHA
instructions, states that lie in memory) on purpose, in a copy under /tmp, and see whether
the tests notice.

Run from anywhere; about 25 minutes. With words as arguments, only the bugs whose description contains one of them.

Left out because nothing wrong follows, only a longer or an unsuccessful search: the choice of places, of facts for a
first try and of the inputs in `swept`; everything that they lead to is proven after that.
Also left out: that `in_step` asks whether both places are inside their sequences. A contract that speaks of others is
`C-UNDEF`, so this is a second lock.
And: that `each_place` takes the end from a condition on its own variable. It is the first condition of every `forall`.
And: that `in_step` knows its claim only at the places before. A step speaks of its own sequence at places before and of
others that are defined earlier, and those are parts of the claim with a proof of their own, so no wrong claim was found
that passes without this. The argument in D156 still rests on it.
And: that `in_step` proves every part of a claim. Lines are mostly taken apart before they get there.
And: the cycle test in `written_out`. Without it the checker does not end.
And: which facts `prove` and `prove_elements` leave out, when `swept` gives up, and where `back_to_known` starts. Fewer facts
never prove more."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-sha256")
WAY = ["--test", "steps", "the_same_way"]
PIECES = ["--test", "steps", "piece"]
TABLE = ["--test", "steps", "a_table"]
HASH = ["--test", "steps", "is_proven"]
RARE = ["--test", "steps", "a_rare_mistake"]
TERMS = ["--test", "terms", "zeros_after"]
SHA = ["--test", "sha", "--", "programs"]
CPU = ["--test", "sha", "--", "decoders", "the_cpu"]
CALL = ["--test", "sha", "calls_pass"]
ASKS = ["--test", "sha", "c_asks"]
EACH = ["--test", "sha", "every_written"]
ODD = ["--test", "sha", "rare_mistakes"]
FORGET = ["--test", "sha", "a_loop_forgets"]
PLACES = ["--test", "sha", "other_places"]
KNOWN = ["--lib", "a_name_gets"]
BUGS = [
    ("src/solve.rs", "end <= MOST && (0..end).all(", "end <= MOST && (1..end).all(", TABLE, "table: the first place is not looked at"),
    ("src/solve.rs", "end <= MOST && (0..end).all(", "end <= MOST && (0..end - 1).all(", TABLE, "table: the last place is not looked at"),
    ("src/solve.rs", "return [c, not(c)].into_iter().all(", "return [c, not(c)].into_iter().any(", WAY, "same way: one of two cases is enough"),
    ("src/solve.rs", "return [c, not(c)].into_iter().all(", "return [c].into_iter().all(", WAY, "same way: the other case is forgotten"),
    ("src/solve.rs", "ite(eq(i, b64(0)), d.first, step_at(", "ite(bool(false), d.first, step_at(", WAY, "same way: the start does not count"),
    ("src/solve.rs", "&& rebuilt(a, &y) == b =>", "=>", PIECES, "pieces: two different operations count as the same"),
    ("src/solve.rs", "(N::Ite(c, a, b), N::Ite(d, p, q)) if c == d => {", "(N::Ite(c, a, b), N::Ite(_, p, q)) => {", PIECES, "pieces: two cases under different conditions count as the same"),
    ("src/solve.rs", "go(disj(when, not(c)), a, p, seen, out);", "go(disj(when, c), a, p, seen, out);", PIECES, "pieces: a case is compared under the other condition"),
    ("src/solve.rs", "pieces.iter().all(|m| closed(QUICK, *m))", "pieces.iter().any(|m| closed(QUICK, *m))", PIECES, "pieces: one piece of a callee's step is enough"),
    ("src/solve.rs", "self.holds_in(steps, &[], eq(a, b))", "{ let _ = (a, b, steps); true }", RARE, "swept: what is equal for 8 inputs counts as equal"),
    ("src/solve.rs", "new.insert(t, var(width(t)));", "let (w, any) = (width(t), var(width(t))); let v = new.values().copied().find(|v| width(*v) == w).unwrap_or(any); new.insert(t, v);", RARE, "swept: two common parts get one variable"),
    ("src/solve.rs", "!seen.insert((when, a, b))", "!seen.insert((bool(true), a, b))", PIECES, "pieces: the condition of a piece is forgotten"),
    ("src/solve.rs", "if nodes(goal).len() > SWEEP && ", "if false && ", HASH, "swept: not used"),
    ("src/solve.rs", "known = first;", "", HASH, "the elements that a pass begins with are not told from the last ones"),
    ("src/solve.rs", "for any in [false, true] {", "for any in [false] {", HASH, "a variable that stands for a younger one is not put in"),
    ("src/symex.rs", "return add(i, b64((c as i64 >> k) as u64))", "return add(i, b64(c >> k))", ["--test", "terms", "an_offset"], "places before the counter are wrong"),
    ("src/term.rs", "add(cat(ext(h, 0, p), b), b64(c << wb))", "add(cat(ext(h, 0, p), b), b64(c))", TERMS, "terms: a constant is not moved along"),
    ("src/term.rs", "if h + 1 + wb == 64 => match base_plus(x)", "if wb < 64 => match base_plus(x)", TERMS, "terms: also where the upper bits are kept"),
    ("src/secret.rs", "[d, s, crate::model::XMM0].iter()", "[d, s].iter()", SHA, "sha: a secret in xmm0 does not go into the rounds"),
    ("src/flow.rs", "if let Some(c) = needs.filter(|_| needs != self.cpu) {", "if let Some(c) = needs.filter(|_| self.cpu.is_none()) {", SHA, "sha: any `cpu` line is enough"),
    ("src/flow.rs", "&& ![d, s].contains(&crate::model::XMM0) {", "&& false {", SHA, "sha: junk in xmm0 is not noticed"),
    ("src/flow.rs", "self.cpu(&format!(\"`{name}`\"), c.b.cpu.map(|c| c.0));", "", CALL, "sha: a caller need not say what its callee needs"),
    ("src/calls.rs", "Vector::Four(_, d, _) | Vector::Shuffle(d, ..) | Vector::Along(d, ..) => vec![d],", "Vector::Four(_, d, _) | Vector::Along(d, ..) => vec![d], Vector::Shuffle(..) => vec![],", FORGET, "sha: pshufd counts as writing nothing"),
    ("src/model.rs", "for kw in &z[..2] {", "for kw in &z[2..] {", CPU, "sha: the rounds take the upper two sums"),
    ("src/model.rs", "small(first[k], [17, 19, 10])", "small(y[k], [17, 19, 10])", CPU, "sha: the last two words use old ones"),
    ("src/encode.rs", "(&[], &[0x0f, 0x38, 0xcc], d, s, None)", "(&[], &[0x0f, 0x38, 0xcc], s, d, None)", CPU, "sha: two registers swapped"),
    ("src/symex.rs", "self.bytes(st, model::XMM0)", "self.bytes(st, d)", SHA, "sha: the walk reads another register than xmm0"),
    ("src/symex.rs", "self.load(st, r, add(off, b64(4 * k as u64)), 4)", "self.load(st, r, add(off, b64(4 * (k as u64 ^ 1))), 4)", SHA, "sha: two loaded numbers change places"),
    ("src/cabi.rs", "(b >> 29 & 1)", "(b >> 22 & 1)", ASKS, "sha: C asks for another CPU feature"),
    ("src/solve.rs", "always && as_bool(self.swept(claim)) == Some(true)", "always", ODD, "worked out: eight inputs count as a proof"),
    ("src/solve.rs", "&& self.within(SHORT, &numbers, &inside, &[], Use::Here)", "", PLACES, "elements: other numbers with the same bytes are not asked about"),
    ("src/solve.rs", "self.within(SHORT, &few, &rest, &[], Use::Here)", "true", EACH, "elements: those that were not written are not asked about"),
    ("src/solve.rs", "&& at.iter().rev().all(|e| {", "&& at.iter().rev().skip(1).all(|e| {", EACH, "elements: the first written one is not asked about"),
    ("src/solve.rs", "facts.push(Fact::new(one));\n                ok\n", "facts.push(Fact::new(one));\n                ok || true\n", EACH, "elements: the written ones need not be right"),
    ("src/solve.rs", "let mut settled = self.cases(&numbers, &about, false);", "let mut settled: HashMap<T, T> = comparisons(&about).into_iter().map(|c| (c, bool(true))).collect();", KNOWN, "names: every condition counts as true"),
    ("src/solve.rs", "self.holds_in(steps, &[], eq(a, b))", "{ let (a, b) = if width(a) == 64 { (ext(31, 0, a), ext(31, 0, b)) } else { (a, b) }; self.holds_in(steps, &[], eq(a, b)) }", RARE, "swept: only the lower 32 bits have to be equal"),
    ("src/solve.rs", "if let N::Eq(a, b) = node(now) {", "if let N::Eq(a, b) = node(if let N::Disj(a, _) = node(now) { a } else { now }) {", KNOWN, "names: the first of two cases gives the value"),
]


def run(d, bugs):
    out = []
    subprocess.run(["cargo", "test", "--release", "--locked", "--no-run"], cwd=d, capture_output=True, check=True)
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
