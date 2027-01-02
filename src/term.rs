//! Solver terms: hash-consed, so equal structure means equal id.
//!
//! TRUSTED. The constructors fold constants and apply a few rewrites. Tests
//! compare each one with Z3 and with evaluation on random constants.
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct T(u32);

/// Bit-vector widths are 1..=64. `Arr` maps 64-bit byte offsets to bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum N {
    Bool(bool),
    Bv(u8, u64),
    Var(u8, u32),
    ArrVar(u32),
    Add(T, T),
    Sub(T, T),
    Mul(T, T),
    And(T, T),
    Or(T, T),
    Xor(T, T),
    /// Quotient and remainder, unsigned. By 0 they are all ones and the first number, as in SMT.
    Udiv(T, T),
    Urem(T, T),
    /// High 64 bits of the unsigned 128-bit product.
    MulHigh(T, T),
    /// True when the unsigned product does not overflow.
    MulOk(T, T),
    /// The same for the signed product.
    SmulOk(T, T),
    Eq(T, T),
    Ult(T, T),
    Not(T),
    Conj(T, T),
    Disj(T, T),
    /// The first moved right by the second, which may be any number.
    Lshr(T, T),
    /// Element of a contract's sequence: its number in the table of definitions, and the index.
    Seq(u32, T),
    /// The element of an array of bytes that starts at this offset, as a number of 64 bits.
    /// Only for questions that read nothing else of that array: see `words` in `solve.rs`.
    Elem(T, T),
    /// Bits hi..=lo.
    Ext(u8, u8, T),
    /// First operand is the high part.
    Cat(T, T),
    Zx(u8, T),
    /// Widened with copies of the top bit.
    Sx(u8, T),
    /// Condition, then, else. For bit-vectors only.
    Ite(T, T, T),
    Store(T, T, T),
    /// Old array, first byte, byte count, new array: the new one inside the
    /// range and the old one outside. `sel` always resolves it, so the solver never sees it.
    Splice(T, T, T, T),
    /// Memory whose byte `i` is byte `i + k` of another. Only inside `Splice`.
    Moved(T, T),
    /// Memory with the same byte everywhere. Inside `Splice`, or what a port was sent before a block starts.
    Fill(T),
    Sel(T, T),
    // Numbers of any size, which are whole numbers, not bit-vectors. The solver never sees one: `long::written`
    // puts elements of 64 bits in their place.
    /// 0.
    Zero,
    /// The first, of 64 bits, plus 2^64 times the second.
    Long(T, T),
    Plus(T, T),
    Times(T, T),
    /// The remainder by 2^k - c, for these k and c, which `long::modulus` has checked.
    Mod(u16, u64, T),
    /// 64 bits of such a remainder. Part 0 is the lowest.
    Part(u8, T),
}

/// Equal nodes are still found by comparing them whole, so a poor hash costs only time.
#[derive(Default)]
struct Quick(u64);
impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
    fn write(&mut self, b: &[u8]) {
        for c in b.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(w));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v.into());
    }
    fn write_u8(&mut self, v: u8) {
        self.write_u64(v.into());
    }
    fn write_usize(&mut self, v: usize) {
        self.write_u64(v as u64);
    }
    fn write_isize(&mut self, v: isize) {
        self.write_u64(v as u64);
    }
}
#[derive(Default)]
struct Arena {
    nodes: Vec<N>,
    ids: HashMap<N, T, std::hash::BuildHasherDefault<Quick>>,
    vars: u32,
    seqs: Vec<SeqDef>,
    /// What stands for the index in every `SeqDef::step`.
    hole: Option<T>,
}
/// A sequence of long numbers is one of these for each 64 bits, side by side in the table, and `limb` tells which.
/// `s[0] == first`, and `s[k + 1] == step` for every `k < end`, where `step` speaks of `k` and of elements of `s` up to `s[k]`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SeqDef {
    pub first: T,
    pub step: T,
    pub end: T,
    pub limb: u8,
}
thread_local!(static A: RefCell<Arena> = RefCell::default());

