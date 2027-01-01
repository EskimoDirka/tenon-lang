//! Remainders of long numbers and sequences of them: the arithmetic against plain numbers, the algebra
//! against values, and programs that must be accepted or refused.
use std::collections::HashMap;
use tenon::algebra::{one_form, Ring};
use tenon::check::{check_source, Level};
use tenon::contract::{regions, resolve, Cx, Formula, Seqs, World};
use tenon::interp::Rng;
use tenon::long::*;
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::syntax::parse;
use tenon::term::*;

/// ` / ` ends a line, so a division is written as `÷`.
fn block(head: &str, body: &str) -> String {
    let lines = |t: &str| t.split(" / ").map(|l| format!("  {l}\n")).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", lines(head), lines(body)).replace('÷', "/")
}

/// Divisors 2^k - c, below 2^127, so that `u128` can check them.
const SMALL: [(u16, u64); 6] = [(66, 5), (127, 1), (100, 0), (65, 0xffff_ffff), (71, 0x8000_0001), (64, 0)];

fn halves(x: u128) -> [u64; 2] {
    [x as u64, (x >> 64) as u64]
}
/// a + b and a * b by p, for a and b below p, and p below 2^127.
fn plain_sum(a: u128, b: u128, p: u128) -> u128 {
    (a + b) % p
}
fn plain_product(a: u128, b: u128, p: u128) -> u128 {
    (0..128).rev().fold(0, |x, k| {
        let x = plain_sum(x, x, p);
        if b >> k & 1 == 1 { plain_sum(x, a, p) } else { x }
    })
}
fn plain(v: &[u64], p: u128) -> u128 {
    v.iter().rev().fold(0, |x, d| {
        let x = (0..64).fold(x, |x, _| plain_sum(x, x, p));
        plain_sum(x, *d as u128 % p, p)
    })
}
fn value(t: T, vals: &HashMap<T, T>) -> u64 {
    let t = subst(t, &mut vals.clone());
    as_const(written(t, &mut HashMap::new())).unwrap_or_else(|| panic!("{:?}", node(t)))
}

#[test]
fn only_numbers_just_below_a_power_of_two_are_divisors() {
    let max = u64::MAX;
    for (p, is) in [
        (vec![max - 4, max, 3], Some((130, 5))),
        (vec![max - 18, max, max, max >> 1], Some((255, 19))),
        (vec![max - 0x1_0000_03d0, max, max, max], Some((256, 0x1_0000_03d1))),
        (vec![0, 1], Some((64, 0))),
        (vec![0, 0, 1], Some((128, 0))),
        (vec![0, 1 << 63], Some((127, 0))),
        (vec![max, 1], Some((65, 1))),
        (vec![1 << 63, 1], None),
        (vec![1, max], Some((128, max))),
        (vec![1, 1], None),
        (vec![0, 0, 3], None),
        (vec![max, max - 1, 3], None),
        (vec![max, max, 2], None),
        (vec![0, max], None),
    ] {
        assert_eq!(modulus(&p), is, "{p:x?}");
    }
}

#[test]
fn remainders_match_plain_arithmetic() {
    let mut r = Rng(31);
    for round in 0..3000 {
        let (k, c) = SMALL[round % SMALL.len()];
        let p = (1u128 << k) - c as u128;
        assert!(c == 0 || modulus(&halves(p)) == Some((k, c)));
        let digit = |r: &mut Rng| [0, 1, u64::MAX, r.next(), r.next() % 9, u64::MAX - r.next() % 9][r.next() as usize % 6];
        let mut x: Vec<u64> = (0..1 + r.next() % 5).map(|_| digit(&mut r)).collect();
        // Close to the divisor and to its double, where the last subtraction decides.
        if r.next() % 3 == 0 {
            x = halves((p * (1 + r.next() as u128 % 2)).wrapping_add(r.next() as u128 % 5).wrapping_sub(2)).to_vec();
        }
        let y: Vec<u64> = (0..1 + r.next() % 3).map(|_| digit(&mut r)).collect();
        let is = |v: Vec<u64>, n: u128| assert_eq!((v.len() >= parts_for(k), [v, vec![0; 2]].concat()[..2].to_vec()), (true, halves(n).to_vec()), "{x:x?} {y:x?} by 2^{k} - {c}");
        let (px, py) = (plain(&x, p), plain(&y, p));
        let (rx, ry) = (reduced(&x, k, c), reduced(&y, k, c));
        is(rx.clone(), px);
        is(added(&rx, &ry, k, c), plain_sum(px, py, p));
        is(multiplied(&rx, &ry, k, c), plain_product(px, py, p));
        is(opposite(&rx, k, c), (p - px) % p);
        // As terms, with remainders inside that the rules leave out.
        let vars: Vec<T> = x.iter().chain(&y).map(|_| var(64)).collect();
        let vals: HashMap<T, T> = vars.iter().copied().zip(x.iter().chain(&y).map(|v| b64(*v))).collect();
        let (a, b) = (long(&vars[..x.len()]), long(&vars[x.len()..]));
        let inner = modulo(k, c, a);
        let whole = long(&(0..parts_for(k)).map(|j| part(j as u8, inner)).collect::<Vec<T>>());
        assert_eq!(whole, inner);
        // All its parts again, but 64 bits higher.
        let higher = long(&[&[b64(3)][..], &(0..parts_for(k)).map(|j| part(j as u8, inner)).collect::<Vec<T>>()].concat());
        let power = plain(&[0, 1], p);
        for (t, n) in [
            (modulo(k, c, higher), plain_sum(3 % p, plain_product(px, power, p), p)),
            (modulo(k, c, a), px),
            (modulo(k, c, plus(times(inner, b), a)), plain_sum(plain_product(px, py, p), px, p)),
            (modulo(k, c, times(plus(whole, b), plus(b, inner))), plain_product(plain_sum(px, py, p), plain_sum(px, py, p), p)),
        ] {
            is((0..parts_for(k)).map(|j| value(part(j as u8, t), &vals)).collect(), n);
        }
    }
}

