//! Reads machine code back and compares it with the program it came from.
//!
//! TRUSTED, but it can only refuse. It shares no code and no table with `encode`, so a wrong
//! byte gets out only if both make the same mistake. It knows the forms that Tenon emits and
//! nothing else: any other byte is no instruction.
use crate::encode::Placed;
use crate::model::{Cond, Op, RAX, XMM0, YMM};
use crate::syntax::*;
use crate::Diag;

/// One instruction. Jumps and calls hold their distance, counted from their own end.
#[derive(Clone, PartialEq, Debug)]
pub enum Code {
    Plain(Kind),
    Jcc(Cond, i64),
    Jmp(i64),
    Call(i64),
    /// `out dx, al` when true, else `in al, dx`.
    Port(bool),
}

struct Bytes<'a> {
    all: &'a [u8],
    at: usize,
    /// REX bits: 64-bit operands, and the high bit of the reg field, the index and the base.
    w: bool,
    r: u8,
    x: u8,
    b: u8,
    rex: bool,
}

/// The low four bits of a conditional opcode, by name.
fn cond(n: u8) -> Option<Cond> {
    let names = [None, None, Some(Cond::B), Some(Cond::Ae), Some(Cond::E), Some(Cond::Ne), Some(Cond::Be), Some(Cond::A)];
    match n {
        0..=7 => names[n as usize],
        12 => Some(Cond::L),
        13 => Some(Cond::Ge),
        14 => Some(Cond::Le),
        15 => Some(Cond::G),
        _ => None,
    }
}
/// The eight operations of opcodes 00 to 3f, and of the /digit of 80 to 83.
const GROUP: [Op; 8] = [Op::Add, Op::Or, Op::Adc, Op::Sbb, Op::And, Op::Sub, Op::Xor, Op::Cmp];

impl Bytes<'_> {
    fn next(&mut self) -> Option<u8> {
        self.at += 1;
        self.all.get(self.at - 1).copied()
    }
    /// A signed little-endian number of `n` bytes.
    fn number(&mut self, n: usize) -> Option<i64> {
        let mut v = 0u64;
        for k in 0..n {
            v |= (self.next()? as u64) << (8 * k);
        }
        let up = 64 - 8 * n as u32;
        Some((v << up) as i64 >> up)
    }
    /// A constant as the program has it: cut to the width of the operation.
    fn constant(&mut self, n: usize, w: u8) -> Option<Opnd> {
        let v = self.number(n)? as u64;
        Some(Opnd::Imm(if w == 64 { v } else { v & ((1 << w) - 1) }))
    }
    /// The register in the opcode itself. Only its high bit comes from REX.
    fn own(&self, n: u8) -> Option<u8> {
        (self.r + self.x == 0).then_some(n + self.b)
    }
    /// An 8-bit register with a number from 4 to 7 means ah to bh, unless there is a REX byte.
    fn reg(&self, n: u8, w: u8) -> Option<Opnd> {
        (w != 8 || n < 4 || self.rex || n >= 8).then_some(Opnd::Reg((n, w)))
    }
    /// The reg field, and the other operand: a register of `w` bits, or memory of `size` bytes.
    fn modrm(&mut self, w: u8, size: u8) -> Option<(u8, Opnd)> {
        let m = self.next()?;
        let (mode, field, low) = (m >> 6, (m >> 3 & 7) + self.r, m & 7);
        if mode == 3 {
            if self.x != 0 {
                return None;
            }
            return Some((field, self.reg(low + self.b, w)?));
        }
        let (mut base, mut index) = (low + self.b, None);
        if low == 4 {
            let s = self.next()?;
            let i = (s >> 3 & 7) + self.x;
            base = (s & 7) + self.b;
            // Index 4 says that there is none. Tenon writes that in one way only.
            if i != 4 {
                index = Some((i, 1 << (s >> 6)));
            } else if s >> 6 != 0 || base & 7 != 4 {
                return None;
            }
        } else if self.x != 0 {
            return None;
        }
        let disp = match mode {
            // Without a displacement, 5 stands for an address relative to rip, or for no base.
            0 if base & 7 == 5 => return None,
            0 => 0,
            1 => self.number(1)?,
            _ => self.number(4)?,
        };
        let short = match mode {
            0 => true,
            1 => disp != 0 || base & 7 == 5,
            _ => disp > 127,
        };
        Some((field, Opnd::Mem(Mem { size, base, index, disp: u32::try_from(disp).ok().filter(|_| short)? })))
    }
}