pub fn node(t: T) -> N {
    A.with(|a| a.borrow().nodes[t.0 as usize])
}
fn mk(n: N) -> T {
    A.with(|a| {
        let a = &mut *a.borrow_mut();
        *a.ids.entry(n).or_insert_with(|| {
            a.nodes.push(n);
            T(a.nodes.len() as u32 - 1)
        })
    })
}
fn next_var() -> u32 {
    A.with(|a| {
        let mut a = a.borrow_mut();
        a.vars += 1;
        a.vars
    })
}
pub fn var(w: u8) -> T {
    mk(N::Var(w, next_var()))
}
/// The term for the index in the step of any sequence.
pub fn seq_index() -> T {
    if let Some(h) = A.with(|a| a.borrow().hole) {
        return h;
    }
    let h = var(64);
    A.with(|a| a.borrow_mut().hole = Some(h));
    h
}
/// In the step of a sequence, an element of that sequence itself. Nothing is known about it there.
/// `OWN - j` is its part `j`.
const OWN: u32 = u32::MAX;
pub fn own(limb: u8, i: T) -> T {
    element(OWN - limb as u32, i)
}
/// Which part of an element of the sequence itself is it?
fn own_part(k: u32) -> Option<u32> {
    (k > OWN - 256).then(|| OWN - k)
}
/// The parts of element `i`. Equal definitions are one sequence, so what is known of one is known of the other.
pub fn seq(d: &[SeqDef], i: T) -> Vec<T> {
    assert!(d.iter().flat_map(|d| [d.first, d.step, d.end, i]).all(|t| width(t) == 64));
    assert!(d.iter().enumerate().all(|(j, d)| d.limb as usize == j));
    let k = A.with(|a| {
        let seqs = &mut a.borrow_mut().seqs;
        seqs.windows(d.len()).position(|x| x == d).unwrap_or_else(|| {
            seqs.extend(d);
            seqs.len() - d.len()
        })
    });
    (0..d.len()).map(|j| element((k + j) as u32, i)).collect()
}
/// An index has one form, a sum of multiples plus a constant, so that `s[k - 16 + 5]` and `s[k - 11]` are the same term, and
/// so are `s[8 * (n - (r - 1))]` and `s[8 * (n - r) + 8]`.
pub fn element(k: u32, i: T) -> T {
    mk(N::Seq(k, one_sum(i)))
}
/// A number as a sum of multiples plus a constant, if it is not too long.
pub fn one_sum(i: T) -> T {
    /// Adds `times * t` to the sum. Terms can share parts many times over, so this ends after `left` of them.
    fn go(t: T, times: u64, sum: &mut Vec<(T, u64)>, plus: &mut u64, left: &mut u32) {
        *left = left.saturating_sub(1);
        match node(t) {
            _ if *left == 0 => {}
            N::Bv(_, v) => *plus = plus.wrapping_add(v.wrapping_mul(times)),
            N::Add(a, b) => {
                go(a, times, sum, plus, left);
                go(b, times, sum, plus, left);
            }
            N::Sub(a, b) => {
                go(a, times, sum, plus, left);
                go(b, times.wrapping_neg(), sum, plus, left);
            }
            N::Mul(a, b) if as_const(b).is_some() => go(a, times.wrapping_mul(as_const(b).unwrap()), sum, plus, left),
            _ => match sum.iter_mut().find(|x| x.0 == t) {
                Some(x) => x.1 = x.1.wrapping_add(times),
                None => sum.push((t, times)),
            },
        }
    }
    let (mut sum, mut plus, mut left) = (vec![], 0, 200);
    go(i, 1, &mut sum, &mut plus, &mut left);
    if left == 0 {
        return i;
    }
    sum.sort();
    // What is taken away comes last.
    let (up, down): (Vec<_>, Vec<_>) = sum.into_iter().filter(|x| x.1 != 0).partition(|x| x.1 >> 63 == 0);
    let times = |(t, n): (T, u64)| if n == 1 { t } else { mul(t, b64(n)) };
    let first = up.into_iter().map(times).reduce(add);
    let last = |a, (t, n): (T, u64)| sub(a, times((t, n.wrapping_neg())));
    match (first, down.is_empty()) {
        (Some(a), _) => add(down.into_iter().fold(a, last), b64(plus)),
        (None, true) => b64(plus),
        (None, false) => down.into_iter().fold(b64(plus), last),
    }
}
/// The definition of the sequence with this number, one for each part of its elements, and the number of its lowest parts.
pub fn defined(k: u32) -> Option<(u32, Vec<SeqDef>)> {
    if own_part(k).is_some() {
        return None;
    }
    A.with(|a| {
        let all = &a.borrow().seqs;
        let from = k as usize - all[k as usize].limb as usize;
        Some((from as u32, all[from..].iter().enumerate().take_while(|(j, d)| d.limb as usize == *j).map(|(_, d)| *d).collect()))
    })
}
/// The step of a sequence from place `k` to the next one, with the elements of sequence `own` for its own.
pub fn step_at(d: &SeqDef, k: T, own: u32) -> T {
    subst_own(d.step, &mut HashMap::from([(seq_index(), k)]), Some(own))
}
/// What the definition says about one element, for `Seq` terms.
pub fn unfold(t: T) -> T {
    let N::Seq(_, i) = node(t) else { panic!("not an element of a sequence") };
    unfold_after(t, add(i, b64(u64::MAX)))
}
/// The same with `p` for the place before this one. It must be that number, but may be written in another way.
pub fn unfold_after(t: T, p: T) -> T {
    let N::Seq(k, i) = node(t) else { panic!("not an element of a sequence") };
    if own_part(k).is_some() {
        return bool(true);
    }
    let d = A.with(|a| a.borrow().seqs[k as usize]);
    let step = subst_own(d.step, &mut HashMap::from([(seq_index(), p)]), Some(k - d.limb as u32));
    let zero = eq(i, b64(0));
    conj(implies(zero, eq(t, d.first)), implies(conj(not(zero), ule(i, d.end)), eq(t, step)))
}
pub fn arr_var() -> T {
    mk(N::ArrVar(next_var()))
}