/// Terms as code and contracts make them.
fn build(r: &mut Rng, leaves: &[T], depth: u32) -> T {
    if depth == 0 || r.next() % 9 == 0 {
        return match r.next() % 5 {
            0 => b64([0, 1, 2, 5, 1 << 62, u64::MAX][r.next() as usize % 6]),
            _ => leaves[r.next() as usize % leaves.len()],
        };
    }
    let (a, b) = (build(r, leaves, depth - 1), build(r, leaves, depth - 1));
    let k = 1 + (r.next() % 63) as u8;
    let bit = ite(ult(b, a), b64(1), b64(0));
    match r.next() % 18 {
        16 => or(a, b),
        17 => xor(a, b),
        0 => add(a, b),
        1 => sub(a, b),
        2 | 3 => mul(a, b),
        4 | 5 => mul_high(a, b),
        6 => or(shr(a, k), shl(b, 64 - k)),
        7 => xor(shl(a, k), shr(b, 64 - k)),
        8 => and(a, b64([3, u64::MAX - 3, 0xfff0, 0x0fff_fffc_0fff_ffff, 0][r.next() as usize % 5])),
        9 => wide_add(&[a, b], &[b, bit])[r.next() as usize % 3],
        10 => wide_add(&[a, leaves[0]], &[b64(0), b])[1 + r.next() as usize % 2],
        11 => wide_mul(&[a, b], &[leaves[0], bit])[r.next() as usize % 4],
        12 => wide_sub(&[a, b], &[b, bit])[r.next() as usize % 2],
        13 => zx(64, add(ext(31, 0, a), ext(31, 0, b))),
        14 => ite(ult(a, b), a, b),
        _ => zx(64, ext(k, k / 2, a)),
    }
}

/// Each term is the sum of products that the algebra makes of it, whatever its variables are.
#[test]
fn sums_of_products_keep_the_value() {
    let mut r = Rng(5);
    let mut long_ones = 0;
    for round in 0..4000 {
        let (k, c) = [(66, 5), (127, 1), (71, 0x8000_0001)][round % 3];
        let p = (1u128 << k) - c as u128;
        let leaves: Vec<T> = (0..3).map(|_| var(64)).collect();
        let t = match build(&mut r, &leaves, 3) {
            // Two halves side by side, or not quite.
            t if round % 4 == 0 => and(add(shl(t, [32, 32, 31][round / 4 % 3]), zx(64, ext(31, 0, leaves[0]))), b64(0x0fff_fffc_0fff_ffff)),
            t => t,
        };
        let vals: HashMap<T, T> = leaves.iter().map(|l| (*l, b64(if r.next() % 3 == 0 { r.next() % 4 } else { r.next() }))).collect();
        let Some(sum) = Ring::new(k, c).difference(long(&[t]), long(&[])) else { continue };
        let total = sum.iter().fold(0, |all, (parts, f)| {
            let one = parts.iter().fold(plain(f, p), |x, t| plain_product(x, value(*t, &vals) as u128 % p, p));
            plain_sum(all, one, p)
        });
        assert_eq!(total, value(t, &vals) as u128 % p, "{:?} {sum:?}", node(t));
        long_ones += (sum.len() > 5) as u32;
    }
    assert!(long_ones > 300, "{long_ones}");
}

