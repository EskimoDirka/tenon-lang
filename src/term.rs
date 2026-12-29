//! Solver terms: hash-consed, so equal structure means equal id.
//!
//! TRUSTED. The constructors fold constants and apply a few rewrites. Tests
//! compare each one with Z3 and with evaluation on random constants.
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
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
    /// Memory whose byte `i` is byte `i + k` of another. Only inside `Splice`, as is `Fill`.
    Moved(T, T),
    /// Memory with the same byte everywhere.
    Fill(T),
    Sel(T, T),
}

#[derive(Default)]
struct Arena {
    nodes: Vec<N>,
    ids: HashMap<N, T>,
    vars: u32,
    seqs: Vec<SeqDef>,
    /// What stands for the index and the element before in every `SeqDef::step`.
    holes: Option<(T, T)>,
}
/// `s[0] == first`, and `s[k + 1] == step` for every `k < end`, where `step` speaks of `k` and `s[k]`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SeqDef {
    pub first: T,
    pub step: T,
    pub end: T,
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
/// The terms for the index and for the element before it, in the step of any sequence.
pub fn seq_holes() -> (T, T) {
    if let Some(h) = A.with(|a| a.borrow().holes) {
        return h;
    }
    let h = (var(64), var(64));
    A.with(|a| a.borrow_mut().holes = Some(h));
    h
}
/// Equal definitions are one sequence, so what is known of one is known of the other.
pub fn seq(d: SeqDef, i: T) -> T {
    assert!([d.first, d.step, d.end, i].iter().all(|t| width(*t) == 64));
    let k = A.with(|a| {
        let seqs = &mut a.borrow_mut().seqs;
        seqs.iter().position(|x| *x == d).unwrap_or_else(|| {
            seqs.push(d);
            seqs.len() - 1
        })
    });
    mk(N::Seq(k as u32, i))
}
/// What the definition says about one element, for `Seq` terms.
pub fn unfold(t: T) -> T {
    let N::Seq(k, i) = node(t) else { panic!("not an element of a sequence") };
    let d = A.with(|a| a.borrow().seqs[k as usize]);
    let (index, before) = seq_holes();
    let p = add(i, b64(u64::MAX));
    let step = subst(d.step, &mut HashMap::from([(index, p), (before, mk(N::Seq(k, p)))]));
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
        N::Seq(..) | N::Elem(..) => 64,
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
/// Is there a `Splice` under these stores?
fn spliced(m: T) -> bool {
    match node(m) {
        N::Splice(..) => true,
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
        _ => (0, 0),
    };
    (n, if n == 0 { 0 } else { v & mask(n) })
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
        N::Bool(_) | N::Bv(..) | N::Var(..) | N::ArrVar(_) => vec![],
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

/// Replace variables, rebuilding through the constructors.
pub fn subst(t: T, memo: &mut HashMap<T, T>) -> T {
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    let n = node(t);
    let k: Vec<T> = kids(n).into_iter().map(|x| subst(x, memo)).collect();
    let r = match n {
        N::Bool(_) | N::Bv(..) | N::Var(..) | N::ArrVar(_) => t,
        N::Add(..) => add(k[0], k[1]),
        N::Sub(..) => sub(k[0], k[1]),
        N::Mul(..) => mul(k[0], k[1]),
        N::Udiv(..) => udiv(k[0], k[1]),
        N::Urem(..) => urem(k[0], k[1]),
        N::And(..) => and(k[0], k[1]),
        N::Or(..) => or(k[0], k[1]),
        N::Xor(..) => xor(k[0], k[1]),
        N::Lshr(..) => lshr(k[0], k[1]),
        N::Seq(d, _) => mk(N::Seq(d, k[0])),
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