pub fn mask(w: u8) -> u64 {
    if w >= 64 {
        u64::MAX
    } else {
        (1 << w) - 1
    }
}
pub fn bv(w: u8, v: u64) -> T {
    mk(N::Bv(w, v & mask(w)))
}
pub fn b64(v: u64) -> T {
    bv(64, v)
}
pub fn bool(b: bool) -> T {
    mk(N::Bool(b))
}
pub fn as_const(t: T) -> Option<u64> {
    if let N::Bv(_, v) = node(t) {
        Some(v)
    } else {
        None
    }
}
/// Is this true or false, and not a number?
pub fn is_truth(t: T) -> bool {
    match node(t) {
        N::Bool(_) | N::Not(_) | N::Conj(..) | N::Disj(..) | N::Eq(..) | N::Ult(..) | N::MulOk(..) | N::SmulOk(..) => true,
        _ => false,
    }
}
pub fn as_bool(t: T) -> Option<bool> {
    if let N::Bool(b) = node(t) {
        Some(b)
    } else {
        None
    }
}

/// Width of a bit-vector term. Panics on booleans and arrays, which is a checker bug.
pub fn width(t: T) -> u8 {
    match node(t) {
        N::Bv(w, _) | N::Var(w, _) | N::Zx(w, _) | N::Sx(w, _) => w,
        N::Add(a, _) | N::Sub(a, _) | N::Mul(a, _) | N::MulHigh(a, _) | N::Udiv(a, _) | N::Urem(a, _) => width(a),
        N::And(a, _) | N::Or(a, _) | N::Xor(a, _) | N::Lshr(a, _) | N::Ite(_, a, _) => width(a),
        N::Seq(..) | N::Elem(..) | N::Part(..) => 64,
        N::Ext(h, l, _) => h - l + 1,
        N::Cat(a, b) => width(a) + width(b),
        N::Sel(..) => 8,
        n => panic!("no width: {n:?}"),
    }
}
fn same(a: T, b: T) -> u8 {
    let w = width(a);
    assert_eq!(w, width(b), "width mismatch");
    w
}

