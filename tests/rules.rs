//! The constructors of solver terms rewrite as they build. Here Z3 proves each rewrite.
//!
//! A constructor looks at its operands and at what those were made of, never deeper. So every
//! rule is met by giving each constructor every kind of operand. To state what the result
//! must be, the same constructor is also used on unknown numbers that nothing is known about,
//! where no rule fits, and these are then said to equal the operands.
//! What stays tested and not proven: constants other than the ones in `consts`, folding of two
//! constants, and the steps of `subst` through a whole term, which only use these constructors.
use tenon::solve::{Solver, Verdict};
use tenon::term::*;

/// A term with its parts: what a constructor may look at.
fn operands(w: u8, x: T, y: T) -> Vec<T> {
    let mut v = vec![x, y];
    v.extend([0, 1, 5, 1 << (w - 1), mask(w) - 1, mask(w)].map(|c| bv(w, c)));
    v.extend([add(x, y), add(x, bv(w, 3)), add(x, bv(w, mask(w))), sub(x, y), sub(y, x), sub(bv(w, 7), x), mul(x, y)]);
    v.extend([and(x, y), or(x, y), xor(x, y), ite(ult(x, y), x, y)]);
    if w >= 2 {
        v.push(cat(ext(w - 1, 1, x), ext(0, 0, y)));
        v.push(cat(bv(1, 0), ext(w - 2, 0, x)));
        v.push(zx(w, ext(w / 2 - 1, 0, x)));
        v.push(sx(w, ext(w / 2 - 1, 0, x)));
    }
    if w >= 3 {
        // Known low bits: of a product, and of a sum with one.
        let four = mul(x, bv(w, 4));
        v.extend([bv(w, 3), four, add(four, bv(w, 1)), add(mul(y, bv(w, 4)), four)]);
    }
    if w >= 7 {
        v.push(mul(cat(ext(w - 4, 0, x), bv(3, 5)), bv(w, 3)));
    }
    if w < 60 {
        let long = var(w + 4);
        v.extend([ext(w - 1, 0, long), ext(w + 1, 2, long), ext(w + 3, 4, long)]);
    }
    if w == 64 {
        v.extend([shl(x, 3), shr(x, 3), lshr(x, y), mul_high(x, y), load(arr_var(), x, 8)]);
    }
    v
}

struct Proofs {
    sv: Solver,
    rewritten: usize,
}
impl Proofs {
    /// `made` was built from `given`, and `plain` in the same way from `free`, which stand for the same values.
    fn same(&mut self, what: &str, made: T, plain: T, given: &[T], free: &[T]) {
        // Where the operands are simply put side by side, no rule was used.
        if kids(node(made)) == given && std::mem::discriminant(&node(made)) == std::mem::discriminant(&node(plain)) {
            return;
        }
        self.rewritten += 1;
        let mut claim: Vec<T> = given.iter().zip(free).map(|(g, f)| eq(*f, *g)).collect();
        claim.push(if is_truth(made) { not(iff(made, plain)) } else { not(eq(made, plain)) });
        let got = self.sv.sat(&claim, &[]);
        assert_eq!(got, Verdict::Proved, "{what} of {:?}: {:?}", given.iter().map(|g| node(*g)).collect::<Vec<_>>(), node(made));
    }
}
fn iff(a: T, b: T) -> T {
    conj(implies(a, b), implies(b, a))
}

