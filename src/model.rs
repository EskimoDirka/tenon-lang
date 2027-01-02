//! The instruction model: what each instruction computes.
//!
//! TRUSTED. The checker applies it to symbolic terms and the interpreter
//! applies it to constants, so tests/hardware.rs exercises this same code
//! against the CPU.
use crate::syntax::{Four, Lanes, Words};
use crate::term::*;

pub const REGS: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];
/// Registers are numbered: 0 to 15 as in `REGS`, then `xmm0` to `xmm15`, then the device logs,
/// then `ghost0` to `ghost7`.
pub const ALL_REGS: usize = 56;
/// The first device log. These are no registers of the CPU and no instruction can name one. Each stands for the bytes
/// that went through one port in one direction, and holds a pointer to the place of the next one.
/// The ports are those of the first serial port of a PC, and no others: two logs for each, read and then write.
pub const LOGS: u8 = 32;
/// The first of the ghost registers `ghost0` to `ghost7`. They are no registers of the CPU either, and no instruction can name one.
/// Each holds the start of a region that only contract lines and `ghost` lines can see.
pub const GHOSTS: u8 = 48;
pub fn is_log(r: u8) -> bool {
    (LOGS..GHOSTS).contains(&r)
}
pub const PORTS: std::ops::Range<u16> = 0x3f8..0x400;
/// The log of this port and direction, if a block may use the port at all.
pub fn log_of(port: u64, write: bool) -> Option<u8> {
    let k = PORTS.map(u64::from).position(|p| p == port)?;
    Some(LOGS + 2 * k as u8 + write as u8)
}
/// The port of a log, and whether it holds what was written.
pub fn port_of(log: u8) -> (u16, bool) {
    (PORTS.start + (log - LOGS) as u16 / 2, (log - LOGS) % 2 == 1)
}
/// Only 0 may go through this log. Port 0x3f9 switches the interrupts of the serial port on, and those are not allowed.
/// While the speed is set it takes the upper half of the divisor, which is 0 from 450 baud on.
pub fn only_zero(log: u8) -> bool {
    is_log(log) && port_of(log) == (0x3f9, true)
}
pub const NO_INTERRUPTS: &str = "only 0 may be written to port 0x3f9, since anything else can switch on interrupts, which are not allowed";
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