/// A place in memory has one form, which is still the same place.
#[test]
fn a_place_keeps_its_value() {
    let mut r = Rng(8);
    let mut other = 0;
    for _ in 0..2000 {
        let v: Vec<T> = (0..3).map(|_| var(64)).collect();
        let at = add(shl(add(build(&mut r, &v, 2), shl(v[0], 1 + (r.next() % 5) as u8)), (r.next() % 60) as u8), build(&mut r, &v, 1));
        let vals: HashMap<T, T> = v.iter().map(|l| (*l, b64(if r.next() % 3 == 0 { r.next() % 4 } else { r.next() }))).collect();
        let N::Sel(_, now) = node(one_form(sel(arr_var(), at), &mut HashMap::new())) else { panic!() };
        assert_eq!(value(now, &vals), value(at, &vals), "{:?}", node(at));
        other += (now != at) as u32;
    }
    assert!(other > 300, "{other}");
    // `x[2 * k + 1]` of 64-bit numbers, as a contract and as the code write it.
    let (m, k) = (arr_var(), var(64));
    let [a, b] = [add(shl(k, 4), b64(8)), shl(add(mul(k, b64(2)), b64(1)), 3)].map(|i| one_form(sel(m, i), &mut HashMap::new()));
    assert_eq!(a, b);
}

/// What pairs of equal remainders say about an unknown, put into a sum.
#[test]
fn an_unknown_goes_out_by_what_is_known_of_it() {
    let v: Vec<T> = (0..6).map(|_| var(64)).collect();
    let n = |k: usize| long(&[v[k], v[k + 1]]);
    // v4, v5 are the result of one step, and v2, v3 of the step before.
    let (first, second) = (times(n(0), long(&[v[0]])), times(plus(n(2), n(0)), long(&[v[1]])));
    let whole = times(plus(first, n(0)), long(&[v[1]]));
    for (k, c) in [(130, 5), (255, 19)] {
        let mut ring = Ring::new(k, c);
        let open = ring.difference(n(4), whole).unwrap();
        let known = [(n(2), first), (n(4), second)];
        assert!(!open.is_empty());
        assert!(ring.settled(open.clone(), &known).unwrap().is_empty());
        assert!(!ring.settled(open.clone(), &known[1..]).unwrap().is_empty());
        let wrong = [(n(2), plus(first, long(&[b64(1)]))), known[1]];
        assert!(!ring.settled(open.clone(), &wrong).unwrap().is_empty());
        // An unknown that is part of its own definition stays.
        let round = [(n(4), plus(times(n(4), n(0)), first))];
        assert_eq!(ring.settled(open.clone(), &round).as_ref(), Some(&open));
        // 2^k is c.
        let (low, high) = (long(&[v[0]]), long(&[b64(c)]));
        let mut power = vec![b64(0); k as usize / 64];
        power.push(b64(1 << (k % 64)));
        assert!(ring.difference(times(low, long(&power)), times(high, low)).unwrap().is_empty());
        assert!(!ring.difference(times(low, long(&power)), low).unwrap().is_empty());
    }
}