pub fn add(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x.wrapping_add(y)),
        (Some(_), None) => add(b, a),
        (_, Some(0)) => a,
        _ if matches!(node(a), N::Sub(_, q) if q == b) => kids(node(a))[0],
        _ if matches!(node(b), N::Sub(_, q) if q == a) => kids(node(b))[0],
        (_, Some(y)) => match node(a) {
            N::Add(p, q) if as_const(q).is_some() => add(p, bv(w, as_const(q).unwrap().wrapping_add(y))),
            _ => mk(N::Add(a, b)),
        },
        _ => mk(N::Add(a, b)),
    }
}
pub fn sub(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x.wrapping_sub(y)),
        (_, Some(0)) => a,
        _ if a == b => bv(w, 0),
        // `n - 1 - (n - 1 - i)`, from a claim about a block that is turned round.
        _ if matches!(node(b), N::Sub(p, _) if p == a) => kids(node(b))[1],
        _ => mk(N::Sub(a, b)),
    }
}
pub fn mul(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x.wrapping_mul(y)),
        (Some(_), None) => mul(b, a),
        (_, Some(0)) => b,
        (_, Some(1)) => a,
        (_, Some(k)) => match node(a) {
            N::Add(p, c) if as_const(c).is_some() => add(mul(p, b), bv(w, as_const(c).unwrap().wrapping_mul(k))),
            _ => mk(N::Mul(a, b)),
        },
        _ => mk(N::Mul(a, b)),
    }
}
pub fn udiv(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x.checked_div(y).unwrap_or(mask(w))),
        _ => mk(N::Udiv(a, b)),
    }
}
pub fn urem(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x.checked_rem(y).unwrap_or(x)),
        _ => mk(N::Urem(a, b)),
    }
}
pub fn elem(a: T, i: T) -> T {
    mk(N::Elem(a, i))
}
pub fn mul_ok(a: T, b: T) -> T {
    assert_eq!(same(a, b), 64);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bool(x.checked_mul(y).is_some()),
        _ => mk(N::MulOk(a, b)),
    }
}
pub fn smul_ok(a: T, b: T) -> T {
    assert_eq!(same(a, b), 64);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bool((x as i64).checked_mul(y as i64).is_some()),
        _ => mk(N::SmulOk(a, b)),
    }
}
pub fn mul_high(a: T, b: T) -> T {
    assert_eq!(same(a, b), 64);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => b64((x as u128 * y as u128 >> 64) as u64),
        (Some(0 | 1), _) | (_, Some(0 | 1)) => b64(0),
        _ => mk(N::MulHigh(a, b)),
    }
}
pub fn or(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x | y),
        _ if a == b => a,
        _ => mk(N::Or(a, b)),
    }
}
pub fn and(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x & y),
        _ if a == b => a,
        // The place in a round, `32 * r + 5 & 31`.
        (_, Some(m)) | (Some(m), _) if known_below(if as_const(a).is_some() { b } else { a }, m) => {
            bv(w, low_bits(if as_const(a).is_some() { b } else { a }).1 & m)
        }
        _ => mk(N::And(a, b)),
    }
}
pub fn xor(a: T, b: T) -> T {
    let w = same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bv(w, x ^ y),
        _ if a == b => bv(w, 0),
        _ => mk(N::Xor(a, b)),
    }
}
pub fn eq(a: T, b: T) -> T {
    same(a, b);
    if a == b {
        return bool(true);
    }
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bool(x == y),
        (Some(_), None) => eq(b, a),
        (_, Some(0)) => match node(a) {
            N::Sub(p, q) => eq(p, q),
            _ => mk(N::Eq(a, b)),
        },
        _ => mk(N::Eq(a, b)),
    }
}
pub fn ult(a: T, b: T) -> T {
    same(a, b);
    match (as_const(a), as_const(b)) {
        (Some(x), Some(y)) => bool(x < y),
        (_, Some(0)) => bool(false),
        (Some(x), _) if x == mask(width(a)) => bool(false),
        _ if a == b => bool(false),
        _ => mk(N::Ult(a, b)),
    }
}
pub fn ule(a: T, b: T) -> T {
    not(ult(b, a))
}
pub fn not(a: T) -> T {
    match node(a) {
        N::Bool(b) => bool(!b),
        N::Not(x) => x,
        _ => mk(N::Not(a)),
    }
}
pub fn conj(a: T, b: T) -> T {
    match (as_bool(a), as_bool(b)) {
        (Some(false), _) | (_, Some(false)) => bool(false),
        (Some(true), _) => b,
        (_, Some(true)) => a,
        _ => mk(N::Conj(a, b)),
    }
}
pub fn disj(a: T, b: T) -> T {
    match (as_bool(a), as_bool(b)) {
        (Some(true), _) | (_, Some(true)) => bool(true),
        (Some(false), _) => b,
        (_, Some(false)) => a,
        _ => mk(N::Disj(a, b)),
    }
}
pub fn implies(a: T, b: T) -> T {
    disj(not(a), b)
}
pub fn all(v: &[T]) -> T {
    v.iter().fold(bool(true), |a, b| conj(a, *b))
}
pub fn ext(hi: u8, lo: u8, a: T) -> T {
    let w = width(a);
    assert!(lo <= hi && hi < w);
    if lo == 0 && hi == w - 1 {
        return a;
    }
    match node(a) {
        N::Bv(_, v) => bv(hi - lo + 1, v >> lo),
        N::Ext(_, l, x) => ext(hi + l, lo + l, x),
        N::Zx(_, x) if hi < width(x) => ext(hi, lo, x),
        N::Zx(_, x) if lo >= width(x) => bv(hi - lo + 1, 0),
        N::Cat(_, y) if hi < width(y) => ext(hi, lo, y),
        N::Cat(x, y) if lo >= width(y) => ext(hi - width(y), lo - width(y), x),
        _ => mk(N::Ext(hi, lo, a)),
    }
}
pub fn cat(a: T, b: T) -> T {
    let (wa, wb) = (width(a), width(b));
    assert!(wa + wb <= 64);
    match (node(a), node(b)) {
        (N::Bv(_, x), N::Bv(_, y)) => bv(wa + wb, x << wb | y),
        (N::Bv(_, 0), _) => zx(wa + wb, b),
        (N::Ext(h, m, x), N::Ext(n, l, y)) if x == y && m == n + 1 => ext(h, l, x),
        // `(p + c) * 2^k` is `p * 2^k + c * 2^k`: one spelling for the place of element `i + 72`.
        (N::Ext(h, 0, x), N::Bv(_, 0)) if h + 1 + wb == 64 => match base_plus(x) {
            (Some(p), c) if c != 0 => add(cat(ext(h, 0, p), b), b64(c << wb)),
            _ => mk(N::Cat(a, b)),
        },
        _ => mk(N::Cat(a, b)),
    }
}
pub fn zx(w: u8, a: T) -> T {
    let from = width(a);
    assert!(w >= from);
    match node(a) {
        _ if w == from => a,
        N::Bv(_, v) => bv(w, v),
        N::Zx(_, x) => zx(w, x),
        _ => mk(N::Zx(w, a)),
    }
}
pub fn sx(w: u8, a: T) -> T {
    let from = width(a);
    assert!(w >= from);
    match node(a) {
        _ if w == from => a,
        N::Bv(_, v) => bv(w, ((v << (64 - from)) as i64 >> (64 - from)) as u64),
        _ => mk(N::Sx(w, a)),
    }
}
pub fn ite(c: T, a: T, b: T) -> T {
    same(a, b);
    match as_bool(c) {
        Some(true) => a,
        Some(false) => b,
        None if a == b => a,
        None => mk(N::Ite(c, a, b)),
    }
}
/// a * 2^k and a / 2^k for 64-bit a.
pub fn shl(a: T, k: u8) -> T {
    if k == 0 {
        a
    } else {
        cat(ext(63 - k, 0, a), bv(k, 0))
    }
}
pub fn shr(a: T, k: u8) -> T {
    if k == 0 {
        a
    } else {
        zx(64, ext(63, k, a))
    }
}
/// a / 2^b for 64-bit values. Moving by 64 or more gives 0.
pub fn lshr(a: T, b: T) -> T {
    assert_eq!(same(a, b), 64);
    match as_const(b) {
        Some(k @ 0..=63) => shr(a, k as u8),
        Some(_) => b64(0),
        None => mk(N::Lshr(a, b)),
    }
}
/// Is there a `Splice` or a `Fill` under these stores? The solver knows neither.
fn spliced(m: T) -> bool {
    match node(m) {
        N::Splice(..) | N::Fill(_) => true,
        N::Store(a, ..) => spliced(a),
        _ => false,
    }
}
pub fn sel(m: T, i: T) -> T {
    match node(m) {
        N::Store(_, j, v) if i == j => v,
        N::Store(a, j, _) if apart(i, j) => sel(a, i),
        N::Store(a, j, v) if spliced(a) => ite(eq(i, j), v, sel(a, i)),
        N::Moved(a, k) => sel(a, add(i, k)),
        N::Fill(v) => v,
        N::Splice(old, lo, len, new) => ite(ult(sub(i, lo), len), sel(new, i), sel(old, i)),
        _ => mk(N::Sel(m, i)),
    }
}
/// A term as another one plus a constant. Less a constant counts too, so `x - 16 + 1` is `x` plus 2^64 - 15.
pub fn base_plus(t: T) -> (Option<T>, u64) {
    let (a, k) = match node(t) {
        N::Bv(_, v) => return (None, v),
        N::Add(a, k) if as_const(k).is_some() => (a, as_const(k).unwrap()),
        N::Sub(a, k) if width(t) == 64 && as_const(k).is_some() => (a, as_const(k).unwrap().wrapping_neg()),
        _ => return (Some(t), 0),
    };
    let (base, more) = base_plus(a);
    (base, more.wrapping_add(k) & mask(width(t)))
}
/// How many of the lowest bits are known, and what they are. The byte offset of an element of
/// 8 bytes, plus a constant, has three.
pub fn low_bits(t: T) -> (u8, u64) {
    let (n, v) = match node(t) {
        N::Bv(w, v) => (w, v),
        N::Cat(high, low) => match (low_bits(high), low_bits(low)) {
            ((n, v), (k, z)) if k == width(low) => (k + n, v << k | z),
            (_, low) => low,
        },
        N::Add(a, b) | N::Sub(a, b) => {
            let ((n, v), (k, z)) = (low_bits(a), low_bits(b));
            let plus = matches!(node(t), N::Add(..));
            (n.min(k), if plus { v.wrapping_add(z) } else { v.wrapping_sub(z) })
        }
        N::Mul(a, k) if as_const(k).is_some_and(|k| k != 0) => {
            let (k, (n, v)) = (as_const(k).unwrap(), low_bits(a));
            ((n + k.trailing_zeros() as u8).min(width(t)), v.wrapping_mul(k))
        }
        _ => (0, 0),
    };
    (n, if n == 0 { 0 } else { v & mask(n) })
}
/// Are all bits of `t` known that are set in `m`?
fn known_below(t: T, m: u64) -> bool {
    let (n, _) = low_bits(t);
    n > 0 && m & !mask(n) == 0
}
/// Never equal: the same term plus two different constants, or known low bits that differ.
fn apart(i: T, j: T) -> bool {
    let (a, b) = (base_plus(i), base_plus(j));
    if a.0 == b.0 {
        return a.1 != b.1;
    }
    let ((n, v), (k, z)) = (low_bits(i), low_bits(j));
    let both = n.min(k);
    both > 0 && (v ^ z) & mask(both) != 0
}
/// `old` with the `len` bytes from `lo` taken from `new`.
pub fn splice(old: T, lo: T, len: T, new: T) -> T {
    assert!(width(lo) == 64 && width(len) == 64);
    mk(N::Splice(old, lo, len, new))
}
pub fn moved(m: T, k: T) -> T {
    assert!(width(k) == 64);
    if as_const(k) == Some(0) {
        m
    } else {
        mk(N::Moved(m, k))
    }
}
pub fn filled(v: T) -> T {
    assert!(width(v) == 8);
    mk(N::Fill(v))
}
pub fn store(m: T, i: T, v: T) -> T {
    assert!(width(i) == 64 && width(v) == 8);
    mk(N::Store(m, i, v))
}
/// Little-endian load and store of `n` bytes.
pub fn load(m: T, off: T, n: u8) -> T {
    (1..n).fold(sel(m, off), |lo, k| cat(sel(m, add(off, b64(k as u64))), lo))
}
pub fn store_n(m: T, off: T, v: T) -> T {
    (0..width(v) / 8).fold(m, |m, k| store(m, add(off, b64(k as u64)), ext(8 * k + 7, 8 * k, v)))
}

