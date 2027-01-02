//! Claims about sums of bits, as in checksums: each bit of a number is written as the sum, without carry, of bits of
//! unknowns. A claim follows if it is a sum of known equations. Solvers that try cases need far too long for this.
//!
//! TRUSTED. Every rule in `Bits::of` is one identity about bits, and tests try each with numbers.
use crate::term::*;
use std::collections::HashMap;

/// The bits that are summed, one for each bit set. Bit 0 is the number 1. The last part is never 0.
pub type Row = Vec<u64>;

pub fn sum(a: &Row, b: &Row) -> Row {
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let mut out = long.clone();
    out.iter_mut().zip(short).for_each(|(x, y)| *x ^= y);
    while out.last() == Some(&0) {
        out.pop();
    }
    out
}
fn one(at: usize) -> Row {
    let mut r = vec![0; at / 64 + 1];
    r[at / 64] = 1 << (at % 64);
    r
}
fn known(r: &Row) -> Option<bool> {
    match r[..] {
        [] => Some(false),
        [1] => Some(true),
        _ => None,
    }
}

#[derive(Default)]
pub struct Bits {
    /// The unknowns, each the bit of a term. Number 0 is not used.
    pub unknown: Vec<(T, u8)>,
    memo: HashMap<T, Vec<Row>>,
}

impl Bits {
    /// The bits of a term, the lowest first.
    pub fn of(&mut self, t: T) -> Vec<Row> {
        if let Some(r) = self.memo.get(&t) {
            return r.clone();
        }
        let w = width(t) as usize;
        let rows = match node(t) {
            N::Bv(_, v) => (0..w).map(|i| if v >> i & 1 == 1 { one(0) } else { vec![] }).collect(),
            N::Xor(a, b) => self.of(a).iter().zip(&self.of(b)).map(|(a, b)| sum(a, b)).collect(),
            N::And(a, b) => self.each(t, a, b, |a, b| match (known(a), known(b)) {
                (Some(false), _) | (_, Some(false)) => Some(vec![]),
                (Some(true), _) => Some(b.clone()),
                (_, Some(true)) => Some(a.clone()),
                _ => None,
            }),
            // Without a carry, as no bit can be 1 in both.
            N::Add(a, b) if self.of(a).iter().zip(&self.of(b)).all(|(a, b)| a.is_empty() || b.is_empty()) => self.of(xor(a, b)),
            N::Or(a, b) => self.each(t, a, b, |a, b| match (known(a), known(b)) {
                (Some(true), _) | (_, Some(true)) => Some(one(0)),
                (Some(false), _) => Some(b.clone()),
                (_, Some(false)) => Some(a.clone()),
                _ => None,
            }),
            N::Ext(h, l, a) => self.of(a)[l as usize..=h as usize].to_vec(),
            N::Cat(a, b) => [self.of(b), self.of(a)].concat(),
            N::Zx(_, a) => {
                let mut r = self.of(a);
                r.resize(w, vec![]);
                r
            }
            // One bit times a number: its bits, if that bit is 1.
            N::Mul(a, b) | N::Mul(b, a) if as_const(b).is_some() && self.single(a).is_some() => {
                let (bit, n) = (self.single(a).unwrap(), as_const(b).unwrap());
                (0..w).map(|i| if n >> i & 1 == 1 { bit.clone() } else { vec![] }).collect()
            }
            // 0 less one bit: that bit everywhere.
            N::Sub(z, a) if as_const(z) == Some(0) && self.single(a).is_some() => vec![self.single(a).unwrap(); w],
            // One of two constants, by one bit: x + bit * (x + y).
            N::Ite(c, x, y) if as_const(x).is_some() && as_const(y).is_some() && self.truth(c).is_some() => {
                let (bit, x, y) = (self.truth(c).unwrap(), as_const(x).unwrap(), as_const(y).unwrap());
                let at = |i: usize| if (x ^ y) >> i & 1 == 1 { bit.clone() } else { vec![] };
                (0..w).map(|i| if y >> i & 1 == 1 { sum(&one(0), &at(i)) } else { at(i) }).collect()
            }
            _ => (0..w).map(|i| self.fresh(t, i)).collect(),
        };
        self.memo.insert(t, rows.clone());
        rows
    }
    fn fresh(&mut self, t: T, bit: usize) -> Row {
        if self.unknown.is_empty() {
            self.unknown.push((t, 0));
        }
        self.unknown.push((t, bit as u8));
        one(self.unknown.len() - 1)
    }
    fn each(&mut self, t: T, a: T, b: T, f: impl Fn(&Row, &Row) -> Option<Row>) -> Vec<Row> {
        let (a, b) = (self.of(a), self.of(b));
        (0..a.len()).map(|i| f(&a[i], &b[i]).unwrap_or_else(|| self.fresh(t, i))).collect()
    }
    /// The lowest bit, if all others are 0.
    fn single(&mut self, t: T) -> Option<Row> {
        let r = self.of(t);
        r[1..].iter().all(|x| x.is_empty()).then(|| r[0].clone())
    }
    /// 1 if the two numbers are equal, for a comparison that one bit decides.
    fn truth(&mut self, c: T) -> Option<Row> {
        let N::Eq(a, b) = node(c) else { return None };
        if as_const(a).or(as_const(b)).is_none() {
            return None;
        }
        let other: Vec<Row> = self.of(a).iter().zip(&self.of(b)).map(|(a, b)| sum(a, b)).filter(|r| !r.is_empty()).collect();
        // Bits that differ always have the sum 1.
        (other.len() == 1).then(|| sum(&other[0], &one(0)))
    }
    /// The numbers of the equations from which it follows that a and b are equal, if they are enough.
    pub fn follows(&mut self, equal: &[(T, T)], a: T, b: T) -> Option<Vec<usize>> {
        // Each a sum that is 0, by its highest unknown, and all equations that it comes from, of whatever bits.
        let mut zero: HashMap<usize, (Row, Row)> = HashMap::new();
        for (k, (x, y)) in equal.iter().enumerate() {
            for (x, y) in self.of(*x).iter().zip(&self.of(*y)) {
                let (left, from) = without(&zero, sum(x, y), one(k));
                if let Some(h) = highest(&left) {
                    zero.insert(h, (left, from));
                }
            }
        }
        let mut used: Row = vec![];
        for (x, y) in self.of(a).iter().zip(&self.of(b)) {
            let (left, from) = without(&zero, sum(x, y), vec![]);
            if !left.is_empty() {
                return None;
            }
            used = both(&used, &from);
        }
        Some((0..equal.len()).filter(|k| used.get(k / 64).is_some_and(|u| u >> (k % 64) & 1 == 1)).collect())
    }
}
/// All that is in one or in the other.
fn both(a: &Row, b: &Row) -> Row {
    let (long, short) = if a.len() < b.len() { (b, a) } else { (a, b) };
    let mut out = long.clone();
    out.iter_mut().zip(short).for_each(|(x, y)| *x |= y);
    out
}
fn highest(r: &Row) -> Option<usize> {
    r.last().map(|l| r.len() * 64 - 1 - l.leading_zeros() as usize)
}
/// The sum after adding what is 0 until no highest unknown has an equation, and the equations in it.
fn without(zero: &HashMap<usize, (Row, Row)>, mut r: Row, mut from: Row) -> (Row, Row) {
    let mut left: Row = vec![];
    while let Some(h) = highest(&r) {
        if let Some((z, f)) = zero.get(&h) {
            r = sum(&r, z);
            from = both(&from, f);
        } else {
            left = sum(&left, &one(h));
            r = sum(&r, &one(h));
        }
    }
    (left, from)
}