/// A sequence of long numbers means the same to the solver and in a run.
#[test]
fn long_sequences_agree_with_runs() {
    let steps = [
        "(a[k] + w[k]) * w[1..3] % 0x3fffffffffffffffffffffffffffffffb",
        "a[k] * a[k >> 1] % 0x3fffffffffffffffffffffffffffffffb",
        "if k == 2 then w[0..3] else if k == 0 then 7 else (a[k - 1] + a[k]) % 0x3fffffffffffffffffffffffffffffffb",
        "(if k & 1 == 0 then w[k..k + 2] else a[k]) & 0xffffffffffffffff0000000000000001",
        "(m[8 * k..8 * k + 16] + a[k] * 3) % 0x100000000000000000000000000000000",
    ];
    let mut r = Rng(3);
    for step in steps {
        let head = "in rdi = w: &[u64; 6] / in rsi = m: &[u8; 48] / clobber none / stack 0";
        let src = block(&format!("{head} / seq a[0] = w[4], a[k + 1] = {step}, k < 4 / give a[4] == a[4]"), "ret");
        let b = &parse(&src).unwrap()[0];
        resolve(b).unwrap();
        let q = &b.seqs[0];
        assert!(q.size == if step.contains("& 0xff") { 2 } else { 2 + !step.contains("0x1000") as u64 }, "{step}: {}", q.size);
        let rs = regions(b);
        for _ in 0..20 {
            let mem: Vec<Vec<u8>> = (0..2).map(|_| (0..6).flat_map(|_| if r.next() % 4 == 0 { r.next() % 3 } else { r.next() }.to_le_bytes()).collect()).collect();
            let full = |m: &Vec<u8>| m.iter().enumerate().fold(arr_var(), |a, (i, x)| store(a, b64(i as u64), bv(8, *x as u64)));
            let arrs: Vec<T> = mem.iter().map(full).collect();
            let names = HashMap::new();
            let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &arrs, entry: &arrs, view: &[] };
            let defs = cx.sequence(q).0;
            // By the definition that the solver gets, from the first element on.
            let mut vals: HashMap<T, T> = HashMap::new();
            for i in 0..=4 {
                for t in seq(&defs, b64(i)) {
                    let says = written(subst(unfold(t), &mut HashMap::new()), &mut HashMap::new());
                    let N::Eq(x, y) = node(says) else { panic!("{:?}", node(says)) };
                    let v = if x == t { y } else { x };
                    let v = written(subst(v, &mut vals.clone()), &mut HashMap::new());
                    assert!(as_const(v).is_some(), "{step} {i}: {:?}", node(v));
                    vals.insert(t, v);
                }
            }
            let number = seq(&defs, b64(4)).iter().rev().fold(String::new(), |s, t| s + &format!("{:016x}", as_const(vals[t]).unwrap()));
            for (last, holds) in [(0, true), (1, false)] {
                let line = format!("give a[4] == 0x1{number} - 0x1{}{last}", "0".repeat(number.len() - 1));
                let src = src.replace("give a[4] == a[4]", &line);
                let b = &parse(&src).unwrap()[0];
                resolve(b).unwrap();
                let w = World { b, regions: &rs, ints: &|_| None, reg: &|_| None, now: &mem, entry: &mem, seqs: &Seqs::default() };
                if holds || !number.bytes().all(|x| x == b'0') {
                    assert_eq!(w.truth(&b.give[0].e), Ok(holds), "{step}: {line}");
                }
            }
        }
    }
}

/// What the checker proves about remainders, asked directly: in a whole program a run mostly finds a mistake first.
#[test]
fn only_true_claims_about_remainders_are_proven() {
    let mut sv = Solver::new().unwrap();
    let v: Vec<T> = (0..6).map(|_| var(64)).collect();
    let n = |k: usize| long(&[v[k], v[k + 1]]);
    let by = |x: T| modulo(130, 5, x);
    let same = |a: T, b: T| (0..3).map(|j| eq(part(j, a), part(j, b))).reduce(conj).unwrap();
    let small = |x: T| ult(x, b64(1 << 63));
    let one = long(&[b64(1)]);
    let (ab, two) = (by(times(n(0), n(2))), long(&[add(v[0], v[1])]));
    let sum = plus(long(&[v[0]]), long(&[v[1]]));
    let next = |x: T| by(times(x, plus(n(2), one)));
    let top = part(2, ab);
    // The carry of a + b, as `adc` finds it from a, b and the sum: with other numbers in its place it is none.
    let end = |some: T, no: T| ite(eq(ext(63, 63, or(and(v[0], v[1]), and(some, no))), bv(1, 1)), b64(1), b64(0));
    let with = |carry: T| same(by(long(&[add(v[0], v[1]), carry])), by(sum));
    let (any, no) = (or(v[0], v[1]), xor(add(v[0], v[1]), b64(u64::MAX)));
    let other = |x: T| modulo(130, 7, x);
    let either = |x: usize, y: usize| ite(ult(v[4], b64(7)), v[x], v[y]);
    for (facts, claim, holds) in [
        (vec![], same(ab, by(times(n(2), n(0)))), true),
        (vec![], same(ab, by(plus(times(n(0), n(2)), one))), false),
        (vec![], same(ab, by(times(n(0), n(4)))), false),
        // Whether the sum passes 2^64 depends on what is known.
        (vec![small(v[0]), small(v[1])], same(by(two), by(sum)), true),
        (vec![small(v[0])], same(by(two), by(sum)), false),
        (vec![], same(by(two), by(sum)), false),
        // The result of one step, known in all its parts or in some.
        (vec![same(by(n(4)), ab)], same(next(n(4)), next(times(n(0), n(2)))), true),
        (vec![eq(part(0, by(n(4))), part(0, ab))], same(next(n(4)), next(times(n(0), n(2)))), false),
        (vec![eq(part(0, by(n(4))), part(0, ab)), eq(part(1, by(n(4))), part(1, ab))], same(next(n(4)), next(times(n(0), n(2)))), false),
        (vec![], with(end(any, no)), true),
        (vec![], with(end(or(v[0], v[2]), no)), false),
        (vec![], with(end(any, xor(add(v[0], v[1]), v[2]))), false),
        // In each of two cases, which only one side speaks of.
        (vec![], same(by(times(plus(long(&[either(0, 1)]), long(&[either(1, 0)])), n(2))), by(times(sum, n(2)))), true),
        (vec![], same(by(times(plus(long(&[either(0, 1)]), long(&[either(0, 1)])), n(2))), by(times(sum, n(2)))), false),
        // By another divisor, the claim or what is known.
        (vec![], same(ab, other(times(n(0), n(2)))), false),
        (vec![same(other(n(4)), other(times(n(0), n(2))))], same(next(n(4)), next(times(n(0), n(2)))), false),
        // 130 bits are 2 more than two parts have.
        (vec![], ule(top, b64(3)), true),
        (vec![], ult(top, b64(3)), false),
        (vec![], ule(part(1, ab), b64(u64::MAX - 1)), false),
    ] {
        let facts: Vec<Fact> = facts.into_iter().map(|f| Fact::new(Formula::plain(f))).collect();
        let got = sv.prove_numbers(&facts, false, &Formula::plain(claim), &[], &[]);
        assert_eq!(got == Verdict::Proved, holds, "{:?} {got:?}", node(claim));
    }
}

