#![allow(dead_code)]
use tenon::model::{Op, RSP};
use tenon::syntax::*;

pub const WIDTHS: [u8; 4] = [8, 16, 32, 64];
pub const ALU: [Op; 5] = [Op::Add, Op::Xor, Op::Cmp, Op::Test, Op::Mov];

pub fn regs() -> impl Iterator<Item = u8> + Clone {
    (0..16u8).filter(|r| *r != RSP)
}
fn ins(op: Op, dst: Opnd, src: Opnd) -> Ins {
    Ins { op, dst, src }
}

/// Every register-only form, with every register pair.
pub fn reg_forms() -> Vec<Ins> {
    let mut v = vec![];
    for w in WIDTHS {
        for op in ALU {
            for d in regs() {
                v.extend(regs().map(|s| ins(op, Opnd::Reg((d, w)), Opnd::Reg((s, w)))));
                v.extend(imms(op, w, true).into_iter().map(|i| ins(op, Opnd::Reg((d, w)), Opnd::Imm(i))));
            }
        }
    }
    for w in [8, 16] {
        for d in regs() {
            v.extend(regs().map(|s| ins(Op::Movzx, Opnd::Reg((d, 32)), Opnd::Reg((s, w)))));
        }
    }
    v
}
/// Constants on each side of every encoding boundary.
fn imms(op: Op, w: u8, to_reg: bool) -> Vec<u64> {
    let m = tenon::term::mask(w);
    let mut v: Vec<u64> = vec![0, 1, 127, 128, 0u64.wrapping_sub(1), 0u64.wrapping_sub(128), 0u64.wrapping_sub(129)];
    if w >= 32 {
        v.extend([0x7fff_ffff, 0x12345678, 0u64.wrapping_sub(1 << 31)]);
    }
    if w == 64 && op == Op::Mov && to_reg {
        v.extend([0x8000_0000, 0xffff_ffff, 0x1122_3344_5566_7788, 1 << 63]);
    }
    let mut v: Vec<u64> = v.into_iter().map(|x| x & m).collect();
    v.sort();
    v.dedup();
    v
}
/// Every form with a memory operand at the given address.
pub fn mem_forms(base: u8, index: Option<(u8, u8)>, disp: u32, data: impl Iterator<Item = u8> + Clone) -> Vec<Ins> {
    let mut v = vec![];
    for w in WIDTHS {
        let m = Opnd::Mem(Mem { size: w / 8, base, index, disp });
        for op in ALU {
            for r in data.clone() {
                v.push(ins(op, m, Opnd::Reg((r, w))));
                if op != Op::Test {
                    v.push(ins(op, Opnd::Reg((r, w)), m));
                }
            }
            v.extend(imms(op, w, false).into_iter().map(|i| ins(op, m, Opnd::Imm(i))));
        }
        if w <= 16 {
            v.extend(data.clone().map(|r| ins(Op::Movzx, Opnd::Reg((r, 32)), m)));
        }
    }
    v
}
/// Every base and index register, every scale, and displacements on each side of the disp8 limit.
pub fn addresses() -> Vec<(u8, Option<(u8, u8)>, u32)> {
    let mut v = vec![];
    for b in regs() {
        for d in [0, 1, 127, 128, 0x12345] {
            v.push((b, None, d));
            for i in regs() {
                v.extend([1, 2, 4, 8].map(|s| (b, Some((i, s)), d)));
            }
        }
    }
    v
}
