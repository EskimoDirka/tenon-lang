//! The term constructors rewrite as they build. Check them against Z3 and
//! against evaluation on constants.
use std::collections::HashMap;
use tenon::contract::Formula;
use tenon::interp::Rng;
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::term::*;

/// Build a random 64-bit term over the leaves; `raw` says how to combine.
fn build(r: &mut Rng, leaves: &[T], depth: u32) -> T {
    if depth == 0 || r.next() % 8 == 0 {
        return match r.next() % 4 {
            0 => b64([0, 1, 2, 7, 255, 1 << 63, u64::MAX][(r.next() % 7) as usize]),
            _ => leaves[(r.next() % leaves.len() as u64) as usize],
        };
    }
    let a = build(r, leaves, depth - 1);
    let b = build(r, leaves, depth - 1);
    let hi = (r.next() % 64) as u8;
    let lo = (r.next() % (hi as u64 + 1)) as u8;
    let one = |t: T| zx(64, cat(bv(7, 0), ext(0, 0, t)));
    match r.next() % 17 {
        0 => add(a, b),
        1 => sub(a, b),
        2 => mul(a, b),
        3 => and(a, b),
        4 => xor(a, b),
        5 => zx(64, ext(hi, lo, a)),
        6 if hi < 63 => cat(ext(63 - hi - 1, 0, a), ext(hi, 0, b)),
        7 => shl(a, hi % 4),
        8 => shr(a, hi % 4),
        9 => or(a, b),
        10 => sub(b, a),
        11 => sx(64, ext(hi, lo, a)),
        12 => ite(ult(a, b), a, ite(smul_ok(a, b), b, b64(1))),
        13 => {
            // Part of one array laid over another.
            let (old, new) = ARR.with(|x| *x);
            let m = store_n(splice(store_n(old, a, b), a, b64(r.next() % 9), new), add(a, b64(r.next() % 9)), ext(15, 0, b));
            load(m, add(a, b64(r.next() % 9)), 8)
        }
        14 => {
            // A truth value turned into a number, so conditions are covered too.
            let c = disj(conj(ult(a, b), not(eq(a, one(b)))), eq(sub(a, b), b64(0)));
            let m = store_n(ARR.with(|x| x.0), b64(0), a);
            let _ = implies(c, mul_ok(a, b));
            load(m, b64(0), 8)
        }
        _ => {
            let m = store_n(ARR.with(|x| x.0), a, ext(31, 0, b));
            zx(64, load(m, add(a, b64(r.next() % 4)), 1))
        }
    }
}
thread_local!(static ARR: (T, T) = (arr_var(), arr_var()));

/// Rebuilding with constants for the leaves gives the same value as Z3 does.
#[test]
fn rewriting_keeps_the_meaning() {
    let mut sv = Solver::new().unwrap();
    let mut r = Rng(21);
    let leaves: Vec<T> = (0..3).map(|_| var(64)).collect();
    let mut decided = 0;
    for _ in 0..400 {
        let t = build(&mut r, &leaves, 4);
        let vals: Vec<T> = leaves.iter().map(|_| b64(if r.next() % 2 == 0 { r.next() % 5 } else { r.next() })).collect();
        let mut memo: HashMap<T, T> = leaves.iter().copied().zip(vals.iter().copied()).collect();
        let folded = subst(t, &mut memo);
        // Z3 evaluates the symbolic form; our constructors evaluated the constant one.
        let mut asserts: Vec<T> = leaves.iter().zip(&vals).map(|(l, v)| eq(*l, *v)).collect();
        asserts.push(not(eq(t, folded)));
        assert_eq!(sv.sat(&asserts, &[]), Verdict::Proved, "{:?}", node(t));
        decided += as_const(folded).is_some() as u32;
    }
    assert!(decided > 200, "too few terms folded to constants: {decided}");
}

