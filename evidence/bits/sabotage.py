"""Break the code for sums of bits on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about five minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-bits")
TESTS = ["--test", "bits", "--", "each_bit", "what_follows", "an_equation", "a_fact"]
BUGS = [
    ("src/bits.rs", "N::Xor(a, b) => self.of(a).iter().zip(&self.of(b)).map(|(a, b)| sum(a, b)).collect(),", "N::Xor(a, _) => self.of(a),", "the second number of a sum is left out"),
    ("src/bits.rs", "(Some(true), _) => Some(b.clone()),", "(Some(true), _) => Some(one(0)),", "a mask gives ones"),
    ("src/bits.rs", "(Some(false), _) => Some(b.clone()),", "(Some(false), _) => Some(vec![]),", "`or` with 0 gives 0"),
    ("src/bits.rs", "if self.of(a).iter().zip(&self.of(b)).all(|(a, b)| a.is_empty() || b.is_empty()) =>", "if true =>", "a sum never carries"),
    ("src/bits.rs", "self.of(a)[l as usize..=h as usize]", "self.of(a)[0..=(h - l) as usize]", "a stretch of bits starts at the lowest"),
    ("src/bits.rs", "[self.of(b), self.of(a)].concat()", "[self.of(a), self.of(b)].concat()", "two halves change places"),
    ("src/bits.rs", "r[1..].iter().all(|x| x.is_empty()).then(|| r[0].clone())", "Some(r[0].clone())", "a number is taken for one bit"),
    ("src/bits.rs", "if n >> i & 1 == 1 { bit.clone() } else { vec![] }", "if n >> i & 1 == 1 { bit.clone() } else { one(0) }", "a product with one bit has ones where the number has none"),
    ("src/bits.rs", "if as_const(z) == Some(0) && self.single(a).is_some()", "if self.single(a).is_some()", "any number less one bit is that bit everywhere"),
    ("src/bits.rs", "if y >> i & 1 == 1 { sum", "if x >> i & 1 == 1 { sum", "the two cases of a choice change places"),
    ("src/bits.rs", "(other.len() == 1).then(|| sum(&other[0], &one(0)))", "(other.len() == 1).then(|| other[0].clone())", "a comparison says the opposite"),
    ("src/bits.rs", "(other.len() == 1).then(", "(!other.is_empty()).then(", "one of several bits decides a comparison"),
    ("src/bits.rs", "from = both(&from, f);", "from = sum(&from, f);", "an equation used for two bits is not named"),
    ("src/bits.rs", "used = both(&used, &from);", "used = from;", "only the equations of the last bit are named"),
    ("src/bits.rs", "            if !left.is_empty() {\n                return None;", "            if left.len() > 1 {\n                return None;", "what is left over is not looked at"),
    ("src/bits.rs", "left = sum(&left, &one(h));", "left = one(h);", "only the last bit that is left is kept"),
    ("src/solve.rs", "used.into_iter().all(|k| known[k].0.iter().all(|c| self.holds(&numbers, not(*c))))", "{ let _ = used; true }", "a fact counts without its conditions"),
    ("src/solve.rs", "all(|c| self.holds(&numbers, not(*c))))", "all(|c| self.holds(&numbers, not(*c)) || true))", "the answer about a condition is not used"),
    ("src/solve.rs", "filter(|(k, _)| *k != facts.len()).flat_map", "filter(|(k, _)| *k != usize::MAX).map(|(k, f)| (k, if k == facts.len() { not(*f) } else { *f })).collect::<Vec<_>>().iter().map(|(k, f)| (*k, f)).flat_map", "the claim is taken for a fact"),
    ("src/solve.rs", ".find(|i| self.holds(&numbers, eq(*i, n)));", ".next();", "the place after a loop is taken for the last one"),
    ("src/solve.rs", "(most == mask(k.max(1)) && k > 0 && k < width(x))", "(k > 0 && k < width(x))", "a limit with zeros in it is taken for a power of two"),
    ("src/solve.rs", "N::Ult(x, end) => (x, as_const(end)?.checked_sub(1)?),", "N::Ult(x, end) => (x, as_const(end)? >> 1),", "a limit is taken for half of it"),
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