#[test]
fn every_rewrite_of_numbers_is_proven() {
    type Two = (&'static str, fn(T, T) -> T);
    let twos: [Two; 9] = [("add", add), ("sub", sub), ("mul", mul), ("and", and), ("or", or), ("xor", xor), ("eq", eq), ("ult", ult), ("ule", ule)];
    let wide: [Two; 6] = [("udiv", udiv), ("urem", urem), ("mul_ok", mul_ok), ("smul_ok", smul_ok), ("mul_high", mul_high), ("lshr", lshr)];
    let mut p = Proofs { sv: Solver::new().unwrap(), rewritten: 0 };
    for w in [1, 2, 7, 8, 16, 32, 64] {
        let all = operands(w, var(w), var(w));
        let (f, g) = (var(w), var(w));
        let (c, d) = (ult(var(8), var(8)), ult(var(8), var(8)));
        for a in &all {
            for b in &all {
                for (n, op) in twos.iter().chain(if w == 64 { &wide[..] } else { &[] }) {
                    // Products of products are beyond the solver, and no rule looks into them.
                    let hard = |t: T| matches!(node(t), N::Mul(..) | N::MulHigh(..));
                    if n.contains("mul") && (hard(*a) || hard(*b)) {
                        continue;
                    }
                    p.same(n, op(*a, *b), op(f, g), &[*a, *b], &[f, g]);
                }
                if w <= 32 {
                    p.same("cat", cat(*a, *b), cat(f, g), &[*a, *b], &[f, g]);
                }
                // With an open condition, only equal arms are rewritten.
                for given in if a == b { vec![c, bool(true), bool(false)] } else { vec![bool(true), bool(false)] } {
                    let free = d;
                    let (made, plain) = (ite(given, *a, *b), ite(free, f, g));
                    let claim = [iff(given, free), eq(f, *a), eq(g, *b), not(eq(made, plain))];
                    assert_eq!(p.sv.sat(&claim, &[]), Verdict::Proved, "ite");
                }
            }
            for hi in 0..w {
                for lo in [0, 1, w / 2, hi.saturating_sub(1), hi].into_iter().filter(|l| *l <= hi) {
                    p.same("ext", ext(hi, lo, *a), ext(hi, lo, f), &[*a], &[f]);
                }
            }
            for to in [w, w + 1, 2 * w, 64].into_iter().filter(|t| (w..=64).contains(t)) {
                p.same("zx", zx(to, *a), zx(to, f), &[*a], &[f]);
                p.same("sx", sx(to, *a), sx(to, f), &[*a], &[f]);
            }
            if w == 64 {
                for k in 0..64 {
                    let by = b64(1 << k);
                    let claim = [not(eq(shl(*a, k), mul(*a, by)))];
                    assert_eq!(p.sv.sat(&claim, &[]), Verdict::Proved, "shl by {k}");
                    let plain = lshr(f, g);
                    let claim = [eq(f, *a), eq(g, b64(k as u64)), not(eq(shr(*a, k), plain))];
                    assert_eq!(p.sv.sat(&claim, &[]), Verdict::Proved, "shr by {k}");
                }
            }
        }
    }
    println!("{} rewrites proven", p.rewritten);
    assert!(p.rewritten > 5000, "{}", p.rewritten);
}

#[test]
fn every_rewrite_of_truth_is_proven() {
    let mut sv = Solver::new().unwrap();
    let (a, b) = (ult(var(8), var(8)), ult(var(8), var(8)));
    let all = [bool(true), bool(false), a, b, not(a), not(b), conj(a, b), disj(a, b), not(conj(a, b)), not(disj(a, b))];
    let (f, g) = (ult(var(8), var(8)), ult(var(8), var(8)));
    for x in all {
        assert_eq!(sv.sat(&[iff(f, x), not(iff(not(x), not(f)))], &[]), Verdict::Proved);
        for y in all {
            for op in [conj, disj, implies] {
                assert_eq!(sv.sat(&[iff(f, x), iff(g, y), not(iff(op(x, y), op(f, g)))], &[]), Verdict::Proved);
            }
        }
    }
}

/// The index of an element is put into one form, and it stays the same number.
#[test]
fn every_index_of_an_element_is_proven() {
    let mut sv = Solver::new().unwrap();
    let (x, y) = (var(64), var(64));
    let s = SeqDef { first: b64(7), step: add(own(0, seq_index()), b64(1)), end: x, limb: 0 };
    let seq = |i: T| seq(&[s], i)[0];
    let parts = operands(64, x, y);
    let index = |i: T| kids(node(seq(i)))[0];
    let mut forms = 0;
    for a in &parts {
        for b in &parts {
            for i in [add(*a, *b), add(add(*a, b64(3)), add(*b, b64(u64::MAX))), sub(add(*a, *b), b64(9)), mul(sub(*a, sub(*b, b64(1))), b64(8)), sub(b64(5), add(*a, *b))] {
                forms += (index(i) != i) as u32;
                assert!(index(i) == i || sv.sat(&[not(eq(index(i), i))], &[]) == Verdict::Proved, "{:?}", node(i));
            }
        }
    }
    assert!(forms > 100, "{forms}");
    // Sums of the same parts in another order of the constants are one term.
    assert_eq!(seq(add(add(x, y), b64(2))), seq(add(add(x, b64(5)), sub(y, b64(3)))));
    let eight = |t| mul(t, b64(8));
    assert_eq!(seq(eight(sub(x, sub(y, b64(1))))), seq(add(eight(sub(x, y)), b64(8))));
    // A sum that is shared so often that nobody can write it out.
    let mut long = x;
    for _ in 0..60 {
        long = add(long, long);
    }
    assert_eq!(index(long), long);
    assert_ne!(seq(add(x, b64(2))), seq(add(x, b64(3))));
}

/// `narrow` works numbers out with fewer bits, and they stay the same numbers.
#[test]
fn every_narrow_form_is_proven() {
    let mut sv = Solver::new().unwrap();
    let mut narrower = 0;
    for w in [7, 8, 16, 32, 64] {
        let all = operands(w, var(w), var(w));
        // Masks from the lowest bit up, one bit, no bits, and masks with a hole or without the lowest bit.
        for m in [0, 1, 3, 0x7f, 0xff, 0xffff, 0xffff_ffff, mask(w), mask(w) - 1, 0x5].into_iter().filter(|m| m & !mask(w) == 0) {
            for a in &all {
                let c = ult(var(8), var(8));
                let twice = |t: T| if w == 64 { and(shr(mul(t, b64(0x1_0000_0001)), 25), b64(0xffff_ffff)) } else { t };
                for t in [and(*a, bv(w, m)), and(ite(c, *a, all[0]), bv(w, m)), twice(and(*a, bv(w, m))), twice(*a)] {
                    let n = narrow(t, &mut std::collections::HashMap::new());
                    narrower += (n != t) as u32;
                    assert!(n == t || sv.sat(&[not(eq(n, t))], &[]) == Verdict::Proved, "{w} {m:x} {:?}", node(*a));
                }
            }
        }
    }
    assert!(narrower > 500, "{narrower}");
}

/// A read, of memory made in every way: stores, a part laid over it, moved, filled, and these on top of each other.
#[test]
fn every_read_of_memory_is_proven() {
    let mut sv = Solver::new().unwrap();
    let (m, n) = (arr_var(), arr_var());
    let (x, y, len, v) = (var(64), var(64), var(64), var(8));
    let places = [x, y, add(x, b64(1)), add(x, b64(u64::MAX)), add(y, b64(8)), b64(0), b64(1), sub(x, y), add(x, y)];
    // What a read at `i` must give, said without any of the constructors for memory but plain `sel`.
    type Mem = (T, Box<dyn Fn(T) -> T>);
    let plain = |a: T| -> Mem { (a, Box::new(move |i| sel(a, i))) };
    let grow = |(a, is): Mem, k: usize, at: T| -> Mem {
        // The index is an unknown number equal to the place, so no rule about places can fit.
        match k {
            0 => (store(a, at, v), Box::new(move |i| ite(eq(i, at), v, is(i)))),
            1 => (splice(a, at, len, n), Box::new(move |i| ite(ult(sub(i, at), len), sel(n, i), is(i)))),
            2 => (splice(a, at, len, moved(n, y)), Box::new(move |i| ite(ult(sub(i, at), len), sel(n, add(i, y)), is(i)))),
            3 => (splice(a, at, len, filled(v)), Box::new(move |i| ite(ult(sub(i, at), len), v, is(i)))),
            _ => (splice(a, at, b64(2), moved(n, b64(0))), Box::new(move |i| ite(ult(sub(i, at), b64(2)), sel(n, i), is(i)))),
        }
    };
    let mut asked = 0;
    for first in 0..5 {
        for second in 0..5 {
            for (p, q) in places[1..6].iter().flat_map(|p| places[..5].iter().map(move |q| (*p, *q))) {
                let (made, is) = grow(grow(plain(m), first, p), second, q);
                for i in places {
                    let free = var(64);
                    let claim = [eq(free, i), not(eq(sel(made, i), is(free)))];
                    assert_eq!(sv.sat(&claim, &[]), Verdict::Proved, "{first} at {:?}, {second} at {:?}, read at {:?}", node(p), node(q), node(i));
                    asked += 1;
                }
            }
        }
    }
    // Whole loads and stores, lowest byte first.
    for (size, w) in [(1, 8), (2, 16), (4, 32), (8, 64)] {
        for (p, q) in places.iter().flat_map(|p| places.iter().map(move |q| (*p, *q))) {
            let value = var(w);
            let back = load(store_n(m, p, value), q, size);
            assert_eq!(sv.sat(&[eq(p, q), not(eq(back, value))], &[]), Verdict::Proved);
            for k in 0..size {
                let byte = ext(8 * k + 7, 8 * k, load(m, p, size));
                let at = var(64);
                assert_eq!(sv.sat(&[eq(at, add(p, b64(k as u64))), not(eq(byte, sel(m, at)))], &[]), Verdict::Proved);
            }
            asked += 1 + size as usize;
        }
    }
    println!("{asked} reads proven");
}
