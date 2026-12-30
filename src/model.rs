//! The instruction model: what each instruction computes.
//!
//! TRUSTED. The checker applies it to symbolic terms and the interpreter
//! applies it to constants, so tests/hardware.rs exercises this same code
//! against the CPU.
use crate::syntax::Lanes;
use crate::term::*;

pub const REGS: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];
/// Registers are numbered: 0 to 15 as in `REGS`, then `xmm0` to `xmm15`.
pub const ALL_REGS: usize = 32;
pub const XMM0: u8 = 16;
/// The width of a ymm register, which is 256 bits, where a width is a `u8`: 256 does not fit.
pub const YMM: u8 = 255;
pub const RAX: u8 = 0;
pub const RCX: u8 = 1;
pub const RDX: u8 = 2;
pub const RSP: u8 = 4;
pub const RSI: u8 = 6;
pub const RDI: u8 = 7;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Mov,
    Movzx,
    /// The source is an address that is computed and not read.
    Lea,
    /// `Bswap`, `Neg` and `Not` have one operand, held as both source and destination.
    Bswap,
    Neg,
    Not,
    Add,
    Sub,
    Cmp,
    Adc,
    Sbb,
    And,
    Or,
    Xor,
    Test,
    Imul,
    /// The place of the lowest bit that is 1. There must be one.
    Bsf,
    /// The destination is rax; rdx gets the high half.
    Mul,
    /// rdx must hold 0. rax is divided by the source; rdx gets the remainder.
    Div,
    Shl,
    Shr,
    Sar,
    Rol,
    Ror,
    Cmov(Cond),
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cond {
    E,
    Ne,
    B,
    Ae,
    Be,
    A,
    L,
    Ge,
    Le,
    G,
}

/// Bits of a set of flags.
pub const CF: u8 = 1;
pub const ZF: u8 = 2;
pub const SF: u8 = 4;
pub const OF: u8 = 8;
pub const ALL_FLAGS: u8 = 15;

/// `None` is a flag whose value is not known.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Flags {
    pub cf: Option<T>,
    pub zf: Option<T>,
    pub sf: Option<T>,
    pub of: Option<T>,
}
impl Flags {
    pub fn known(&self) -> u8 {
        let bit = |f: Option<T>, b| if f.is_some() { b } else { 0 };
        bit(self.cf, CF) | bit(self.zf, ZF) | bit(self.sf, SF) | bit(self.of, OF)
    }
}

impl Op {
    pub fn sets_flags(self) -> bool {
        !matches!(self, Op::Mov | Op::Movzx | Op::Lea | Op::Bswap | Op::Not | Op::Cmov(_))
    }
    pub fn writes_dst(self) -> bool {
        !matches!(self, Op::Cmp | Op::Test)
    }
    pub fn reads_dst(self) -> bool {
        !matches!(self, Op::Mov | Op::Movzx | Op::Lea | Op::Bswap | Op::Neg | Op::Not | Op::Bsf)
    }
    pub fn unary(self) -> bool {
        matches!(self, Op::Bswap | Op::Neg | Op::Not)
    }
    pub fn shifts(self) -> bool {
        matches!(self, Op::Shl | Op::Shr | Op::Sar | Op::Rol | Op::Ror)
    }
    /// The flags it needs to be known.
    pub fn reads_flags(self) -> u8 {
        match self {
            Op::Adc | Op::Sbb => CF,
            Op::Cmov(c) => c.reads(),
            _ => 0,
        }
    }
    /// Which flags are known afterwards. `tests/hardware.rs` compares this with `exec`.
    pub fn flags_after(self, before: u8) -> u8 {
        match self {
            _ if !self.sets_flags() => before,
            Op::Shl | Op::Shr | Op::Sar => CF | ZF | SF,
            Op::Rol | Op::Ror => CF | before & (ZF | SF),
            Op::Imul | Op::Mul => CF | OF,
            Op::Bsf | Op::Div => 0,
            _ => ALL_FLAGS,
        }
    }
}
impl Cond {
    pub fn reads(self) -> u8 {
        match self {
            Cond::E | Cond::Ne => ZF,
            Cond::B | Cond::Ae => CF,
            Cond::Be | Cond::A => CF | ZF,
            Cond::L | Cond::Ge => SF | OF,
            Cond::Le | Cond::G => ZF | SF | OF,
        }
    }
    /// Conditions that are easily written by mistake for this one: the next
    /// boundary, the opposite, and the same test with the other signedness.
    pub fn near(self) -> &'static [Cond] {
        use Cond::*;
        match self {
            E => &[Ne, Be],
            Ne => &[E, A],
            B => &[Be, Ae, L],
            Ae => &[A, B, Ge],
            Be => &[B, A, Le],
            A => &[Ae, Be, G],
            L => &[Le, Ge, B],
            Ge => &[G, L, Ae],
            Le => &[L, G, Be],
            G => &[Ge, Le, A],
        }
    }
    /// The low four bits of the opcodes that test this condition.
    pub fn code(self) -> u8 {
        match self {
            Cond::B => 2,
            Cond::Ae => 3,
            Cond::E => 4,
            Cond::Ne => 5,
            Cond::Be => 6,
            Cond::A => 7,
            Cond::L => 12,
            Cond::Ge => 13,
            Cond::Le => 14,
            Cond::G => 15,
        }
    }
}