/// The first instruction and its length. None if it is not one that Tenon writes.
pub fn decode(all: &[u8]) -> Option<(Code, usize)> {
    let mut s = Bytes { all, at: 0, w: false, r: 0, x: 0, b: 0, rex: false };
    let mut op = s.next()?;
    let mut prefix = 0;
    if matches!(op, 0x66 | 0xf3) {
        prefix = op;
        op = s.next()?;
    }
    if op & 0xf0 == 0x40 {
        let bit = |k: u8| if op >> k & 1 == 1 { 8 } else { 0 };
        (s.rex, s.w, s.r, s.x, s.b) = (true, op & 8 != 0, bit(2), bit(1), bit(0));
        op = s.next()?;
    }
    let code = match (prefix, op) {
        (0, 0xc4 | 0xc5) if !s.rex => vex(&mut s, op)?,
        (0x66 | 0xf3, 0x0f) => vector(&mut s, prefix)?,
        (0xf3, 0xa4 | 0xaa) if !s.rex => Code::Plain(Kind::Rep { copy: op == 0xa4 }),
        (0xf3, _) => return None,
        (0, 0x0f) => long(&mut s)?,
        (0, 0xec | 0xee) if !s.rex => Code::Port(op == 0xee),
        (0, 0xc3) if !s.rex => Code::Plain(Kind::Ret),
        (0, 0xe8) if !s.rex => Code::Call(s.number(4)?),
        (0, 0xe9) if !s.rex => Code::Jmp(s.number(4)?),
        (0, 0xeb) if !s.rex => Code::Jmp(s.number(1)?),
        (0, 0x70..=0x7f) if !s.rex => Code::Jcc(cond(op & 15)?, s.number(1)?),
        (0, 0x50..=0x57) if !s.w => Code::Plain(Kind::Push(s.own(op - 0x50)?)),
        (0, 0x58..=0x5f) if !s.w => Code::Plain(Kind::Pop(s.own(op - 0x58)?)),
        _ => Code::Plain(Kind::Ins(plain(&mut s, prefix == 0x66, op)?)),
    };
    // Every REX byte has a reason: a bit of its own, or one of the registers spl to dil.
    let bits = s.w || s.r + s.x + s.b > 0;
    let small = |o: &Opnd| matches!(o, Opnd::Reg((4..=7, 8)));
    let needs = matches!(&code, Code::Plain(Kind::Ins(i)) if small(&i.dst) || small(&i.src));
    (!s.rex || bits || needs).then_some((code, s.at))
}

