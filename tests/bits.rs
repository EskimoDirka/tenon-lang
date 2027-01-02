//! Claims about sums of bits: each rule against plain numbers, each conclusion against the solver, and a checksum with
//! tables that must be accepted, or refused once anything in it is wrong.
use std::collections::HashMap;
use tenon::bits::*;
use tenon::check::{check_source, Level};
use tenon::contract::Formula;
use tenon::interp::Rng;
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::term::*;

fn value(t: T, vals: &HashMap<T, T>) -> u64 {
    as_const(subst(t, &mut vals.clone())).unwrap_or_else(|| panic!("{:?}", node(t)))
}
fn pick(r: &mut Rng, n: u64) -> u64 {
    r.next() % n
}
/// A random term of this width, mostly of what `Bits` knows.
fn build(r: &mut Rng, leaves: &[T], w: u8, deep: u32) -> T {
    let fit = |t: T| match width(t) {
        from if from > w => ext(w - 1, 0, t),
        _ => zx(w, t),
    };
    if deep == 0 {
        return if pick(r, 5) == 0 { bv(w, r.next() & mask(w)) } else { fit(leaves[pick(r, leaves.len() as u64) as usize]) };
    }
    let a = build(r, leaves, w, deep - 1);
    let b = build(r, leaves, w, deep - 1);
    let k = pick(r, w as u64) as u8;
    let c = bv(w, r.next() & mask(w));
    let bit = zx(w, ext(k, k, a));
    match pick(r, 16) {
        0..=2 => xor(a, b),
        3 => and(a, c),
        4 => or(a, c),
        13 => or(and(a, c), b),
        14 => sub(c, bit),
        5 => and(a, b),
        6 => zx(w, ext(w - 1, k, a)),
        7 if k > 0 => cat(ext(w - 1 - k, 0, a), ext(k - 1, 0, b)),
        8 => mul(bit, c),
        9 => sub(bv(w, 0), bit),
        10 => sub(bv(w, 0), b),
        // Sums with and without a carry.
        11 => add(and(a, c), and(b, bv(w, !as_const(c).unwrap() & mask(w)))),
        12 => add(a, c),
        _ => {
            let other = bv(w, r.next() & mask(w));
            let of = [and(a, bv(w, 1 << k)), bit, a][pick(r, 3) as usize];
            ite(eq(of, bv(w, [0, 1, 1 << k][pick(r, 3) as usize] & mask(w))), c, other)
        }
    }
}

#[test]
fn each_bit_is_the_sum_that_stands_for_it() {
    let mut r = Rng(3);
    let (mut long, mut by_rule) = (0, 0);
    for round in 0..6000 {
        let w = [8, 32, 64, 13][round % 4];
        let leaves = [var(w), var(64), var(8)];
        let t = build(&mut r, &leaves, w, 3);
        let vals: HashMap<T, T> = leaves.iter().map(|l| (*l, bv(width(*l), r.next() & mask(width(*l))))).collect();
        let mut bits = Bits::default();
        let rows = bits.of(t);
        assert_eq!(rows.len(), w as usize);
        for (i, row) in rows.iter().enumerate() {
            let on = (0..row.len() * 64).filter(|k| row[k / 64] >> (k % 64) & 1 == 1);
            let sum = on.fold(0, |s, k| s ^ if k == 0 { 1 } else {
                let (t, bit) = bits.unknown[k];
                value(t, &vals) >> bit & 1
            });
            assert_eq!(sum, value(t, &vals) >> i & 1, "bit {i} of {:?}", node(t));
            long += (row.iter().map(|x| x.count_ones()).sum::<u32>() > 2) as u32;
        }
        by_rule += bits.unknown.iter().all(|(t, _)| leaves.contains(t)) as u32;
    }
    assert!(long > 4000 && by_rule > 2000, "{long} {by_rule}");
}

#[test]
fn what_follows_by_bits_follows_for_the_solver() {
    let mut r = Rng(4);
    let mut sv = Solver::new().unwrap();
    let (mut yes, mut no, mut some) = (0, 0, 0);
    for round in 0..600 {
        let leaves = [var(8), var(8), var(8)];
        let term = |r: &mut Rng, deep| build(r, &leaves, 8, deep);
        let equal: Vec<(T, T)> = (0..4).map(|_| (term(&mut r, 1), term(&mut r, 2))).collect();
        let (a, b) = match round % 3 {
            // A sum of two of them, with the bits of one moved.
            0 => {
                let up = |t: T| and(cat(ext(4, 0, t), bv(3, 0)), bv(8, 0xf0));
                (xor(up(equal[0].0), equal[2].1), xor(equal[2].0, up(equal[0].1)))
            }
            // One bit only.
            1 => (ext(3, 3, equal[1].0), ext(3, 3, equal[1].1)),
            _ => (term(&mut r, 1), term(&mut r, 1)),
        };
        let found = Bits::default().follows(&equal, a, b);
        let Some(used) = found else {
            assert!(round % 3 == 2, "not found: {a:?} {b:?}");
            no += 1;
            continue;
        };
        // Only with the equations that it names: the conditions of the others are never looked at.
        let facts: Vec<Fact> = used.iter().map(|k| Fact::new(Formula::plain(eq(equal[*k].0, equal[*k].1)))).collect();
        let v = sv.prove(&facts, false, &Formula::plain(eq(a, b)), &[], &[]);
        assert_eq!(v, Verdict::Proved, "{used:?} of {equal:?} for {a:?} {b:?}");
        yes += 1;
        some += (!used.is_empty() && used.len() < 4) as u32;
    }
    assert!(yes > 350 && no > 50 && some > 200, "{yes} {no} {some}");
}