pub struct Out {
    pub val: Option<T>,
    /// The high half of `mul` or the remainder of `div`, for rdx.
    pub high: Option<T>,
    pub flags: Flags,
}

/// The carry of r = a + b + 0 or 1, from the top bits: both numbers have theirs set, or one
/// has and it is gone in r. Solvers handle this better than comparing r with a.
fn top_carry(a: T, b: T, r: T) -> T {
    let w = width(a);
    eq(ext(w - 1, w - 1, or(and(a, b), and(or(a, b), xor(r, bv(w, mask(w)))))), bv(1, 1))
}

/// `a` is the destination operand's old value, `b` the source, both at operand
/// width; for `movzx`, `b` is already widened, and for `lea` it is the address.
pub fn exec(op: Op, a: Option<T>, b: T, before: &Flags) -> Out {
    let w = width(b);
    let zero = bv(w, 0);
    let bit = |i: u8, x: T| eq(ext(i, i, x), bv(1, 1));
    let neg = |x: T| bit(w - 1, x);
    let known = |cf, r, of| Flags { cf: Some(cf), zf: Some(eq(r, zero)), sf: Some(neg(r)), of: Some(of) };
    let logic = |r| known(bool(false), r, bool(false));
    let out = |r, flags| Out { val: Some(r), high: None, flags };
    let old = || a.expect("operand");
    let carry = || before.cf.expect("flow analysis let an unknown flag be read");
    let carry_num = || ite(carry(), bv(w, 1), zero);
    let of_add = |a, r| neg(and(xor(a, r), xor(b, r)));
    let of_sub = |a, r| neg(and(xor(a, b), xor(a, r)));
    match op {
        Op::Mov | Op::Movzx | Op::Lea => out(b, *before),
        Op::Bswap => {
            let bytes = (1..w / 8).fold(ext(7, 0, b), |hi, k| cat(hi, ext(8 * k + 7, 8 * k, b)));
            out(bytes, *before)
        }
        Op::Not => out(xor(b, bv(w, u64::MAX)), *before),
        Op::Neg => {
            let r = sub(zero, b);
            out(r, known(not(eq(b, zero)), r, eq(b, bv(w, 1 << (w - 1)))))
        }
        Op::Add => {
            let r = add(old(), b);
            out(r, known(ult(r, old()), r, of_add(old(), r)))
        }
        Op::Adc => {
            let a = old();
            let r = add(add(a, b), carry_num());
            out(r, known(top_carry(a, b, r), r, of_add(a, r)))
        }
        Op::Sub | Op::Cmp => {
            let r = sub(old(), b);
            let flags = known(ult(old(), b), r, of_sub(old(), r));
            Out { val: (op == Op::Sub).then_some(r), high: None, flags }
        }
        Op::Sbb => {
            let a = old();
            let r = sub(sub(a, b), carry_num());
            out(r, known(disj(ult(a, b), conj(carry(), eq(a, b))), r, of_sub(a, r)))
        }
        Op::And => out(and(old(), b), logic(and(old(), b))),
        Op::Or => out(or(old(), b), logic(or(old(), b))),
        Op::Xor => out(xor(old(), b), logic(xor(old(), b))),
        Op::Test => Out { val: None, high: None, flags: logic(and(old(), b)) },
        Op::Imul => {
            let lost = Some(not(smul_ok(old(), b)));
            out(mul(old(), b), Flags { cf: lost, of: lost, zf: None, sf: None })
        }
        Op::Mul => {
            let lost = Some(not(mul_ok(old(), b)));
            let flags = Flags { cf: lost, of: lost, zf: None, sf: None };
            Out { val: Some(mul(old(), b)), high: Some(mul_high(old(), b)), flags }
        }
        // The caller makes sure that rdx is 0 and the divisor is not.
        Op::Div => Out { val: Some(udiv(old(), b)), high: Some(urem(old(), b)), flags: Flags::default() },
        Op::Bsf => {
            let first = (0..w).rev().fold(zero, |r, k| ite(bit(k, b), bv(w, k as u64), r));
            out(first, Flags::default())
        }
        Op::Shl | Op::Shr | Op::Sar | Op::Rol | Op::Ror => {
            let a = old();
            let k = as_const(b).expect("shift counts are constants") as u8;
            assert!(0 < k && k < w);
            let (r, cf) = match op {
                Op::Shl => (cat(ext(w - 1 - k, 0, a), bv(k, 0)), bit(w - k, a)),
                Op::Shr => (zx(w, ext(w - 1, k, a)), bit(k - 1, a)),
                Op::Sar => (sx(w, ext(w - 1, k, a)), bit(k - 1, a)),
                Op::Rol => (cat(ext(w - 1 - k, 0, a), ext(w - 1, w - k, a)), bit(w - k, a)),
                _ => (cat(ext(k - 1, 0, a), ext(w - 1, k, a)), bit(k - 1, a)),
            };
            let rotates = matches!(op, Op::Rol | Op::Ror);
            let (zf, sf) = if rotates { (before.zf, before.sf) } else { (Some(eq(r, zero)), Some(neg(r))) };
            out(r, Flags { cf: Some(cf), zf, sf, of: None })
        }
        Op::Cmov(c) => out(ite(taken(c, before), b, old()), *before),
    }
}

