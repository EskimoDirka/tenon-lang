//! Equal remainders of long numbers, by algebra: each side is written as a sum of products of
//! unknown whole numbers, and the difference must vanish. No solver compares products this way.
//!
//! TRUSTED. Every rule in `Ring::whole` is one identity about whole numbers, and tests try each with numbers.
use crate::long::*;
use crate::term::*;
use std::collections::{BTreeMap, HashMap};

/// A sum of products. Each key is a product of terms, sorted, each standing for its value without a sign.
/// The factor before it is below the divisor, in parts of 64 bits, and not 0.
pub type Sum = BTreeMap<Vec<T>, Vec<u64>>;
/// More products than this in one number are not worth the time.
const MOST: usize = 5000;

pub struct Ring {
    k: u16,
    c: u64,
    memo: HashMap<T, Sum>,
}

impl Ring {
    /// Remainders by 2^k - c.
    pub fn new(k: u16, c: u64) -> Ring {
        Ring { k, c, memo: HashMap::new() }
    }
    /// x - y as a sum of products, if it is not too long. It is empty only if both have the same remainder.
    pub fn difference(&mut self, x: T, y: T) -> Option<Sum> {
        let mut memo = HashMap::new();
        let [x, y] = [x, y].map(|t| one_form(t, &mut memo));
        let (x, y) = (self.number(x)?, self.number(y)?);
        let y = self.times(&y, &self.minus(&self.power(0)))?;
        self.plus(x, &y)
    }
    /// The same number, for the remainder, after what is known: that the two numbers in each pair have equal remainders.
    /// Each pair says what one of its unknowns is, which then goes out of the sum.
    pub fn settled(&mut self, mut s: Sum, equal: &[(T, T)]) -> Option<Sum> {
        let mut is: Vec<(T, Sum)> = vec![];
        for (a, b) in equal {
            let mut zero = self.difference(*a, *b)?;
            let alone = |t: T, zero: &Sum| zero.keys().filter(|p| p.contains(&t)).count() == 1;
            let one = self.power(0).remove(&vec![]).unwrap();
            // The newest is a result of what the others are.
            let lead = zero.iter().filter(|(p, f)| p.len() == 1 && **f == one && matches!(node(p[0]), N::Var(..)) && alone(p[0], &zero));
            let Some(lead) = lead.map(|(p, _)| p[0]).max() else { continue };
            zero.remove(&vec![lead]);
            let value = self.times(&zero, &self.minus(&self.power(0)))?;
            is.push((lead, value));
        }
        // Each round leaves only what is older, or else it ends without an answer.
        for _ in 0..equal.len() {
            for (t, value) in &is {
                while let Some(p) = s.keys().find(|p| p.contains(t)).cloned() {
                    let f = s.remove(&p).unwrap();
                    let mut rest = p;
                    rest.remove(rest.iter().position(|x| x == t).unwrap());
                    let more = self.times(&Sum::from([(rest, f)]), value)?;
                    s = self.plus(s, &more)?;
                }
            }
        }
        Some(s)
    }
    fn constant(&self, v: &[u64]) -> Sum {
        let v = reduced(v, self.k, self.c);
        if v.iter().all(|x| *x == 0) { Sum::new() } else { Sum::from([(vec![], v)]) }
    }
    fn power(&self, n: u32) -> Sum {
        let mut v = vec![0; n as usize / 64 + 1];
        v[n as usize / 64] = 1 << (n % 64);
        self.constant(&v)
    }
    /// 0 - s, for a number s without unknowns.
    fn minus(&self, s: &Sum) -> Sum {
        s.iter().map(|(p, f)| (p.clone(), opposite(f, self.k, self.c))).collect()
    }
    fn plus(&self, mut a: Sum, b: &Sum) -> Option<Sum> {
        for (p, f) in b {
            let sum = match a.get(p) {
                Some(g) => added(f, g, self.k, self.c),
                None => f.clone(),
            };
            if sum.iter().all(|x| *x == 0) { a.remove(p) } else { a.insert(p.clone(), sum) };
        }
        (a.len() <= MOST).then_some(a)
    }
    fn times(&self, a: &Sum, b: &Sum) -> Option<Sum> {
        if a.len() * b.len() > MOST {
            return None;
        }
        let mut out = Sum::new();
        for (p, f) in a {
            for (q, g) in b {
                let mut pq = [&p[..], q].concat();
                pq.sort();
                out = self.plus(out, &Sum::from([(pq, multiplied(f, g, self.k, self.c))]))?;
            }
        }
        Some(out)
    }
    /// a + 2^n * b, or a - 2^n * b.
    fn and_power(&self, a: Sum, n: u32, b: &Sum, less: bool) -> Option<Sum> {
        let f = if less { self.minus(&self.power(n)) } else { self.power(n) };
        self.plus(a, &self.times(&f, b)?)
    }
    fn number(&mut self, t: T) -> Option<Sum> {
        match node(t) {
            N::Zero => Some(Sum::new()),
            N::Long(low, rest) => {
                let (low, rest) = (self.whole(low)?, self.number(rest)?);
                self.and_power(low, 64, &rest, false)
            }
            N::Plus(a, b) => {
                let (a, b) = (self.number(a)?, self.number(b)?);
                self.plus(a, &b)
            }
            N::Times(a, b) => {
                let (a, b) = (self.number(a)?, self.number(b)?);
                self.times(&a, &b)
            }
            // The remainder itself: its parts are terms like any others.
            _ => self.number(long(&parts_of(t))),
        }
    }
    /// The value of a term without a sign.
    fn whole(&mut self, t: T) -> Option<Sum> {
        if let Some(s) = self.memo.get(&t) {
            return Some(s.clone());
        }
        let w = width(t) as u32;
        let s = match node(t) {
            N::Bv(_, v) => self.constant(&[v]),
            // What does not fit is taken away again. Whether there was any is a number of its own, 0 or 1.
            N::Add(a, b) => {
                let (x, y, over) = (self.whole(a)?, self.whole(b)?, self.whole(over(a, b))?);
                let sum = self.plus(x, &y)?;
                self.and_power(sum, w, &over, true)?
            }
            N::Sub(a, b) => {
                let (x, y, under) = (self.whole(a)?, self.whole(b)?, self.whole(one_if(ult(a, b)))?);
                let less = self.and_power(x, 0, &y, true)?;
                self.and_power(less, w, &under, false)?
            }
            N::Mul(a, b) if w == 64 => {
                let (x, y, high) = (self.whole(a)?, self.whole(b)?, self.whole(mul_high(a, b))?);
                let product = self.times(&x, &y)?;
                self.and_power(product, 64, &high, true)?
            }
            // One term for both orders.
            N::MulHigh(a, b) if b < a => self.whole(mul_high(b, a))?,
            N::Zx(_, a) => self.whole(a)?,
            N::Cat(a, b) => {
                let (high, low) = (self.whole(a)?, self.whole(b)?);
                self.and_power(low, width(b) as u32, &high, false)?
            }
            // x / 2^l, less what lies above bit h.
            N::Ext(h, l, a) if (h as u32) < width(a) as u32 - 1 => {
                let (x, above) = (self.moved(a, l)?, self.moved(a, h + 1)?);
                self.and_power(x, w, &above, true)?
            }
            N::And(a, m) | N::And(m, a) if as_const(m).is_some_and(|m| one_run(m)) => {
                let m = as_const(m).unwrap();
                let (l, h) = (m.trailing_zeros() as u8, 63 - m.leading_zeros() as u8);
                let part = self.whole(ext(h, l, a))?;
                self.and_power(Sum::new(), l as u32, &part, false)?
            }
            // No bit is set in both.
            N::Or(a, b) | N::Xor(a, b) if may_be_set(a) & may_be_set(b) == 0 => {
                let (a, b) = (self.whole(a)?, self.whole(b)?);
                self.plus(a, &b)?
            }
            N::Ite(c, a, b) if (as_const(a), as_const(b)) == (Some(1), Some(0)) => match carried(c) {
                Some(all) => {
                    let mut sum = Sum::new();
                    for x in all {
                        let x = self.whole(x)?;
                        sum = self.plus(sum, &x)?;
                    }
                    sum
                }
                None => self.unknown(t),
            },
            _ => self.unknown(t),
        };
        self.memo.insert(t, s.clone());
        Some(s)
    }
    fn unknown(&self, t: T) -> Sum {
        self.times(&Sum::from([(vec![t], vec![1])]), &self.power(0)).unwrap()
    }
    /// x / 2^n.
    fn moved(&mut self, x: T, n: u8) -> Option<Sum> {
        match n {
            0 => self.whole(x),
            _ => self.whole(ext(width(x) - 1, n, x)),
        }
    }
}