/// Comparisons and conditions on random constants.
#[test]
fn conditions_match_z3() {
    let mut sv = Solver::new().unwrap();
    let mut r = Rng(22);
    for _ in 0..200 {
        let (x, y) = (var(64), var(64));
        let p = |r: &mut Rng| if r.next() % 2 == 0 { r.next() % 3 } else { u64::MAX - r.next() % 3 };
        let (a, b) = (p(&mut r), p(&mut r));
        for (sym, con, native) in [
            (ult(x, y), ult(b64(a), b64(b)), a < b),
            (ule(x, y), ule(b64(a), b64(b)), a <= b),
            (eq(sub(x, y), b64(0)), eq(sub(b64(a), b64(b)), b64(0)), a == b),
            (mul_ok(x, y), mul_ok(b64(a), b64(b)), a.checked_mul(b).is_some()),
            (smul_ok(x, y), smul_ok(b64(a), b64(b)), (a as i64).checked_mul(b as i64).is_some()),
            (implies(ult(x, y), eq(x, y)), implies(ult(b64(a), b64(b)), eq(b64(a), b64(b))), a >= b),
        ] {
            assert_eq!(as_bool(con), Some(native));
            let bad = if native { not(sym) } else { sym };
            assert_eq!(sv.sat(&[eq(x, b64(a)), eq(y, b64(b)), bad], &[]), Verdict::Proved);
        }
        // On its own, because products inside products take the solver too long.
        let (a, b) = (r.next() >> (r.next() % 60), r.next() >> (r.next() % 60));
        let bad = not(eq(mul_high(x, y), mul_high(b64(a), b64(b))));
        assert_eq!(sv.sat(&[eq(x, b64(a)), eq(y, b64(b)), bad], &[]), Verdict::Proved);
    }
}

#[test]
fn only_unsat_is_a_proof() {
    let mut sv = Solver::new().unwrap();
    let (x, y) = (var(64), var(64));
    assert!(matches!(sv.sat(&[ult(x, y)], &[x, y]), Verdict::Refuted(v) if v[0] < v[1]));
    // A factoring question needs far more steps than the budget allows.
    let n = b64(0xc0d3_b5a1_9f00_1b47);
    let hard = [eq(mul(x, y), n), ult(x, b64(1 << 32)), ult(y, b64(1 << 32)), ult(b64(3), x), ult(b64(3), y)];
    assert!(matches!(sv.sat(&hard, &[]), Verdict::Unknown(_) | Verdict::Refuted(_)));
}

/// The term, taken apart by `base_plus` and put together again.
fn flat(t: T, _: T) -> T {
    let (base, k) = base_plus(t);
    base.map_or(b64(k), |b| add(b, b64(k)))
}