/// One-byte opcodes. The lowest bit is 0 for bytes and 1 for the wider sizes.
fn plain(s: &mut Bytes, half: bool, op: u8) -> Option<Ins> {
    let wide = match (s.w, half) {
        (true, false) => 64,
        (false, true) => 16,
        (false, false) => 32,
        _ => return None,
    };
    let w = if op & 1 == 0 { 8 } else { wide };
    // Bytes have neither prefix nor wide form.
    let fits = w == wide || !s.w && !half;
    let n = (w / 8) as usize;
    let most = n.min(4);
    let ins = |op, dst, src| Some(Ins { op, dst, src });
    match op {
        0xb0..=0xb7 if !s.w && !half => ins(Op::Mov, s.reg(s.own(op - 0xb0)?, 8)?, s.constant(1, 8)?),
        0xb8..=0xbf => {
            let v = s.constant((wide / 8) as usize, wide)?;
            // A constant that fits in 32 bits has a shorter form.
            let long = !matches!(v, Opnd::Imm(v) if wide == 64 && i32::try_from(v as i64).is_ok());
            ins(Op::Mov, s.reg(s.own(op - 0xb8)?, wide)?, v).filter(|_| long)
        }
        0x8d if s.w && !half => match s.modrm(64, 8)? {
            (d, m @ Opnd::Mem(_)) => ins(Op::Lea, Opnd::Reg((d, 64)), m),
            _ => None,
        },
        _ if !fits => None,
        // 00 to 3b in steps of 8: r/m, r and then r, r/m.
        0x00..=0x3b if op & 4 == 0 => {
            let (f, rm) = s.modrm(w, w / 8)?;
            let (f, o) = (s.reg(f, w)?, GROUP[(op >> 3) as usize]);
            match (op & 2 == 0, rm) {
                (true, _) => ins(o, rm, f),
                (false, Opnd::Mem(_)) => ins(o, f, rm),
                _ => None,
            }
        }
        0x84 | 0x85 | 0x88 | 0x89 => {
            let (f, rm) = s.modrm(w, w / 8)?;
            ins(if op < 0x88 { Op::Test } else { Op::Mov }, rm, s.reg(f, w)?)
        }
        0x8a | 0x8b => match s.modrm(w, w / 8)? {
            (f, m @ Opnd::Mem(_)) => ins(Op::Mov, s.reg(f, w)?, m),
            _ => None,
        },
        0x80 | 0x81 | 0x83 => {
            let (f, rm) = s.modrm(w, w / 8)?;
            let v = s.constant(if op == 0x83 { 1 } else { most }, w)?;
            // Of the two forms for wide operands, the shorter one that holds the constant.
            let Opnd::Imm(c) = v else { return None };
            let tiny = i8::try_from((c << (64 - w)) as i64 >> (64 - w)).is_ok();
            ins(*GROUP.get(f as usize)?, rm, v).filter(|_| w == 8 || tiny == (op == 0x83))
        }
        0xc6 | 0xc7 => match s.modrm(w, w / 8)? {
            // To a register only where the constant has the sign of its upper half.
            (0, rm) if w == 64 || matches!(rm, Opnd::Mem(_)) => ins(Op::Mov, rm, s.constant(most, w)?),
            _ => None,
        },
        0xf6 | 0xf7 => {
            let (f, rm) = s.modrm(w, w / 8)?;
            match f {
                0 => ins(Op::Test, rm, s.constant(most, w)?),
                2 => ins(Op::Not, rm, rm),
                3 => ins(Op::Neg, rm, rm),
                4 if w == 64 => ins(Op::Mul, Opnd::Reg((RAX, 64)), rm),
                6 if w == 64 => ins(Op::Div, Opnd::Reg((RAX, 64)), rm),
                _ => None,
            }
        }
        0xc0 | 0xc1 | 0xd0 | 0xd1 => {
            let (f, rm) = s.modrm(w, w / 8)?;
            let o = match f {
                0 => Op::Rol,
                1 => Op::Ror,
                4 => Op::Shl,
                5 => Op::Shr,
                7 => Op::Sar,
                _ => return None,
            };
            let count = if op >= 0xd0 { 1 } else { s.next().filter(|c| *c > 1 && *c < w)? };
            ins(o, rm, Opnd::Imm(count as u64))
        }
        _ => None,
    }
}

