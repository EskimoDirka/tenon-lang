//! Numbers of any size, as 64-bit terms, the lowest first.
//!
//! TRUSTED. The remainders are tested against `World` in `contract.rs`, which works on bytes.
use crate::term::*;
use std::collections::HashMap;

/// a < b, for numbers of equal length: the borrow of a - b, as `sbb` finds it.
pub fn below(a: &[T], b: &[T]) -> T {
    a.iter().zip(b).fold(bool(false), |low, (x, y)| disj(ult(*x, *y), conj(low, eq(*x, *y))))
}
/// a * b, as long as both together, so nothing is lost. One row for each element of b, as on paper.
pub fn wide_mul(a: &[T], b: &[T]) -> Vec<T> {
    let mut sum = vec![b64(0); a.len() + b.len()];
    for (k, y) in b.iter().enumerate() {
        let mut row = vec![];
        let mut carry = b64(0);
        for x in a {
            let two = wide_add(&[mul(*x, *y), mul_high(*x, *y)], &[carry, b64(0)]);
            row.push(two[0]);
            carry = two[1];
        }
        row.push(carry);
        // The rows so far stay below what this one can add to.
        let part = wide_add(&sum[k..k + row.len()], &row);
        sum[k..k + row.len()].copy_from_slice(&part[..row.len()]);
    }
    sum
}
/// Did the sum r of a, b and perhaps 1 pass 2^64? Its top bit tells: both numbers have theirs
/// set, or one has and it is gone in r. Solvers handle this better than comparisons.
fn carry_out(a: T, b: T, r: T) -> T {
    let top = or(and(a, b), and(or(a, b), xor(r, b64(u64::MAX))));
    eq(ext(63, 63, top), bv(1, 1))
}
/// a + b, one element longer than both, so nothing is lost.
pub fn wide_add(a: &[T], b: &[T]) -> Vec<T> {
    let mut carry = bool(false);
    let mut out = vec![];
    for (x, y) in a.iter().zip(b) {
        let r = add(add(*x, *y), ite(carry, b64(1), b64(0)));
        carry = if as_bool(carry) == Some(false) { ult(r, *x) } else { carry_out(*x, *y, r) };
        out.push(r);
    }
    out.push(ite(carry, b64(1), b64(0)));
    out
}
/// a - b, for a >= b.
pub fn wide_sub(a: &[T], b: &[T]) -> Vec<T> {
    let mut borrow = bool(false);
    let mut out = vec![];
    for (x, y) in a.iter().zip(b) {
        out.push(sub(sub(*x, *y), ite(borrow, b64(1), b64(0))));
        borrow = disj(ult(*x, *y), conj(borrow, eq(*x, *y)));
    }
    out
}

