//! The instruction model: what each instruction computes.
//!
//! TRUSTED. The checker applies it to symbolic terms and the interpreter
//! applies it to constants, so tests/hardware.rs exercises this same code
//! against the CPU.
use crate::term::*;

pub const REGS: [&str; 16] = [
    "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
];
pub const RSP: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Mov,
    Movzx,
    Add,
    Cmp,
    Xor,
    Test,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cond {
    E,
    B,
    Be,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Flags {
    pub cf: T,
    pub zf: T,
    pub sf: T,
    pub of: T,
}

impl Op {
    pub fn sets_flags(self) -> bool {
        !matches!(self, Op::Mov | Op::Movzx)
    }
    pub fn writes_dst(self) -> bool {
        !matches!(self, Op::Cmp | Op::Test)
    }
    pub fn reads_dst(self) -> bool {
        !matches!(self, Op::Mov | Op::Movzx)
    }
}

/// Result and flags. `a` is the destination operand's old value, `b` the
/// source, both at operand width; for `movzx`, `b` is already widened.
pub fn exec(op: Op, a: Option<T>, b: T) -> (Option<T>, Option<Flags>) {
    let w = width(b);
    let zero = bv(w, 0);
    let neg = |x: T| eq(ext(w - 1, w - 1, x), bv(1, 1));
    let logic = |r: T| Flags { cf: bool(false), zf: eq(r, zero), sf: neg(r), of: bool(false) };
    if matches!(op, Op::Mov | Op::Movzx) {
        return (Some(b), None);
    }
    let a = a.expect("operand");
    match op {
        Op::Add => {
            let r = add(a, b);
            let of = neg(and(xor(a, r), xor(b, r)));
            (Some(r), Some(Flags { cf: ult(r, a), zf: eq(r, zero), sf: neg(r), of }))
        }
        Op::Cmp => {
            let r = sub(a, b);
            let of = neg(and(xor(a, b), xor(a, r)));
            (None, Some(Flags { cf: ult(a, b), zf: eq(r, zero), sf: neg(r), of }))
        }
        Op::Xor => {
            let r = xor(a, b);
            (Some(r), Some(logic(r)))
        }
        Op::Test => (None, Some(logic(and(a, b)))),
        Op::Mov | Op::Movzx => unreachable!(),
    }
}

pub fn taken(c: Cond, f: &Flags) -> T {
    match c {
        Cond::E => f.zf,
        Cond::B => f.cf,
        Cond::Be => disj(f.cf, f.zf),
    }
}

/// New 64-bit register value after writing `v` to its low bits.
pub fn write_reg(old: T, v: T) -> T {
    match width(v) {
        64 => v,
        32 => zx(64, v),
        w => cat(ext(63, w, old), v),
    }
}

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
