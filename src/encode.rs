//! The encoder: one fixed encoding per instruction form.
//!
//! TRUSTED. tests/encoder.rs decodes every form with iced-x86 and objdump.
use crate::flow::target;
use crate::model::{Cond, Op};
use crate::syntax::*;

/// Opcode of the `r/m, r` form, of the `r, r/m` form, and the /digit of the
/// immediate form. The 8-bit opcode is the listed one minus 1.
struct Row {
    mr: u8,
    rm: Option<u8>,
    digit: u8,
}
fn row(op: Op) -> Row {
    match op {
        Op::Add => Row { mr: 0x01, rm: Some(0x03), digit: 0 },
        Op::Xor => Row { mr: 0x31, rm: Some(0x33), digit: 6 },
        Op::Cmp => Row { mr: 0x39, rm: Some(0x3b), digit: 7 },
        Op::Test => Row { mr: 0x85, rm: None, digit: 0 },
        Op::Mov => Row { mr: 0x89, rm: Some(0x8b), digit: 0 },
        Op::Movzx => unreachable!("movzx has its own rows"),
    }
}

/// prefix, REX, opcode, ModRM, SIB, displacement, immediate
fn emit(w: u8, opcode: &[u8], reg: u8, rm: &Opnd, low8: bool, imm: &[u8]) -> Vec<u8> {
    let mut rex = if w == 64 { 0x48 } else { 0 };
    // spl, bpl, sil, dil need an empty REX; without it these numbers mean ah..bh.
    if low8 {
        rex |= 0x40;
    }
    rex |= if reg >= 8 { 0x44 } else { 0 };
    let field = (reg & 7) << 3;
    let mut tail = vec![];
    match rm {
        Opnd::Reg((r, _)) => {
            rex |= if *r >= 8 { 0x41 } else { 0 };
            tail.push(0xc0 | field | (r & 7));
        }
        Opnd::Mem(m) => {
            rex |= if m.base >= 8 { 0x41 } else { 0 };
            // Base numbers 5 and 13 with mode 0 mean something else, so they take a zero disp8.
            let (mode, disp) = match m.disp {
                0 if m.base & 7 != 5 => (0x00, vec![]),
                d if d <= 127 => (0x40, vec![d as u8]),
                d => (0x80, d.to_le_bytes().to_vec()),
            };
            match m.index {
                Some((i, s)) => {
                    assert!(i != crate::model::RSP);
                    rex |= if i >= 8 { 0x42 } else { 0 };
                    tail.push(mode | field | 4);
                    tail.push((s.trailing_zeros() as u8) << 6 | (i & 7) << 3 | (m.base & 7));
                }
                // Base numbers 4 and 12 need a SIB byte that says "no index".
                None if m.base & 7 == 4 => tail.extend([mode | field | 4, 0x24]),
                None => tail.push(mode | field | (m.base & 7)),
            }
            tail.extend(disp);
        }
        Opnd::Imm(_) => unreachable!(),
    }
    let mut out = vec![];
    if w == 16 {
        out.push(0x66);
    }
    if rex != 0 {
        out.push(rex);
    }
    out.extend(opcode);
    out.extend(tail);
    out.extend(imm);
    out
}

fn high_byte_alias(o: &Opnd) -> bool {
    matches!(o, Opnd::Reg((4..=7, 8)))
}

pub fn encode(i: &Ins) -> Vec<u8> {
    let w = i.width();
    let low8 = high_byte_alias(&i.dst) || high_byte_alias(&i.src);
    if i.op == Op::Movzx {
        let Opnd::Reg((d, _)) = i.dst else { unreachable!() };
        let op = if i.src.width() == Some(8) { 0xb6 } else { 0xb7 };
        return emit(32, &[0x0f, op], d, &i.src, low8, &[]);
    }
    let t = row(i.op);
    let narrow = |op: u8| if w == 8 { op - 1 } else { op };
    match (i.dst, i.src) {
        (_, Opnd::Reg((s, _))) => emit(w, &[narrow(t.mr)], s, &i.dst, low8, &[]),
        (Opnd::Reg((d, _)), Opnd::Mem(_)) => {
            emit(w, &[narrow(t.rm.expect("the parser rejects this form"))], d, &i.src, low8, &[])
        }
        (dst, Opnd::Imm(v)) => {
            let n = (w / 8) as usize;
            let bytes = v.to_le_bytes();
            let signed = ((v << (64 - w)) as i64) >> (64 - w);
            if let (Op::Mov, Opnd::Reg((d, _))) = (i.op, dst) {
                if w < 64 || i32::try_from(signed).is_err() {
                    // B0+r / B8+r with a full-width constant
                    let base = if w == 8 { 0xb0 } else { 0xb8 };
                    let mut out = vec![];
                    if w == 16 {
                        out.push(0x66);
                    }
                    let rex = if w == 64 { 0x48 } else { 0 } | if d >= 8 { 0x41 } else { 0 } | if low8 { 0x40 } else { 0 };
                    if rex != 0 {
                        out.push(rex);
                    }
                    out.push(base + (d & 7));
                    out.extend(&bytes[..n]);
                    return out;
                }
            }
            let full = &bytes[..n.min(4)];
            match i.op {
                Op::Mov => emit(w, &[narrow(0xc7)], 0, &dst, low8, full),
                Op::Test => emit(w, &[narrow(0xf7)], 0, &dst, low8, full),
                _ if w > 8 && i8::try_from(signed).is_ok() => emit(w, &[0x83], t.digit, &dst, low8, &bytes[..1]),
                _ => emit(w, &[narrow(0x81)], t.digit, &dst, low8, full),
            }
        }
        _ => unreachable!("the parser rejects two memory operands"),
    }
}

/// Bytes per body item. Jumps start short and only ever grow.
pub fn assemble(b: &Block) -> Vec<Vec<u8>> {
    let n = b.body.len();
    let mut wide = vec![false; n];
    loop {
        let size = |i: usize| match &b.body[i].kind {
            Kind::Ins(x) => encode(x).len(),
            Kind::Jcc(..) => [2, 6][wide[i] as usize],
            Kind::Ret => 1,
            Kind::Label(_) | Kind::Loop { .. } => 0,
        };
        let mut at = vec![0i64];
        for i in 0..n {
            at.push(at[i] + size(i) as i64);
        }
        let mut grew = false;
        let mut out = vec![];
        for i in 0..n {
            out.push(match &b.body[i].kind {
                Kind::Ins(x) => encode(x),
                Kind::Ret => vec![0xc3],
                Kind::Label(_) | Kind::Loop { .. } => vec![],
                Kind::Jcc(c, l) => {
                    let cc = match c {
                        Cond::B => 2,
                        Cond::E => 4,
                        Cond::Be => 6,
                    };
                    let d = at[target(b, l).unwrap()] - at[i + 1];
                    match (wide[i], i8::try_from(d)) {
                        (false, Ok(d)) => vec![0x70 | cc, d as u8],
                        (false, Err(_)) => {
                            wide[i] = true;
                            grew = true;
                            vec![]
                        }
                        (true, _) => [&[0x0f, 0x80 | cc][..], &i32::try_from(d).unwrap().to_le_bytes()].concat(),
                    }
                }
            });
        }
        if !grew {
            return out;
        }
    }
}