pub fn taken(c: Cond, f: &Flags) -> T {
    let get = |x: Option<T>| x.expect("flow analysis let an unknown flag be read");
    let differ = |a: T, b: T| disj(conj(a, not(b)), conj(not(a), b));
    match c {
        Cond::E => get(f.zf),
        Cond::B => get(f.cf),
        Cond::Be => disj(get(f.cf), get(f.zf)),
        Cond::L => differ(get(f.sf), get(f.of)),
        Cond::Le => disj(get(f.zf), differ(get(f.sf), get(f.of))),
        Cond::Ne => not(taken(Cond::E, f)),
        Cond::Ae => not(taken(Cond::B, f)),
        Cond::A => not(taken(Cond::Be, f)),
        Cond::Ge => not(taken(Cond::L, f)),
        Cond::G => not(taken(Cond::Le, f)),
    }
}

/// Says that `r` is what `bsf` makes of `b`, which is not 0: bit `r` is 1 and all below it are 0.
/// The same as in `exec`, but the solver finds these small claims much easier.
pub fn is_first_bit(r: T, b: T) -> Vec<T> {
    let w = width(b);
    let bit = |k: u8| eq(ext(k, k, b), bv(1, 1));
    let at = |k: u8| bv(w, k as u64);
    let mut all = vec![ult(r, bv(w, w as u64))];
    for k in 0..w {
        all.push(disj(not(eq(r, at(k))), bit(k)));
        all.push(disj(not(ult(at(k), r)), not(bit(k))));
    }
    all
}