/// The same with one form for x * 2^n, so that a place in memory found by `shl` is the one of the contract.
pub fn one_form(t: T, memo: &mut HashMap<T, T>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    kids(node(t)).into_iter().for_each(|k| {
        one_form(k, memo);
    });
    let r = subst(t, memo);
    let r = match node(r) {
        N::Mul(a, b) if width(r) == 64 => match as_const(b) {
            Some(n) if n.is_power_of_two() => shl(a, n.trailing_zeros() as u8),
            _ => r,
        },
        // The place of an element, as the contract counts it and as the code does.
        N::Sel(m, i) => sel(m, one_sum(multiples(i))),
        // Two halves that were read apart are what one read of both gives.
        N::Add(a, b) => match (node(a), node(b)) {
            (N::Zx(_, low), N::Cat(high, none)) | (N::Cat(high, none), N::Zx(_, low)) if as_const(none) == Some(0) && width(low) == width(none) => side_by_side(high, low),
            _ => r,
        },
        _ => r,
    };
    memo.insert(t, r);
    r
}
/// The same place, with x * 2^n for each x that was shifted by n.
fn multiples(t: T) -> T {
    match node(t) {
        N::Add(a, b) => add(multiples(a), multiples(b)),
        N::Cat(high, none) if as_const(none) == Some(0) => match node(high) {
            N::Ext(h, 0, x) if width(x) == 64 && h + width(none) == 63 => mul(one_sum(multiples(x)), b64(1 << width(none))),
            _ => t,
        },
        _ => t,
    }
}
/// `cat` with the highest part alone, as a read of memory gives it.
fn side_by_side(high: T, low: T) -> T {
    match node(high) {
        N::Cat(a, b) => side_by_side(a, side_by_side(b, low)),
        _ => cat(high, low),
    }
}
/// Are the bits that are set in m side by side?
fn one_run(m: u64) -> bool {
    m != 0 && (m >> m.trailing_zeros()) & (m >> m.trailing_zeros()).wrapping_add(1) == 0
}
fn one_if(c: T) -> T {
    ite(c, b64(1), b64(0))
}
/// 1 if a + b passes the width of the two, else 0. One term for both orders.
fn over(a: T, b: T) -> T {
    let (a, b) = if b < a { (b, a) } else { (a, b) };
    one_if(ult(add(a, b), a))
}
/// All bits that can be 1.
fn may_be_set(t: T) -> u64 {
    match node(t) {
        N::Bv(_, v) => v,
        N::Zx(_, a) => may_be_set(a),
        N::Cat(a, b) => may_be_set(a) << width(b) | may_be_set(b),
        N::And(a, b) => may_be_set(a) & may_be_set(b),
        _ => mask(width(t)),
    }
}
/// If this is the way in which `add`, `adc` or `wide_add` finds what is carried on, the terms `over` that together are it.
fn carried(c: T) -> Option<Vec<T>> {
    match node(c) {
        // x + y < x
        N::Ult(r, x) => match node(r) {
            N::Add(a, b) if x == a || x == b => {
                let all = over(a, b);
                (all != one_if(c)).then(|| vec![all])
            }
            _ => None,
        },
        // The top bit of a & b | (a | b) & !r, where r is a + b or a + b + 1. At most one of the two sums passes the end.
        N::Eq(top, one) if as_const(one) == Some(1) => {
            let N::Ext(63, 63, top) = node(top) else { return None };
            let N::Or(both, any) = node(top) else { return None };
            let (N::And(a, b), N::And(some, no)) = (node(both), node(any)) else { return None };
            let N::Xor(r, _) = node(no) else { return None };
            if some != or(a, b) || no != xor(r, b64(u64::MAX)) {
                return None;
            }
            let sum = add(a, b);
            if r == sum {
                return Some(vec![over(a, b)]);
            }
            let N::Add(p, q) = node(r) else { return None };
            [p, q].into_iter().filter(|x| matches!(node(*x), N::Ite(_, x, y) if (as_const(x), as_const(y)) == (Some(1), Some(0))))
                .find(|x| add(sum, *x) == r).map(|x| vec![over(a, b), over(sum, x)])
        }
        _ => None,
    }
}