/// What a callee says about its own sequence is known of ours if the two are the same. Ours goes on by step(own, place).
#[test]
fn a_sequence_of_a_callee_counts_only_if_ours_is_the_same() {
    let by = |x: T| modulo(130, 5, x);
    let v: Vec<T> = (0..8).map(|_| var(64)).collect();
    let (k, n, more) = (seq_index(), v[0], v[1]);
    let own3 = || long(&[own(0, k), own(1, k), own(2, k)]);
    let piece = |x: T| long(&[xor(x, k), b64(1)]);
    // (own + piece) * r, from a first number, up to an end.
    let of = |first: T, x: T, r: T, end: T, i: T| {
        let (first, step) = (by(long(&[first])), by(times(plus(own3(), piece(x)), long(&[r]))));
        seq(&[0, 1, 2].map(|j| SeqDef { first: part(j, first), step: part(j, step), end, limb: j }), i)
    };
    let result = long(&v[5..8]);
    let is = |s: &[T]| (0..3).map(|j| eq(part(j, by(result)), s[j as usize])).fold(bool(true), conj);
    let few = |p: T| ule(n, p);
    // A sequence of short numbers: x ^ k, or x ^ k + 1 from the place `from` on.
    let short = |x: T, from: u64, i: T| seq(&[SeqDef { first: x, step: ite(ult(k, b64(from)), xor(x, k), add(xor(x, k), b64(1))), end: v[0], limb: 0 }], i)[0];
    // Each element follows from the two before it: (the last & 255) + (the one before & 255) * 2, or the other way round.
    let two_back = |x: T, turned: bool| {
        let (a, b) = (and(own(0, k), b64(255)), and(own(0, sub(k, b64(1))), b64(255)));
        let (a, b) = if turned { (b, a) } else { (a, b) };
        seq(&[SeqDef { first: v[2], step: ite(eq(k, b64(0)), x, add(a, mul(b, b64(2)))), end: n, limb: 0 }], n)[0]
    };
    // Each element is one part of the remainder by 2^130 - c of a product.
    let rest = |j: u8, c: u64, x: T| seq(&[SeqDef { first: b64(0), step: part(j, modulo(130, c, times(long(&[x, k]), long(&[v[4], k])))), end: n, limb: 0 }], n)[0];
    // The lower part of a tag: the remainder of a sum with a product and a remainder in it.
    let low = |x: T, r: T| part(0, modulo(128, 0, plus(by(times(long(&[v[2], x]), long(&[r, r]))), long(&[x]))));
    let ours = of(v[2], v[3], v[4], n, n);
    let one = by(times(plus(long(&[v[2]]), long(&[v[3], b64(1)])), long(&[v[4]])));
    let two = by(times(plus(long(&[0, 1, 2].map(|j| part(j, one))), long(&[xor(v[3], b64(1)), b64(1)])), long(&[v[4]])));
    let mut sv = Solver::new().unwrap();
    for (name, known, promise, claim, holds) in [
        ("the same numbers by other names", vec![eq(more, v[3])], is(&of(v[2], more, v[4], n, n)), is(&ours), true),
        ("another piece", vec![], is(&of(v[2], more, v[4], n, n)), is(&ours), false),
        ("another first number", vec![eq(more, v[3])], is(&of(v[3], more, v[4], n, n)), is(&ours), false),
        ("another factor", vec![], is(&of(v[2], v[3], more, n, n)), is(&ours), false),
        ("the same only at the first places", vec![ule(b64(5), n)], is(&of(v[2], ite(ult(k, b64(3)), v[3], more), v[4], n, n)), is(&ours), false),
        ("the same at all its places", vec![few(b64(3))], is(&of(v[2], ite(ult(k, b64(3)), v[3], more), v[4], n, n)), is(&ours), true),
        ("theirs ends first", vec![few(more)], is(&of(v[2], xor(v[3], b64(0)), v[4], n, n)), is(&of(v[2], v[3], v[4], more, n)), true),
        ("ours ends first", vec![ult(n, more)], is(&of(v[2], v[3], v[4], more, more)), is(&of(v[2], v[3], v[4], n, more)), false),
        ("another place", vec![eq(more, v[3]), ult(b64(1), n)], is(&of(v[2], more, v[4], n, sub(n, b64(1)))), is(&ours), false),
        ("one step, written out", vec![], is(&of(v[2], v[3], v[4], b64(1), b64(1))), same_number(by(result), one), true),
        ("one step, but of two", vec![], is(&of(v[2], v[3], v[4], b64(2), b64(2))), same_number(by(result), one), false),
        ("two steps", vec![], is(&of(v[2], v[3], v[4], b64(2), b64(2))), same_number(by(result), two), true),
        ("two steps, past the end", vec![], is(&of(v[2], v[3], v[4], b64(1), b64(2))), same_number(by(result), two), false),
        ("worked out from the same", vec![eq(more, v[3])], eq(v[5], low(more, v[4])), eq(v[5], low(v[3], v[4])), true),
        ("worked out from others", vec![eq(more, v[3])], eq(v[5], low(more, v[2])), eq(v[5], low(v[3], v[4])), false),
        ("another part", vec![eq(more, v[3])], eq(v[5], low(more, v[4])), eq(v[6], low(v[3], v[4])), false),
        ("two back", vec![eq(more, v[3])], eq(v[5], two_back(more, false)), eq(v[5], two_back(v[3], false)), true),
        ("two back, the other way round", vec![eq(more, v[3])], eq(v[5], two_back(more, true)), eq(v[5], two_back(v[3], false)), false),
        ("parts", vec![eq(more, v[3])], eq(v[5], rest(0, 5, more)), eq(v[5], rest(0, 5, v[3])), true),
        ("parts, another one", vec![eq(more, v[3])], eq(v[5], rest(1, 5, more)), eq(v[5], rest(0, 5, v[3])), false),
        ("parts, by another divisor", vec![eq(more, v[3])], eq(v[5], rest(0, 7, more)), eq(v[5], rest(0, 5, v[3])), false),
        ("short numbers", vec![eq(more, v[3])], eq(v[5], short(more, 9, n)), eq(v[5], short(v[3], 9, n)), true),
        ("short numbers, another step at a late place", vec![eq(more, v[3])], eq(v[5], short(more, 8, n)), eq(v[5], short(v[3], 9, n)), false),
        ("short numbers that end before the other step", vec![eq(more, v[3]), few(b64(8))], eq(v[5], short(more, 8, n)), eq(v[5], short(v[3], 9, n)), true),
    ] {
        let mut facts: Vec<Fact> = known.into_iter().map(|f| Fact::new(Formula::plain(f))).collect();
        facts.push(Fact { promised: true, ..Fact::new(Formula::plain(promise)) });
        let got = sv.prove_numbers(&facts, false, &Formula::plain(claim), &[], &[]);
        assert_eq!(got == Verdict::Proved, holds, "{name}: {got:?}");
    }
}
fn same_number(a: T, b: T) -> T {
    (0..3).map(|j| eq(part(j, a), part(j, b))).fold(bool(true), conj)
}