/// Both bits come from the same equation, which is then needed, though it is in the sum twice.
#[test]
fn an_equation_used_for_two_bits_is_named() {
    let (x, y) = (var(8), var(8));
    let bit = |t: T, k: u8| ext(k, k, t);
    let equal = [(x, y), (bit(x, 0), bit(x, 1))];
    let used = Bits::default().follows(&equal, bit(y, 0), bit(y, 1));
    assert_eq!(used, Some(vec![0, 1]));
}

/// `s[0] = 1`, `s[k + 1] = s[k] ^ 5`, up to `s[n]`, and a loop that has come to `x == s[i]`.
#[test]
fn a_fact_counts_only_where_it_holds() {
    let mut sv = Solver::new().unwrap();
    let (n, i, x) = (var(64), var(64), var(64));
    let c = b64;
    let d = SeqDef { first: c(1), step: xor(own(0, seq_index()), c(5)), end: n, limb: 0 };
    let s = |i: T| seq(&[d], i)[0];
    let next = add(i, c(1));
    let (inside, here, step) = (ult(i, n), eq(x, s(i)), xor(x, c(5)));
    let last = |by: u64| not(ult(add(i, c(by)), n));
    for (facts, goal, holds) in [
        (vec![here, inside], eq(step, s(next)), true),
        (vec![here], eq(step, s(next)), false),
        (vec![here, inside], eq(xor(x, c(4)), s(next)), false),
        (vec![inside], eq(step, s(next)), false),
        // After the loop.
        (vec![here, inside, last(1)], eq(step, s(n)), true),
        (vec![here, last(1)], eq(step, s(n)), false),
        (vec![here, inside, last(2)], eq(step, s(n)), false),
        (vec![here, inside, last(2)], eq(x, s(n)), false),
        (vec![here, inside, ult(next, n), ule(add(next, c(1)), n)], eq(x, s(n)), false),
        (vec![here, inside, ult(next, n), ule(add(next, c(1)), n)], eq(step, s(n)), false),
        // The bits above 8 are 0, or not.
        (vec![here, inside, ule(x, c(0xff))], eq(xor(and(x, c(0xff)), c(5)), s(next)), true),
        (vec![here, inside, ult(x, c(0x100))], eq(xor(and(x, c(0xff)), c(5)), s(next)), true),
        (vec![here, inside, ult(x, c(0x1ff))], eq(xor(and(x, c(0xff)), c(5)), s(next)), false),
        (vec![here, inside, ult(x, c(0x200))], eq(xor(and(x, c(0xff)), c(5)), s(next)), false),
        (vec![here, inside, ule(x, c(0x100))], eq(xor(and(x, c(0xff)), c(5)), s(next)), false),
        (vec![here, inside, not(ult(x, c(0xff)))], eq(xor(and(x, c(0xff)), c(5)), s(next)), false),
    ] {
        let facts: Vec<Fact> = facts.into_iter().map(|f| Fact::new(Formula::plain(f))).collect();
        let v = sv.prove_numbers(&facts, false, &Formula::plain(goal), &[], &[]);
        assert_eq!(v == Verdict::Proved, holds, "{:?} with {} facts", node(goal), facts.len());
    }
}

const TABLES: &str = include_str!("programs/crc_tables.tn");
#[test]
fn a_checksum_eight_bytes_at_a_time() {
    let r = &check_source(TABLES, &mut Solver::new().unwrap()).reports[0];
    assert!(r.level == Level::Proven && r.contract == Some("strong"), "{:?}", r.problems);
    let mistakes = [
        // One number of the table, one place in it, one range.
        ("* 0x3b6e20c8", "* 0x3b6e20c9"),
        ("in 48..64:", "in 48..63:"),
        ("dword [rdx + r9*4 + 896]", "dword [rdx + r9*4 + 832]"),
        // The polynomial, the start, the end and the step.
        ("0xedb88320\n  def", "0xedb88321\n  def"),
        ("crc[0] = 0xffffffff", "crc[0] = 0xfffffffe"),
        ("give r == crc[n] ^", "give r == crc[n - (n & 7)] ^"),
        ("  xor r8, rax\n  mov r9d", "  xor r8, r9\n  mov r9d"),
        // What is known in the loop.
        ("  inv rax <= 0xffffffff\n", ""),
    ];
    std::thread::scope(|s| {
        for (from, to) in mistakes {
            s.spawn(move || {
                assert!(TABLES.contains(from), "{from}");
                let broken = TABLES.replacen(from, to, 1);
                let c = check_source(&broken, &mut Solver::new().unwrap());
                assert!(c.reports.len() == 1 && c.reports[0].level != Level::Proven, "{from} -> {to}");
            });
        }
    });
}