/// The 32-bit number `k`.
fn number(a: &Bytes, k: usize) -> T {
    a[4 * k..][..4].iter().copied().reduce(|low, x| cat(x, low)).unwrap()
}
fn of_numbers(w: [T; 4]) -> Bytes {
    std::array::from_fn(|k| ext(8 * (k % 4) as u8 + 7, 8 * (k % 4) as u8, w[k / 4]))
}
/// What `cpu sha` allows with two xmm registers. `zero` is xmm0, which only the rounds read.
pub fn four(op: Four, a: Bytes, b: Bytes, zero: Bytes) -> Bytes {
    let [x, y, z] = [&a, &b, &zero].map(|v| std::array::from_fn::<T, 4, _>(|k| number(v, k)));
    let sum = |v: &[T]| v.iter().copied().reduce(add).unwrap();
    let turn = |w: T, k: u8| cat(ext(k - 1, 0, w), ext(31, k, w));
    let sigma = |w: T, [i, j, k]: [u8; 3]| xor(xor(turn(w, i), turn(w, j)), turn(w, k));
    let small = |w: T, [i, j, k]: [u8; 3]| xor(xor(turn(w, i), turn(w, j)), zx(32, ext(31, k, w)));
    match op {
        Four::Add => of_numbers(std::array::from_fn(|k| add(x[k], y[k]))),
        Four::Bytes => std::array::from_fn(|k| picked(&a, b[k])),
        // FIPS 180-4, 6.2.2, step 3, twice. `b` holds f, e, b, a and `a` holds h, g, d, c, the lowest first.
        Four::Rounds => {
            let (mut up, mut low) = ([y[3], y[2], x[3], x[2]], [y[1], y[0], x[1], x[0]]);
            for kw in &z[..2] {
                let ([a, b, c, d], [e, f, g, h]) = (up, low);
                let t1 = sum(&[h, sigma(e, [6, 11, 25]), xor(and(e, f), and(not32(e), g)), *kw]);
                let t2 = add(sigma(a, [2, 13, 22]), xor(xor(and(a, b), and(a, c)), and(b, c)));
                (up, low) = ([add(t1, t2), a, b, c], [add(d, t1), e, f, g]);
            }
            of_numbers([low[1], low[0], up[1], up[0]])
        }
        // W[t] + small0(W[t + 1]).
        Four::Msg1 => {
            let next = [x[1], x[2], x[3], y[0]];
            of_numbers(std::array::from_fn(|k| add(x[k], small(next[k], [7, 18, 3]))))
        }
        // Each number needs small1 of the one two places before, and the last two need the first two of the result.
        Four::Msg2 => {
            let first = [0, 1].map(|k| add(x[k], small(y[k + 2], [17, 19, 10])));
            let last = [0, 1].map(|k| add(x[k + 2], small(first[k], [17, 19, 10])));
            of_numbers([first[0], first[1], last[0], last[1]])
        }
    }
}
fn not32(w: T) -> T {
    xor(w, bv(32, 0xffffffff))
}
/// `pshufd`: two bits of `n` for each number.
pub fn pshufd(a: Bytes, n: u8) -> Bytes {
    std::array::from_fn(|k| a[(n >> (2 * (k / 4)) & 3) as usize * 4 + k % 4])
}
/// `palignr`: the bytes of `b` and then those of `a`, from byte `n` on.
pub fn palignr(a: Bytes, b: Bytes, n: u8) -> Bytes {
    std::array::from_fn(|k| if k + (n as usize) < 16 { b[k + n as usize] } else { a[k + n as usize - 16] })
}

/// The bytes of a ymm register, the lowest first. The first 16 are the xmm register.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wide {
    pub bytes: [T; 32],
    /// The 32-bit number that these four bytes are, where an instruction made them as one. Only the
    /// spelling of terms depends on it: shifts and sums of numbers stay in one piece for the solvers.
    words: [Option<T>; 8],
}
impl From<[T; 32]> for Wide {
    fn from(bytes: [T; 32]) -> Wide {
        Wide { bytes, words: [None; 8] }
    }
}
impl Wide {
    /// The eight 32-bit numbers, if each was made as one.
    pub fn numbers(&self) -> Option<[T; 8]> {
        self.words.iter().all(Option::is_some).then(|| self.words.map(Option::unwrap))
    }
    fn of_words(f: impl Fn(usize) -> T) -> Wide {
        let w: [T; 8] = std::array::from_fn(f);
        let byte = |k: usize| ext(8 * (k % 4) as u8 + 7, 8 * (k % 4) as u8, w[k / 4]);
        Wide { bytes: std::array::from_fn(byte), words: w.map(Some) }
    }
    /// The 32-bit number `k`, lowest byte first.
    fn word(&self, k: usize) -> T {
        let joined = |k: usize| {
            let b = &self.bytes[4 * k..][..4];
            // Neighbours of one term first, so that a rotation by whole bytes reads as one.
            let mut runs = vec![b[3]];
            for &x in b[..3].iter().rev() {
                let both = cat(*runs.last().unwrap(), x);
                match node(both) {
                    N::Cat(..) => runs.push(x),
                    _ => *runs.last_mut().unwrap() = both,
                }
            }
            runs.into_iter().rev().reduce(|low, x| cat(x, low)).unwrap()
        };
        self.words[k].unwrap_or_else(|| joined(k))
    }
}