pub fn kids(n: N) -> Vec<T> {
    match n {
        N::Bool(_) | N::Bv(..) | N::Var(..) | N::ArrVar(_) | N::Zero => vec![],
        N::Mod(_, _, a) | N::Part(_, a) => vec![a],
        N::Long(a, b) | N::Plus(a, b) | N::Times(a, b) => vec![a, b],
        N::Not(a) | N::Ext(_, _, a) | N::Zx(_, a) | N::Sx(_, a) => vec![a],
        N::Store(a, b, c) | N::Ite(a, b, c) => vec![a, b, c],
        N::Splice(a, b, c, d) => vec![a, b, c, d],
        N::Or(a, b) | N::MulHigh(a, b) | N::SmulOk(a, b) | N::Udiv(a, b) | N::Urem(a, b) => vec![a, b],
        N::Add(a, b) | N::Sub(a, b) | N::Mul(a, b) | N::And(a, b) | N::Xor(a, b) => vec![a, b],
        N::MulOk(a, b) | N::Eq(a, b) | N::Ult(a, b) | N::Conj(a, b) => vec![a, b],
        N::Disj(a, b) | N::Cat(a, b) | N::Sel(a, b) | N::Lshr(a, b) => vec![a, b],
        N::Moved(a, b) => vec![a, b],
        N::Seq(_, i) | N::Fill(i) | N::Elem(_, i) => vec![i],
    }
}