// ---- what may be written ----

/// The first message about a block with these lines, or nothing.
fn says(lines: &str) -> String {
    let head = "in rdi = d: &mut [u64; 4] / in rsi = b: &[u8; n] / in rdx = n: u64 / in rcx = h: &[u32; 12] / clobber none / stack 0 / need n >= 64";
    let b = match parse(&block(&format!("{head} / {lines}"), "ret")) {
        Ok(b) => b,
        Err(e) => return format!("{e:?}"),
    };
    resolve(&b[0]).map_or_else(|e| format!("{e:?}"), |_| String::new())
}

#[test]
fn what_long_numbers_cannot_be_is_refused() {
    for ok in [
        "give d[0..4] % 0x3fffffffffffffffffffffffffffffffb == 0",
        "def p = 0x7fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffed / give d[0..4] % p < p",
        "give d[0..4] % 0x10000000000000000 == d[0]",
        "give b[n - 16..n - 16 + 16] == b[0..16]",
        "give h[n & 7..(n & 7) + 4] == h[2..6]",
        "give (d[0..4] & 0xff00000000000000000000) == 0",
        "seq x[0] = b[0..16], x[k + 1] = x[k] * x[k] % 0x3fffffffffffffffffffffffffffffffb, k < n / give x[n] == 0",
    ] {
        assert_eq!(says(ok), "", "{ok}");
    }
    for (bad, why) in [
        ("give d[0..4] % 0x10000000000000001 == 0", "takes only `%`"),
        ("give d[0..4] % 7 == 0", "takes only `%`"),
        ("give d[0..4] % d[0..2] == 0", "takes only `%`"),
        ("give d[0..4] ÷ 0x10000000000000000 == 0", "takes only `%`"),
        ("give d[0..4] | d[0..2] == 0", "must be a number"),
        ("give d[0..4] >> 3 == 0", "must be a number"),
        ("give d[0] == 18446744073709551616", "from 2^64 on"),
        ("give d[0] == 0x1_0000000000000000", "not a number"),
        ("give b[0..12] == 0", "16 to 256, in steps of 8"),
        ("give b[0..8] == 0", "16 to 256, in steps of 8"),
        ("give b[0..264] == 0", "16 to 256, in steps of 8"),
        ("give h[0..5] == 0", "16 to 256, in steps of 8"),
        ("give b[n..n - 16] == 0", "is written out"),
        ("give b[0..n] == 0", "is written out"),
        ("give d[0..4]", "true or false"),
        ("give d[d[0..2]] == 0", "must be a number"),
        ("seq x[0] = 1, x[k + 1] = x[k] * b[0..16], k < n / give x[n] == 0", "end the step with `% P`"),
        ("seq x[0] = 1, x[k + 1] = x[k] + b[0..16], k < n / give x[n] == 0", "end the step with `% P`"),
    ] {
        let got = says(bad);
        assert!(got.contains(why), "{bad}: {got}");
    }
    // One form for each number and range.
    for (from, to) in [
        ("0x00010000000000000000", "0x10000000000000000"),
        ("0xABCDEF0123456789abcdef", "0xabcdef0123456789abcdef"),
        ("b[(n - 16)..n - 16 + 16]", "b[n - 16..n - 16 + 16]"),
    ] {
        let line = |x: &str| block(&format!("in rdi = d: &mut [u64; 4] / in rsi = b: &[u8; n] / in rdx = n: u64 / clobber none / stack 0 / give d[0..2] == {x}"), "ret");
        assert_eq!(tenon::syntax::print(&parse(&line(from)).unwrap()), line(to));
    }
}