/// The shortcuts for equal operands and for constants 0 and 1, on edge values.
#[test]
fn shortcuts_match_plain_arithmetic() {
    type Case = (&'static str, fn(T, T) -> T, fn(u64, u64) -> u64);
    let flag = |t: T| as_bool(t).map(|b| b as u64).or(as_const(t)).expect("constant");
    let cases: [Case; 18] = [
        ("or", or, |a, b| a | b),
        ("mul_high", mul_high, |a, b| (a as u128 * b as u128 >> 64) as u64),
        ("there and back", |a, b| add(sub(a, b), b), |a, _| a),
        ("back and there", |a, b| add(b, sub(a, b)), |a, _| a),
        ("add", add, |a, b| a.wrapping_add(b)),
        ("sub", sub, |a, b| a.wrapping_sub(b)),
        ("mul", mul, |a, b| a.wrapping_mul(b)),
        ("and", and, |a, b| a & b),
        ("xor", xor, |a, b| a ^ b),
        ("eq", eq, |a, b| (a == b) as u64),
        ("ult", ult, |a, b| (a < b) as u64),
        ("ule", ule, |a, b| (a <= b) as u64),
        ("sub is 0", |a, b| eq(sub(a, b), b64(0)), |a, b| (a == b) as u64),
        ("turned round", |a, b| sub(sub(a, b64(1)), sub(sub(a, b64(1)), b)), |_, b| b),
        ("not turned round", |a, b| sub(sub(a, b64(1)), sub(sub(a, b64(2)), b)), |_, b| b.wrapping_add(1)),
        ("less, then more", |a, b| flat(add(sub(a, b64(16)), b64(1)), b), |a, _| a.wrapping_sub(15)),
        ("less twice", |a, b| flat(sub(sub(a, b64(16)), b64(1)), b), |a, _| a.wrapping_sub(17)),
        ("add twice", |a, b| add(add(a, b64(5)), b), |a, b| a.wrapping_add(5).wrapping_add(b)),
    ];
    let edge = [0, 1, 2, 5, 1 << 63, u64::MAX - 1, u64::MAX];
    for (name, f, want) in cases {
        for v in edge {
            let x = var(64);
            let at = |t: T| flag(subst(t, &mut HashMap::from([(x, b64(v))])));
            assert_eq!(at(f(x, x)), want(v, v), "{name}(x, x) at {v}");
            for c in edge {
                assert_eq!(at(f(x, b64(c))), want(v, c), "{name}(x, {c}) at {v}");
                assert_eq!(at(f(b64(c), x)), want(c, v), "{name}({c}, x) at {v}");
            }
        }
    }
}

/// Memory read only at fixed places is handed to the solver as numbers. Different bytes stay different.
#[test]
fn fixed_places_in_memory_stay_apart() {
    let mut sv = Solver::new().unwrap();
    let (a, b, j) = (arr_var(), arr_var(), var(64));
    let at = |m, i| sel(m, b64(i));
    for (x, y) in [(at(a, 0), at(a, 1)), (at(a, 0), at(a, 7)), (at(a, 0), at(a, 8)), (at(a, 3), at(a, 11)), (at(a, 0), at(b, 0))] {
        assert!(matches!(sv.sat(&[not(eq(x, y))], &[]), Verdict::Refuted(_)));
        assert!(matches!(sv.sat(&[not(eq(x, y)), eq(j, b64(0)), not(eq(sel(a, j), at(b, 9)))], &[]), Verdict::Refuted(_)));
    }
    // Two reads of one place agree, also when only one of them names it by a number.
    assert_eq!(sv.sat(&[eq(j, b64(9)), not(eq(sel(a, j), at(a, 9)))], &[]), Verdict::Proved);
    assert_eq!(sv.sat(&[eq(at(a, 9), bv(8, 1)), ult(bv(8, 1), at(a, 9))], &[]), Verdict::Proved);
}

/// A read sees a write exactly when both go to the same place, whatever the terms look like.
#[test]
fn reads_see_writes_to_the_same_place() {
    let (x, y, m, v) = (var(64), var(64), arr_var(), var(8));
    let consts = [0, 1, 7, u64::MAX];
    for (p, q) in [(x, x), (x, y)] {
        for (i, j) in consts.iter().flat_map(|i| consts.map(|j| (*i, j))) {
            let read = sel(store(m, add(p, b64(i)), v), add(q, b64(j)));
            for (a, b) in [(5, 5), (5, 6), (6, 5), (0, u64::MAX), (0, 1), (7, 0)] {
                let at = subst(read, &mut HashMap::from([(x, b64(a)), (y, b64(b))]));
                let (w, r) = (a.wrapping_add(i), if q == x { a } else { b }.wrapping_add(j));
                let want = if w == r { v } else { sel(m, b64(r)) };
                assert!(at == want, "write at {w}, read at {r}");
            }
        }
    }
}

/// Claims about every element after a run of bytes was written, asked without the
/// test runs that would show a false one first.
#[test]
fn claims_about_written_runs() {
    let mut sv = Solver::new().unwrap();
    for n in [8, 32] {
        for first in [0, 5] {
            let (p, t, d, src) = (var(64), var(64), arr_var(), arr_var());
            let at = |k: u64| add(p, b64(first + k));
            // `wrong` gets the byte of its neighbour.
            let copy = |wrong: Option<u64>| {
                (0..n).fold(d, |m, k| store(m, at(k), sel(src, at(if Some(k) == wrong { k + 1 } else { k }))))
            };
            // The first `len` bytes come from `src`, and all others are as before.
            let claim = |m: T, len: u64| {
                let inside = ult(sub(t, at(0)), b64(len));
                let same = |from: T| eq(sel(m, t), sel(from, t));
                Formula { vars: vec![t], m: conj(implies(inside, same(src)), implies(not(inside), same(d))), idx: vec![t] }
            };
            let mut ask = |m: T, len: u64| sv.prove(&[], false, &claim(m, len), &[], &[]);
            assert_eq!(ask(copy(None), n), Verdict::Proved, "{n} bytes");
            for (m, len, why) in [
                (copy(None), n + 1, "one more than was written"),
                (copy(None), n - 1, "one fewer"),
                (copy(Some(0)), n, "the first byte is wrong"),
                (copy(Some(n - 1)), n, "the last byte is wrong"),
                (store(copy(None), add(p, b64(1000)), bv(8, 1)), n, "a byte elsewhere is written too"),
            ] {
                assert_ne!(ask(m, len), Verdict::Proved, "{n} bytes, {why}");
            }
        }
    }
}

/// The same after two runs of 8 bytes, which may overlap: both places are free, or one lies
/// a fixed number of bytes after the other. Where they do, the newer write counts.
#[test]
fn claims_about_two_written_runs() {
    let mut sv = Solver::new().unwrap();
    let p = var(64);
    for q in [var(64), sub(p, b64(5)), add(sub(p, b64(16)), b64(1))] {
        let (t, d, one, two) = (var(64), arr_var(), arr_var(), arr_var());
        let run = |m: T, at: T, src: T, wrong: Option<u64>| {
            let from = |k: u64| add(at, b64(if Some(k) == wrong { k + 1 } else { k }));
            (0..8).fold(m, |m, k| store(m, add(at, b64(k)), sel(src, from(k))))
        };
        let both = |w1, w2| run(run(d, p, one, w1), q, two, w2);
        // Which run counts first, how long each is said to be, and that all else is as before.
        let claim = |m: T, newer_first: bool, n1: u64, n2: u64| {
            let same = |from: T| eq(sel(m, t), sel(from, t));
            let (in1, in2) = (ult(sub(t, p), b64(n1)), ult(sub(t, q), b64(n2)));
            let (a, b) = if newer_first { ((in2, same(two)), (in1, same(one))) } else { ((in1, same(one)), (in2, same(two))) };
            let m = conj(implies(a.0, a.1), implies(not(a.0), conj(implies(b.0, b.1), implies(not(b.0), same(d)))));
            Formula { vars: vec![t], m, idx: vec![t] }
        };
        let apart = q == add(sub(p, b64(16)), b64(1));
        let mut ask = |m: T, first, n1, n2| sv.prove(&[], false, &claim(m, first, n1, n2), &[], &[]);
        assert_eq!(ask(both(None, None), true, 8, 8), Verdict::Proved);
        // Runs that never meet may be named in either order.
        assert_eq!(ask(both(None, None), false, 8, 8) == Verdict::Proved, apart);
        for (m, n1, n2, why) in [
            (both(Some(7), None), 8, 8, "a byte of the older run is wrong"),
            (both(None, Some(0)), 8, 8, "a byte of the newer run is wrong"),
            (both(None, None), 9, 8, "the older run is said to be longer"),
            (both(None, None), 8, 9, "the newer run is said to be longer"),
            (both(None, None), 7, 8, "the older run is said to be shorter"),
            (both(None, None), 8, 7, "the newer run is said to be shorter"),
            (store(d, add(p, b64(1000)), bv(8, 1)), 8, 8, "neither was written"),
            (store(both(None, None), add(p, b64(1000)), bv(8, 1)), 8, 8, "a byte elsewhere is written too"),
        ] {
            assert_ne!(ask(m, true, n1, n2), Verdict::Proved, "{why}");
        }
    }
}

/// The end of an insertion: eight bytes from `p` and the eight before `q` move one place up,
/// and then the new byte goes to `p`. It lies beside the older of the two runs, which must
/// still be asked about last, without the writes of the other. Otherwise questions run out of steps.
#[test]
fn a_late_byte_does_not_make_its_run_the_newer_one() {
    let (t, p, q, d, v) = (var(64), var(64), var(64), arr_var(), var(8));
    let at = |base: T, k: u64| add(base, b64(k));
    let last = sub(q, b64(8));
    let word = |from: T| (0..8).rev().map(|k| sel(d, at(from, k))).reduce(cat).unwrap();
    let up = |m: T, to: T, w: T| (0..8).fold(m, |m, k| store(m, at(to, k + 1), ext(8 * k as u8 + 7, 8 * k as u8, w)));
    let (one, two) = (var(64), var(64));
    let facts = [ult(q, b64(1 << 56)), not(ult(q, p)), ult(sub(q, p), b64(16)), not(ult(sub(q, p), b64(8))), eq(one, word(p)), eq(two, word(last))];
    let facts: Vec<Fact> = facts.map(|f| Fact::new(Formula::plain(f))).into();
    let m = store(up(up(d, p, one), last, two), p, v);
    let moved = implies(conj(ult(p, t), not(ult(q, t))), eq(sel(m, t), sel(d, sub(t, b64(1)))));
    let mut sv = Solver::new().unwrap();
    assert_eq!(sv.prove(&facts, false, &Formula { vars: vec![t], m: moved, idx: vec![t] }, &[], &[]), Verdict::Proved);
    // All other places, and each byte once. The other order needs 23 questions and 20 times as long.
    assert_eq!(sv.queries, 17);
}

/// A solver that is told what another one answered does not ask again, takes nothing but a
/// proof for a proof, and asks whatever is new.
#[test]
fn answers_are_passed_on() {
    let mut sv = Solver::new().unwrap();
    let x = var(64);
    let below = |n: u64| ult(x, b64(n));
    // Proved, refuted, and new.
    let (yes, no, new) = ([below(5), not(below(9))], [below(5), not(below(3))], [below(6), not(below(9))]);
    assert_eq!(sv.sat(&yes, &[]), Verdict::Proved);
    assert!(matches!(sv.sat(&no, &[x]), Verdict::Refuted(_)));
    let mut other = sv.informed();
    assert_eq!(other.sat(&yes, &[]), Verdict::Proved);
    assert!(matches!(other.sat(&no, &[x]), Verdict::Unknown(_)));
    assert_eq!(other.queries, 0);
    assert_eq!(other.sat(&new, &[]), Verdict::Proved);
    assert!(matches!(other.sat(&no, &[]), Verdict::Refuted(_)), "asked without values before");
    assert_eq!(other.queries, 2);
    // What it answered itself goes back, unless it was stopped halfway.
    for keep in [false, true] {
        let mut third = sv.informed();
        assert_eq!(third.sat(&[below(7), not(below(8))], &[]), Verdict::Proved);
        sv.learn(third, keep);
        let mut last = sv.informed();
        assert_eq!(last.sat(&[below(7), not(below(8))], &[]), Verdict::Proved);
        assert_eq!(last.queries, if keep { 0 } else { 1 });
    }
    assert_eq!(sv.queries, 4);
}

/// A solver that is told to stop gives no more proofs, and one that is not told answers as always.
#[test]
fn a_halted_solver_proves_nothing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let halt = std::sync::Arc::new(AtomicBool::new(false));
    let mut sv = Solver::new().unwrap();
    sv.halt = Some(halt.clone());
    let x = var(64);
    let mut ask = |n: u64| sv.sat(&[ult(x, b64(n)), not(ult(x, b64(n + 1)))], &[]);
    assert_eq!(ask(5), Verdict::Proved);
    halt.store(true, Ordering::Relaxed);
    assert!(matches!(ask(6), Verdict::Unknown(_)));
    // Finding the factors takes over 5 s, so it is under way when the word comes.
    halt.store(false, Ordering::Relaxed);
    let (y, z) = (var(64), var(64));
    let hard = [eq(mul(y, z), b64(4_093_082_899 * 3_367_900_313)), ult(y, b64(1 << 32)), ult(z, b64(1 << 32)), ult(b64(1), y), ult(b64(1), z)];
    let start = std::time::Instant::now();
    let told = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        halt.store(true, Ordering::Relaxed);
    });
    let got = sv.sat(&hard, &[]);
    assert!(matches!(got, Verdict::Unknown(_)), "{got:?} after {:?}", start.elapsed());
    told.join().unwrap();
    assert!(start.elapsed().as_millis() < 1000, "{:?}", start.elapsed());
}