// ---- numbers of any size ----

/// How many parts of 64 bits a number below 2^k has.
pub fn parts_for(k: u16) -> usize {
    k.div_ceil(64) as usize
}
fn long_and(low: T, rest: T) -> T {
    assert_eq!(width(low), 64);
    if as_const(low) == Some(0) && node(rest) == N::Zero {
        return rest;
    }
    // All parts of a remainder together are that remainder.
    if let N::Part(0, m) = node(low) {
        let N::Mod(k, ..) = node(m) else { unreachable!() };
        let (mut at, mut n) = (rest, 1);
        while let N::Long(x, more) = node(at) {
            if n > 255 || node(x) != N::Part(n as u8, m) {
                break;
            }
            (at, n) = (more, n + 1);
        }
        if node(at) == N::Zero && n == parts_for(k) {
            return m;
        }
    }
    mk(N::Long(low, rest))
}
/// The number with these parts of 64 bits, the lowest first.
pub fn long(parts: &[T]) -> T {
    parts.iter().rev().fold(mk(N::Zero), |rest, low| long_and(*low, rest))
}
pub fn plus(a: T, b: T) -> T {
    match (node(a), node(b)) {
        (N::Zero, _) => b,
        (_, N::Zero) => a,
        _ => mk(N::Plus(a, b)),
    }
}
pub fn times(a: T, b: T) -> T {
    match (node(a), node(b)) {
        (N::Zero, _) | (_, N::Zero) => mk(N::Zero),
        _ => mk(N::Times(a, b)),
    }
}
/// The remainder of a by 2^k - c. In a sum or a product, a number and its remainder count the same.
pub fn modulo(k: u16, c: u64, a: T) -> T {
    fn go(k: u16, c: u64, t: T) -> T {
        match node(t) {
            N::Mod(k2, c2, x) if (k, c) == (k2, c2) => x,
            N::Plus(a, b) => plus(go(k, c, a), go(k, c, b)),
            N::Times(a, b) => times(go(k, c, a), go(k, c, b)),
            _ => t,
        }
    }
    let a = go(k, c, a);
    mk(N::Mod(k, c, a))
}
/// Part `j` of a remainder.
pub fn part(j: u8, m: T) -> T {
    let N::Mod(k, _, a) = node(m) else { panic!("not a remainder") };
    if j as usize >= parts_for(k) || node(a) == N::Zero {
        return b64(0);
    }
    mk(N::Part(j, m))
}