/// `vpbroadcastb`: the lowest byte, 32 times.
pub fn vpbroadcastb(a: Bytes) -> Wide {
    [a[0]; 32].into()
}
/// `pshufb`, and `vpshufb` in each half: the byte `b` picks one of 16 with its low four bits, or 0 with its top bit.
fn picked(a: &[T], b: T) -> T {
    let mut from = a.to_vec();
    for i in 0..4 {
        let set = eq(ext(i, i, b), bv(1, 1));
        from = from.chunks(2).map(|c| ite(set, c[1], c[0])).collect();
    }
    ite(eq(ext(7, 7, b), bv(1, 1)), bv(8, 0), from[0])
}
/// The instructions with three registers.
pub fn vlanes(op: Lanes, a: Wide, b: Wide) -> Wide {
    let all = |f: fn(T, T) -> T| {
        let mut w = Wide::from(std::array::from_fn(|k| f(a.bytes[k], b.bytes[k])));
        for k in 0..8 {
            if let (Some(x), Some(y)) = (a.words[k], b.words[k]) {
                let x = Wide::of_words(|_| f(x, y));
                w.words[k] = x.words[k];
                w.bytes[4 * k..][..4].copy_from_slice(&x.bytes[..4]);
            }
        }
        w
    };
    match op {
        Lanes::Eq => Wide::from(std::array::from_fn(|k| ite(eq(a.bytes[k], b.bytes[k]), bv(8, 255), bv(8, 0)))),
        Lanes::Or => all(or),
        Lanes::And => all(and),
        Lanes::Xor => Wide::of_words(|k| xor(a.word(k), b.word(k))),
        Lanes::Add => Wide::of_words(|k| add(a.word(k), b.word(k))),
        Lanes::Bytes => Wide::from(std::array::from_fn(|k| picked(&a.bytes[k & 16..][..16], b.bytes[k]))),
    }
}
/// `vpslld`, `vpsrld` by 1 to 31 and `vpshufd`, whose number has two bits for each place in a half.
pub fn vwords(op: Words, a: Wide, n: u8) -> Wide {
    Wide::of_words(|k| match op {
        Words::Shl => cat(ext(31 - n, 0, a.word(k)), bv(n, 0)),
        Words::Shr => zx(32, ext(31, n, a.word(k))),
        Words::Shuffle => a.word(k & 4 | (n >> (2 * (k & 3)) & 3) as usize),
    })
}
/// Whether `vperm2i128` with this number reads the upper half of its second and of its third register.
pub fn upper_halves(n: u8) -> (bool, bool) {
    let digits = [n & 15, n >> 4];
    (digits.contains(&1), digits.contains(&3))
}
/// `vperm2i128`: the two digits of `n` pick the lower and the upper half from: `a` lower, `a` upper, `b` lower, `b` upper.
pub fn vhalves(a: Wide, b: Wide, n: u8) -> Wide {
    let from = |k: usize| (n >> (k * 4) & 3) as usize;
    let of = |k: usize| if from(k) < 2 { &a } else { &b };
    Wide {
        bytes: std::array::from_fn(|k| of(k / 16).bytes[from(k / 16) % 2 * 16 + k % 16]),
        words: std::array::from_fn(|k| of(k / 4).words[from(k / 4) % 2 * 4 + k % 4]),
    }
}
/// `vpmovmskb`: bit `k` is the top bit of byte `k`.
pub fn vpmovmskb(a: Wide) -> T {
    let top = |k: usize| ext(7, 7, a.bytes[k]);
    (1..32).fold(top(0), |low, k| cat(top(k), low))
}
/// `vzeroupper` for one register: the upper half becomes 0, which nothing reads after it.
pub fn lower(a: Wide) -> Bytes {
    std::array::from_fn(|k| a.bytes[k])
}

/// 32 bytes from both halves.
pub fn with_upper(lower: Bytes, upper: Bytes) -> Wide {
    std::array::from_fn(|k| if k < 16 { lower[k] } else { upper[k - 16] }).into()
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