/// The bytes of a vector register, the lowest first.
pub type Bytes = [T; 16];

/// `movq xmm, r64`: the upper half becomes 0.
pub fn movq(v: T) -> Bytes {
    std::array::from_fn(|k| if k < 8 { ext(8 * k as u8 + 7, 8 * k as u8, v) } else { bv(8, 0) })
}
/// `punpcklqdq`: the lower half of `a`, then the lower half of `b`.
pub fn punpcklqdq(a: Bytes, b: Bytes) -> Bytes {
    std::array::from_fn(|k| if k < 8 { a[k] } else { b[k - 8] })
}
/// `pcmpeqb`: 255 where the bytes are equal, else 0.
pub fn pcmpeqb(a: Bytes, b: Bytes) -> Bytes {
    std::array::from_fn(|k| ite(eq(a[k], b[k]), bv(8, 255), bv(8, 0)))
}
/// `pmovmskb`: bit `k` is the top bit of byte `k`.
pub fn pmovmskb(a: Bytes) -> T {
    let top = |k: usize| ext(7, 7, a[k]);
    zx(32, (1..16).fold(top(0), |low, k| cat(top(k), low)))
}

/// The bytes of a ymm register, the lowest first. The first 16 are the xmm register.
pub type Wide = [T; 32];

/// `vpbroadcastb`: the lowest byte, 32 times.
pub fn vpbroadcastb(a: Bytes) -> Wide {
    [a[0]; 32]
}
/// `vpcmpeqb`, `vpor` or `vpand`, byte by byte.
pub fn vlanes(op: Lanes, a: Wide, b: Wide) -> Wide {
    std::array::from_fn(|k| match op {
        Lanes::Eq => ite(eq(a[k], b[k]), bv(8, 255), bv(8, 0)),
        Lanes::Or => or(a[k], b[k]),
        Lanes::And => and(a[k], b[k]),
    })
}
/// `vpmovmskb`: bit `k` is the top bit of byte `k`.
pub fn vpmovmskb(a: Wide) -> T {
    let top = |k: usize| ext(7, 7, a[k]);
    (1..32).fold(top(0), |low, k| cat(top(k), low))
}
/// `vzeroupper` for one register: the upper half becomes 0, which nothing reads after it.
pub fn lower(a: Wide) -> Bytes {
    std::array::from_fn(|k| a[k])
}

/// New 64-bit register value after writing `v` to its low bits.
pub fn write_reg(old: T, v: T) -> T {
    match width(v) {
        64 => v,
        32 => zx(64, v),
        w => cat(ext(63, w, old), v),
    }
}

/// No region has more bytes than this. x86-64 has at most 57 address bits, and the
/// two halves of its address space do not touch, so mapped memory without a gap is
/// never longer.
pub const MAX_REGION: u64 = 1 << 56;

/// Offset added to the base register's own offset.
pub fn address(base_off: T, index: Option<(T, u8)>, disp: u32) -> T {
    let o = match index {
        Some((i, scale)) => add(base_off, shl(i, scale.trailing_zeros() as u8)),
        None => base_off,
    };
    add(o, b64(disp as u64))
}

/// The bounds rule: `size` bytes at `off` lie inside a region of `bytes`.
pub fn in_bounds(off: T, size: u8, bytes: T) -> T {
    let s = b64(size as u64);
    conj(ule(s, bytes), ule(off, sub(bytes, s)))
}
/// The same rule for a range whose length is not a constant. An empty range lies anywhere.
pub fn range_fits(off: T, len: T, bytes: T) -> T {
    disj(eq(len, b64(0)), conj(ule(off, bytes), ule(len, sub(bytes, off))))
}
/// Two ranges that each fit in one region have no byte in common.
pub fn apart(a: (T, T), b: (T, T)) -> T {
    let empty = |r: (T, T)| eq(r.1, b64(0));
    let before = |x: (T, T), y: (T, T)| ule(add(x.0, x.1), y.0);
    disj(disj(empty(a), empty(b)), disj(before(a, b), before(b, a)))
}