/// Replace variables, rebuilding through the constructors.
pub fn subst(t: T, memo: &mut HashMap<T, T>) -> T {
    subst_own(t, memo, None)
}
/// The same, and an element of the sequence itself becomes one of the sequence whose lowest parts are number `own`.
fn subst_own(t: T, memo: &mut HashMap<T, T>, own: Option<u32>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    let n = node(t);
    let k: Vec<T> = kids(n).into_iter().map(|x| subst_own(x, memo, own)).collect();
    let r = match n {
        N::Seq(s, _) => match (own_part(s), own) {
            (Some(j), Some(own)) => element(own + j, k[0]),
            _ => element(s, k[0]),
        },
        _ => rebuilt(t, &k),
    };
    memo.insert(t, r);
    r
}
/// The same term with other parts.
pub fn rebuilt(t: T, k: &[T]) -> T {
    match node(t) {
        N::Bool(_) | N::Bv(..) | N::Var(..) | N::ArrVar(_) | N::Zero => t,
        N::Long(..) => long_and(k[0], k[1]),
        N::Plus(..) => plus(k[0], k[1]),
        N::Times(..) => times(k[0], k[1]),
        N::Mod(n, c, _) => modulo(n, c, k[0]),
        N::Part(j, _) => part(j, k[0]),
        N::Add(..) => add(k[0], k[1]),
        N::Sub(..) => sub(k[0], k[1]),
        N::Mul(..) => mul(k[0], k[1]),
        N::Udiv(..) => udiv(k[0], k[1]),
        N::Urem(..) => urem(k[0], k[1]),
        N::And(..) => and(k[0], k[1]),
        N::Or(..) => or(k[0], k[1]),
        N::Xor(..) => xor(k[0], k[1]),
        N::Lshr(..) => lshr(k[0], k[1]),
        N::Seq(d, _) => element(d, k[0]),
        N::Elem(a, _) => elem(a, k[0]),
        N::MulHigh(..) => mul_high(k[0], k[1]),
        N::MulOk(..) => mul_ok(k[0], k[1]),
        N::SmulOk(..) => smul_ok(k[0], k[1]),
        N::Eq(..) => eq(k[0], k[1]),
        N::Ult(..) => ult(k[0], k[1]),
        N::Not(_) => not(k[0]),
        N::Conj(..) => conj(k[0], k[1]),
        N::Disj(..) => disj(k[0], k[1]),
        N::Ext(h, l, _) => ext(h, l, k[0]),
        N::Cat(..) => cat(k[0], k[1]),
        N::Zx(w, _) => zx(w, k[0]),
        N::Sx(w, _) => sx(w, k[0]),
        N::Ite(..) => ite(k[0], k[1], k[2]),
        N::Store(..) => store(k[0], k[1], k[2]),
        N::Splice(..) => splice(k[0], k[1], k[2], k[3]),
        N::Moved(..) => moved(k[0], k[1]),
        N::Fill(_) => filled(k[0]),
        N::Sel(..) => sel(k[0], k[1]),
    }
}
/// The same value, worked out with as few bits as it needs: `(x & 0xffffffff) + (y & 0xffffffff) & 0xffffffff` in a
/// contract becomes the 32-bit sum that `add` makes, and `(x & 0xffffffff) * 0x100000001 >> 25` the parts that `rol` moves.
pub fn narrow(t: T, memo: &mut HashMap<T, T>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    let k: Vec<T> = kids(node(t)).into_iter().map(|x| narrow(x, memo)).collect();
    let r = match (node(t), k.iter().find_map(|k| as_const(*k))) {
        (N::And(..), Some(m)) if m & m.wrapping_add(1) == 0 && m != 0 => {
            let x = if as_const(k[0]).is_some() { k[1] } else { k[0] };
            zx(width(t), lowest(m.count_ones() as u8, x, &mut HashMap::new()))
        }
        (N::Mul(..), Some(0x1_0000_0001)) if width(t) == 64 => {
            let x = if as_const(k[0]).is_some() { k[1] } else { k[0] };
            match node(x) {
                N::Zx(_, x) if width(x) <= 32 => cat(zx(32, x), zx(32, x)),
                _ => rebuilt(t, &k),
            }
        }
        _ => rebuilt(t, &k),
    };
    memo.insert(t, r);
    r
}
/// The lowest `n` bits. Those of a sum, a difference or a product need no higher bits of its parts.
fn lowest(n: u8, t: T, memo: &mut HashMap<T, T>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    let r = match node(t) {
        _ if width(t) == n => t,
        N::Add(..) | N::Sub(..) | N::Mul(..) | N::And(..) | N::Or(..) | N::Xor(..) => {
            let k: Vec<T> = kids(node(t)).into_iter().map(|x| lowest(n, x, memo)).collect();
            rebuilt(t, &k)
        }
        N::Ite(c, a, b) => ite(c, lowest(n, a, memo), lowest(n, b, memo)),
        _ => ext(n - 1, 0, t),
    };
    memo.insert(t, r);
    r
}

/// Does the term depend on memory contents? An element of a sequence counts as if it does.
pub fn reads_memory(t: T) -> bool {
    fn go(t: T, seen: &mut std::collections::HashSet<T>) -> bool {
        seen.insert(t) && (matches!(node(t), N::Sel(..) | N::Seq(..)) || kids(node(t)).into_iter().any(|k| go(k, seen)))
    }
    go(t, &mut Default::default())
}