/// Wherever a line can have a long number, it is read as one.
#[test]
fn a_long_number_can_stand_in_any_line() {
    let head = "in rdi = d: &mut [u64; 4] / in rsi = w: &[u64; 2] / clobber none / stack 0";
    let is = "(if w[0..2] % 0x10000000000000000 == w[0] then 1 else 2)";
    let fixed = "(if 0x10000000000000000 * 2 % 0x10000000000000000 == 0 then 1 else 2)";
    let kept = "give forall i in 0..4: d[i] == old d[i]";
    for lines in [
        format!("seq x[0] = {is}, x[k + 1] = x[k], k < 1 / {kept} / give x[1] == 1"),
        format!("seq x[0] = 0, x[k + 1] = {is}, k < 1 / {kept} / give x[1] == 1"),
        format!("seq x[0] = 0, x[k + 1] = 1, k < {is} / {kept} / give x[1] == 1"),
        format!("{kept} / give {is} == 1"),
        format!("def one = {is} / {kept} / give one == 1"),
        format!("need {is} == 1 / {kept}"),
        format!("give forall i in 1..4: d[i] == old d[i] / loose d[0..{fixed}]"),
        format!("live d[i]: {fixed} == 1 / {kept}"),
    ] {
        let c = check_source(&block(&format!("{head} / {lines}"), "ret"), &mut Solver::new().unwrap());
        let codes: Vec<&str> = c.reports[0].problems.iter().map(|p| p.d.code).filter(|c| *c != "E-APPROVAL").collect();
        assert!(codes.is_empty(), "{lines}: {}", c.json);
    }
}

// ---- programs ----