/// Is `p`, given in parts of 64 bits, 2^k - c, so that `remainder` works? Then k and c.
pub fn modulus(p: &[u64]) -> Option<(u16, u64)> {
    let (last, rest) = p.split_last()?;
    let bits = 64 * p.len() as u32 - last.leading_zeros();
    if last.is_power_of_two() && rest.iter().all(|x| *x == 0) {
        return Some((u16::try_from(bits - 1).ok()?, 0));
    }
    // 2^k - p: each bit is turned round, plus 1.
    let top = if last.leading_zeros() == 0 { u64::MAX } else { (1 << (64 - last.leading_zeros())) - 1 };
    let turned = rest.iter().map(|x| !x).chain([!last & top]);
    let mut turned = turned.enumerate().filter(|(j, x)| *j > 0 && *x > 0);
    let c = (!p[0]).checked_add(1)?;
    // With a c this small, the first steps of `remainder` take away 32 bits each at least, and the last ones come below 2 p.
    (turned.next().is_none() && (bits >= 128 || bits > 64 && c < 1 << 32)).then_some((u16::try_from(bits).ok()?, c))
}
fn number(v: &[u64]) -> Vec<T> {
    v.iter().map(|x| b64(*x)).collect()
}
/// 2^k - c, as long as every number below it needs, or as long as 2^k if c is 0.
fn divisor(k: u16, c: u64) -> Vec<T> {
    let mut power = vec![0; k as usize / 64 + 1];
    power[k as usize / 64] = 1 << (k % 64);
    wide_sub(&number(&power), &number(&[&[c][..], &vec![0; power.len() - 1]].concat()))
}
/// x mod 2^k and x / 2^k.
fn split(x: &[T], k: u16) -> (Vec<T>, Vec<T>) {
    let (n, k) = (k as usize / 64, (k % 64) as u8);
    let mut low: Vec<T> = x.iter().take(n).copied().collect();
    if let (Some(x), 1..) = (x.get(n), k) {
        low.push(zx(64, ext(k - 1, 0, *x)));
    }
    let high = (n..x.len()).map(|j| match (k, x.get(j + 1)) {
        (0, _) => x[j],
        (_, None) => shr(x[j], k),
        (_, Some(next)) => cat(ext(k - 1, 0, *next), ext(63, k, x[j])),
    });
    (low, high.collect())
}
/// A smaller number, or none larger than it can be, with the same remainder by 2^k - c: 2^k counts as c.
fn folded(x: &[T], k: u16, c: u64) -> Vec<T> {
    let (low, high) = split(x, k);
    if high.is_empty() {
        return low;
    }
    sum(&low, &wide_mul(&high, &[b64(c)]))
}
/// x mod 2^k - c.
fn remainder(x: &[T], k: u16, c: u64) -> Vec<T> {
    let p = divisor(k, c);
    let twice = wide_add(&p, &p);
    // The largest number that x can be. For numbers that are known, all these functions work them out.
    let mut most: Vec<T> = x.iter().map(|x| b64(as_const(*x).unwrap_or(u64::MAX))).collect();
    let mut x = x.to_vec();
    let is_less = |a: &[T], b: &[T]| {
        let [a, b] = [a, b].map(|v| [v, &vec![b64(0); a.len().max(b.len()) - v.len()]].concat());
        below(&a, &b)
    };
    while as_bool(is_less(&most, &twice)) != Some(true) {
        x = folded(&x, k, c);
        // Every number up to `most` becomes at most 2^k - 1 + c * (most / 2^k).
        let ones = split(&vec![b64(u64::MAX); k as usize / 64 + 1], k).0;
        let high = split(&most, k).1;
        most = sum(&ones, &wide_mul(&high, &[b64(c)]));
    }
    // What is cut off here is 0, as x is below 2 p.
    x.resize(p.len(), b64(0));
    let less = below(&x, &p);
    x.iter().zip(wide_sub(&x, &p)).map(|(a, b)| ite(less, *a, b)).collect()
}
/// a + b, of any length.
fn sum(a: &[T], b: &[T]) -> Vec<T> {
    let n = a.len().max(b.len());
    let [a, b] = [a, b].map(|v| [v, &vec![b64(0); n - v.len()]].concat());
    wide_add(&a, &b)
}
/// The parts of a number.
pub fn parts_of(t: T) -> Vec<T> {
    match node(t) {
        N::Zero => vec![b64(0)],
        N::Long(..) => {
            let (mut at, mut out) = (t, vec![]);
            while let N::Long(x, more) = node(at) {
                out.push(x);
                at = more;
            }
            // All parts of a remainder together are that remainder, here above the others.
            if node(at) != N::Zero {
                out.extend(parts_of(at));
            }
            out
        }
        N::Plus(a, b) => sum(&parts_of(a), &parts_of(b)),
        N::Times(a, b) => wide_mul(&parts_of(a), &parts_of(b)),
        N::Mod(k, c, a) => remainder(&parts_of(a), k, c),
        n => unreachable!("not a long number: {n:?}"),
    }
}
/// The same with every part of a remainder worked out, so that all is in terms of 64 bits.
pub fn written(t: T, memo: &mut HashMap<T, T>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    let kids = kids(node(t));
    kids.iter().for_each(|k| {
        written(*k, memo);
    });
    let r = match node(t) {
        N::Part(_, m) => {
            // All parts at once, as the next ones are mostly wanted too.
            let N::Mod(k, c, a) = node(m) else { unreachable!() };
            let a = subst(a, memo);
            for (j, x) in remainder(&parts_of(a), k, c).into_iter().enumerate().take(parts_for(k)) {
                memo.insert(part(j as u8, m), x);
            }
            memo[&t]
        }
        N::Zero | N::Long(..) | N::Plus(..) | N::Times(..) | N::Mod(..) => return t,
        _ => subst(t, memo),
    };
    memo.insert(t, r);
    r
}

// ---- the same for numbers that are known ----

fn known(v: Vec<T>) -> Vec<u64> {
    v.into_iter().map(|x| as_const(x).expect("all parts are known")).collect()
}
/// x mod 2^k - c, and the same of a sum, a product and 0 - x, for x below that.
pub fn reduced(x: &[u64], k: u16, c: u64) -> Vec<u64> {
    known(remainder(&number(x), k, c))
}
pub fn added(x: &[u64], y: &[u64], k: u16, c: u64) -> Vec<u64> {
    known(remainder(&sum(&number(x), &number(y)), k, c))
}
pub fn multiplied(x: &[u64], y: &[u64], k: u16, c: u64) -> Vec<u64> {
    known(remainder(&wide_mul(&number(x), &number(y)), k, c))
}
pub fn opposite(x: &[u64], k: u16, c: u64) -> Vec<u64> {
    let p = divisor(k, c);
    let x = sum(&number(x), &[b64(0)]);
    known(remainder(&wide_sub(&p, &x[..p.len()]), k, c))
}