/// Opcodes that start with 0f.
fn long(s: &mut Bytes) -> Option<Code> {
    let op = s.next()?;
    if let (0x80..=0x8f, false) = (op, s.rex) {
        return Some(Code::Jcc(cond(op & 15)?, s.number(4)?));
    }
    let w = if s.w { 64 } else { 32 };
    let ins = |op, d, dw, src| Some(Code::Plain(Kind::Ins(Ins { op, dst: Opnd::Reg((d, dw)), src })));
    match op {
        0x40..=0x4f if s.w => {
            let (d, rm) = s.modrm(64, 8)?;
            ins(Op::Cmov(cond(op & 15)?), d, 64, rm)
        }
        0xaf if s.w => {
            let (d, rm) = s.modrm(64, 8)?;
            ins(Op::Imul, d, 64, rm)
        }
        0xb6 | 0xb7 if !s.w => {
            let from = if op == 0xb6 { 8 } else { 16 };
            let (d, rm) = s.modrm(from, from / 8)?;
            ins(Op::Movzx, d, 32, rm)
        }
        0xbc => {
            let (d, rm) = s.modrm(w, w / 8)?;
            ins(Op::Bsf, d, w, rm)
        }
        0xc8..=0xcf => {
            let d = s.own(op - 0xc8)?;
            ins(Op::Bswap, d, w, Opnd::Reg((d, w)))
        }
        // The SHA instructions, without a prefix.
        0x38 if !s.w => {
            let op = match s.next()? {
                0xcb => Four::Rounds,
                0xcc => Four::Msg1,
                0xcd => Four::Msg2,
                _ => return None,
            };
            match s.modrm(64, 16)? {
                (f, Opnd::Reg((r, _))) => Some(Code::Plain(Kind::Vector(Vector::Four(op, f + XMM0, r + XMM0)))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Opcodes that start with 66 or f3, and then 0f.
fn vector(s: &mut Bytes, prefix: u8) -> Option<Code> {
    let op = s.next()?;
    let map = if let 0x38 | 0x3a = op { s.next()? } else { 0 };
    let (f, rm) = s.modrm(64, 16)?;
    let x = |r: u8| r + XMM0;
    let v = match (prefix, op, s.w, rm) {
        (0xf3, 0x6f, false, Opnd::Mem(m)) => Vector::Load(x(f), m),
        (0xf3, 0x7f, false, Opnd::Mem(m)) => Vector::Store(m, x(f)),
        (0x66, 0x6e, true, Opnd::Reg((r, _))) => Vector::Movq(x(f), r),
        (0x66, 0x6c, false, Opnd::Reg((r, _))) => Vector::Punpcklqdq(x(f), x(r)),
        (0x66, 0x74, false, Opnd::Reg((r, _))) => Vector::Pcmpeqb(x(f), x(r)),
        (0x66, 0xd7, false, Opnd::Reg((r, _))) => Vector::Pmovmskb(f, x(r)),
        (0x66, 0xfe, false, Opnd::Reg((r, _))) => Vector::Four(Four::Add, x(f), x(r)),
        (0x66, 0x38, false, Opnd::Reg((r, _))) if map == 0 => Vector::Four(Four::Bytes, x(f), x(r)),
        (0x66, 0x70, false, Opnd::Reg((r, _))) => Vector::Shuffle(x(f), x(r), s.next()?),
        (0x66, 0x3a, false, Opnd::Reg((r, _))) if map == 0x0f => Vector::Along(x(f), x(r), s.next().filter(|n| (1..16).contains(n))?),
        _ => return None,
    };
    Some(Code::Plain(Kind::Vector(v)))
}

/// Opcodes behind a VEX prefix. Only `vzeroupper` has the short one.
fn vex(s: &mut Bytes, first: u8) -> Option<Code> {
    let v = if first == 0xc5 {
        if (s.next()?, s.next()?) != (0b1111_1000, 0x77) {
            return None;
        }
        Vector::Vzeroupper
    } else {
        let (one, two, op) = (s.next()?, s.next()?, s.next()?);
        let high = |k: u8| if one >> k & 1 == 0 { 8 } else { 0 };
        (s.r, s.x, s.b) = (high(7), high(6), high(5));
        // From the top: not wide (one bit), the second operand (four), 256 bits (one), prefix (two).
        let (second, rest) = (15 - (two >> 3 & 15), two & 0b1000_0111);
        let (f, rm) = s.modrm(YMM, 32)?;
        let x = |r: u8| r + XMM0;
        let lanes = |op, b| Vector::Vlanes(op, x(f), x(second), x(b));
        match (one & 31, rest, op, second, rm) {
            (1, 0b110, 0x6f, 0, Opnd::Mem(m)) => Vector::Vload(x(f), m),
            (1, 0b110, 0x7f, 0, Opnd::Mem(m)) => Vector::Vstore(m, x(f)),
            (1, 0b101, 0x74, _, Opnd::Reg((b, _))) => lanes(Lanes::Eq, b),
            (1, 0b101, 0xeb, _, Opnd::Reg((b, _))) => lanes(Lanes::Or, b),
            (1, 0b101, 0xdb, _, Opnd::Reg((b, _))) => lanes(Lanes::And, b),
            (1, 0b101, 0xef, _, Opnd::Reg((b, _))) => lanes(Lanes::Xor, b),
            (1, 0b101, 0xfe, _, Opnd::Reg((b, _))) => lanes(Lanes::Add, b),
            (2, 0b101, 0x00, _, Opnd::Reg((b, _))) => lanes(Lanes::Bytes, b),
            (1, 0b101, 0x70, 0, Opnd::Reg((a, _))) => Vector::Vwords(Words::Shuffle, x(f), x(a), s.next()?),
            (1, 0b101, 0x72, d, Opnd::Reg((a, _))) => {
                let op = match f {
                    6 => Words::Shl,
                    2 => Words::Shr,
                    _ => return None,
                };
                Vector::Vwords(op, x(d), x(a), s.next().filter(|n| (1..32).contains(n))?)
            }
            (3, 0b101, 0x46, a, Opnd::Reg((b, _))) => Vector::Vhalves(x(f), x(a), x(b), s.next().filter(|n| n & !0x33 == 0)?),
            (1, 0b101, 0xd7, 0, Opnd::Reg((r, _))) => Vector::Vpmovmskb(f, x(r)),
            (2, 0b101, 0x78, 0, Opnd::Reg((r, _))) => Vector::Vpbroadcastb(x(f), x(r)),
            _ => return None,
        }
    };
    Some(Code::Plain(Kind::Vector(v)))
}

/// Do these bytes, read from the start, say exactly what these blocks say? The blocks lie
/// one behind the other, as `parts` places them.
pub fn confirm(blocks: &[&Block], parts: &[Placed]) -> Result<(), Diag> {
    let image = crate::encode::image(parts);
    let mut at = 0;
    // Where each block and each body item starts, found by reading alone.
    let mut starts = vec![];
    let mut read = vec![];
    for b in blocks {
        let mut items = vec![];
        for it in &b.body {
            items.push(at as i64);
            if !matches!(it.kind, Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_)) {
                let bad = || Diag::new("E-INTERNAL", it.line, format!("the bytes for `{}` do not read back; this is a Tenon bug", print_kind(&it.kind)));
                let (code, n) = decode(&image[at..]).ok_or_else(bad)?;
                at += n;
                read.push((code, at as i64, bad()));
            }
        }
        starts.push(items);
    }
    let mut read = read.into_iter();
    for (b, items) in blocks.iter().zip(&starts) {
        let label = |l: &str| b.body.iter().position(|i| matches!(&i.kind, Kind::Label(n) | Kind::Loop { name: n, .. } if n == l)).map(|k| items[k]);
        let block = |n: &str| blocks.iter().position(|b| b.name == n).map(|k| starts[k][0]);
        for it in b.body.iter().filter(|i| !matches!(i.kind, Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_))) {
            let (code, end, bad) = read.next().unwrap();
            let same = match (&it.kind, &code) {
                (Kind::Jcc(c, l), Code::Jcc(d, far)) => c == d && label(l) == Some(end + far),
                (Kind::Jmp(l), Code::Jmp(far)) => label(l) == Some(end + far),
                (Kind::Call(n), Code::Call(far)) => block(n) == Some(end + far),
                (Kind::Port { write, .. }, Code::Port(out)) => write == out,
                (k, Code::Plain(d)) => k == d,
                _ => false,
            };
            if !same {
                return Err(bad);
            }
        }
    }
    let named = parts.iter().zip(blocks).zip(&starts).all(|((p, b), s)| p.id == b.name && p.at as i64 == s[0]);
    if at != image.len() || parts.len() != blocks.len() || !named {
        return Err(Diag::new("E-INTERNAL", 1, "the code holds more than the blocks; this is a Tenon bug"));
    }
    Ok(())
}