fn program(n: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/programs/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
/// `src` with one piece of text exchanged is refused, with this code.
fn refused(src: &str, from: &str, to: &str, code: &str) {
    assert!(src.contains(from), "{from}");
    let c = check_source(&src.replacen(from, to, 1), &mut Solver::new().unwrap());
    let codes: Vec<&str> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect();
    assert!(codes.contains(&code), "{from} -> {to}: {codes:?} {}", c.json);
}

/// Multiplies by a part of the key and folds at 2^130, once for every 16 bytes.
#[test]
fn a_loop_of_remainders_is_proven() {
    let src = program("tag_blocks");
    let c = check_source(&src, &mut Solver::new().unwrap());
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
    // The bound that the loop keeps can be wider, but not narrower than what it leaves.
    let wider = src.replace("inv r10 <= 4", "inv r10 <= 5");
    assert!(check_source(&wider, &mut Solver::new().unwrap()).ok);
}
/// The same with the step as a block of its own, and with a last piece of 1 to 15 bytes.
#[test]
fn a_remainder_goes_through_calls() {
    let c = check_source(&program("tag_message"), &mut Solver::new().unwrap());
    for r in &c.reports {
        // `loose` waits for another agent, which nobody can be here.
        let codes: Vec<&str> = r.problems.iter().map(|p| p.d.code).filter(|c| *c != "E-APPROVAL").collect();
        assert!(codes.is_empty() && matches!(r.level, Level::Tested | Level::Proven) && r.contract == Some("strong"), "{}", c.json);
    }
}

/// Lost carries, wrong places and wrong constants.
#[test]
fn wrong_remainders_are_refused() {
    let (blocks, message) = (program("tag_blocks"), program("tag_message"));
    let of = |n: &str| message.split("\n\n").find(|b| b.starts_with(&format!("block {n}\n"))).unwrap().trim_end().to_owned() + "\n";
    let step = of("tag_step");
    for (src, from, to, code) in [
        (&blocks, "  adc r10, 1\n", "  adc r10, 0\n", "E-INV"),
        (&blocks, "  and r10, 3\n", "  and r10, 7\n", "E-INV"),
        (&blocks, "  shl rax, 62\n", "  shl rax, 61\n", "E-INV"),
        (&blocks, "  add r11, 5\n", "  add r11, 4\n", "E-UNKNOWN"),
        (&blocks, "  mov rax, 0xffffffc0ffffffc\n", "  mov rax, 0xffffffc0fffffff\n", "E-INV"),
        (&blocks, "  adc rbx, r8\n  adc r10, 0\n", "  adc rbx, r8\n", "E-INV"),
        (&blocks, "  inv r10 <= 4\n", "  inv r10 <= 3\n", "E-INV"),
        (&step, "  adc rdx, 0\n", "", "E-GIVE"),
        (&step, "  mov rax, r14\n  mul r8\n", "  mov rax, r13\n  mul r8\n", "E-GIVE"),
        (&step, "  and rax, -4\n", "  and rax, -8\n", "E-GIVE"),
        (&step, "  need h2 <= 4\n", "", "E-GIVE"),
        (&step, "  need r1 & 0xffffffc0ffffffc == r1\n", "", "E-GIVE"),
    ] {
        refused(src, from, to, code);
    }
}

/// Three calls that go on with the same sum: over memory as it came in, over memory that another call has changed, and over
/// one piece. The sums of the callee and of the contract are different sequences.
#[test]
fn a_sum_goes_on_through_three_calls() {
    let src = program("called_sums");
    let c = check_source(&src, &mut Solver::new().unwrap());
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
    let sum = "turn(d[2 * k]) + turn(d[2 * k + 1])";
    for (from, to, code) in [
        (sum, "turn(d[2 * k + 1]) + turn(d[2 * k])", "E-GIVE"),
        (sum, "d[2 * k] + turn(d[2 * k + 1])", "E-GIVE"),
        ("turn(v) = v ^ 0x5a5a5a5a", "turn(v) = v ^ 0x5a5a5a5b", "E-GIVE"),
        ("sum[0] = front[h >> 1]", "sum[0] = 0", "E-GIVE"),
        ("(high & 0xffffffc0ffffffc)", "(high & 0xffffffc0fffffff)", "E-GIVE"),
        ("  lea rsi, [rcx + 16]\n", "  mov rsi, rcx\n", "E-GIVE"),
        ("  mov edx, 2\n  call tag_add\n", "  mov edx, 0\n  call tag_add\n", "E-GIVE"),
        // So rare that only a proof can miss it.
        ("  adc r9, 0\n  mov qword [rcx], r8\n", "  mov qword [rcx], r8\n", "E-UNKNOWN"),
    ] {
        refused(&src, from, to, code);
    }
}
