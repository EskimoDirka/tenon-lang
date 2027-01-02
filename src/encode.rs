//! The encoder: one fixed encoding per instruction form.
//!
//! TRUSTED. tests/encoder.rs decodes every form with iced-x86 and objdump.
use crate::calls::Callees;
use crate::flow::target;
use crate::model::Op;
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
        Op::Or => Row { mr: 0x09, rm: Some(0x0b), digit: 1 },
        Op::Adc => Row { mr: 0x11, rm: Some(0x13), digit: 2 },
        Op::Sbb => Row { mr: 0x19, rm: Some(0x1b), digit: 3 },
        Op::And => Row { mr: 0x21, rm: Some(0x23), digit: 4 },
        Op::Sub => Row { mr: 0x29, rm: Some(0x2b), digit: 5 },
        Op::Xor => Row { mr: 0x31, rm: Some(0x33), digit: 6 },
        Op::Cmp => Row { mr: 0x39, rm: Some(0x3b), digit: 7 },
        Op::Test => Row { mr: 0x85, rm: None, digit: 0 },
        Op::Mov => Row { mr: 0x89, rm: Some(0x8b), digit: 0 },
        _ => unreachable!("{op:?} has its own encoding"),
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
    let narrow = |op: u8| if w == 8 { op - 1 } else { op };
    // One operand, or an operand and a constant count: opcode and /digit.
    let one = match i.op {
        Op::Not => Some((0xf7, 2)),
        Op::Neg => Some((0xf7, 3)),
        Op::Rol => Some((0xc1, 0)),
        Op::Ror => Some((0xc1, 1)),
        Op::Shl => Some((0xc1, 4)),
        Op::Shr => Some((0xc1, 5)),
        Op::Sar => Some((0xc1, 7)),
        _ => None,
    };
    match (one, i.op, i.dst, i.src) {
        (Some((op, digit)), _, dst, Opnd::Imm(1)) => return emit(w, &[narrow(op + 0x10)], digit, &dst, low8, &[]),
        (Some((op, digit)), _, dst, Opnd::Imm(k)) => return emit(w, &[narrow(op)], digit, &dst, low8, &[k as u8]),
        (Some((op, digit)), _, dst, _) => return emit(w, &[narrow(op)], digit, &dst, low8, &[]),
        (_, Op::Mul, _, src) => return emit(64, &[0xf7], 4, &src, false, &[]),
        (_, Op::Div, _, src) => return emit(64, &[0xf7], 6, &src, false, &[]),
        (_, Op::Bsf, Opnd::Reg((d, _)), src) => return emit(w, &[0x0f, 0xbc], d, &src, false, &[]),
        (_, Op::Imul, Opnd::Reg((d, _)), src) => return emit(64, &[0x0f, 0xaf], d, &src, false, &[]),
        (_, Op::Lea, Opnd::Reg((d, _)), src) => return emit(64, &[0x8d], d, &src, false, &[]),
        (_, Op::Cmov(c), Opnd::Reg((d, _)), src) => return emit(64, &[0x0f, 0x40 | c.code()], d, &src, false, &[]),
        (_, Op::Bswap, Opnd::Reg((d, _)), _) => {
            let rex = if w == 64 { 0x48 } else { 0 } | if d >= 8 { 0x41 } else { 0 };
            let tail = [0x0f, 0xc8 | (d & 7)];
            return if rex == 0 { tail.to_vec() } else { vec![rex, tail[0], tail[1]] };
        }
        _ => {}
    }
    let t = row(i.op);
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

/// The prefix (66 or f3) stands before the REX byte that `emit` may put first.
pub fn vector(v: &Vector) -> Vec<u8> {
    let x = |r: u8| r - crate::model::XMM0;
    if let Some(v) = wide(v) {
        return v;
    }
    let reg = |r: u8| Opnd::Reg((r, 128));
    if let Some(v) = four(v) {
        return v;
    }
    let (prefix, w, opcode, field, rm) = match *v {
        Vector::Load(d, m) => (0xf3, 32, 0x6f, x(d), Opnd::Mem(m)),
        Vector::Store(m, s) => (0xf3, 32, 0x7f, x(s), Opnd::Mem(m)),
        Vector::Movq(d, s) => (0x66, 64, 0x6e, x(d), reg(s)),
        Vector::Punpcklqdq(d, s) => (0x66, 32, 0x6c, x(d), reg(x(s))),
        Vector::Pcmpeqb(d, s) => (0x66, 32, 0x74, x(d), reg(x(s))),
        Vector::Pmovmskb(d, s) => (0x66, 32, 0xd7, d, reg(x(s))),
        _ => unreachable!("`wide` and `four` have their encodings"),
    };
    let mut out = vec![prefix];
    out.extend(emit(w, &[0x0f, opcode], field, &rm, false, &[]));
    out
}

/// What `cpu sha` allows. The SHA instructions have no prefix, the others 66.
fn four(v: &Vector) -> Option<Vec<u8>> {
    let x = |r: u8| r - crate::model::XMM0;
    let (prefix, opcode, d, s, imm): (&[u8], &[u8], u8, u8, Option<u8>) = match *v {
        Vector::Four(Four::Add, d, s) => (&[0x66], &[0x0f, 0xfe], d, s, None),
        Vector::Four(Four::Bytes, d, s) => (&[0x66], &[0x0f, 0x38, 0x00], d, s, None),
        Vector::Four(Four::Rounds, d, s) => (&[], &[0x0f, 0x38, 0xcb], d, s, None),
        Vector::Four(Four::Msg1, d, s) => (&[], &[0x0f, 0x38, 0xcc], d, s, None),
        Vector::Four(Four::Msg2, d, s) => (&[], &[0x0f, 0x38, 0xcd], d, s, None),
        Vector::Shuffle(d, s, n) => (&[0x66], &[0x0f, 0x70], d, s, Some(n)),
        Vector::Along(d, s, n) => (&[0x66], &[0x0f, 0x3a, 0x0f], d, s, Some(n)),
        _ => return None,
    };
    let mut out = prefix.to_vec();
    out.extend(emit(32, opcode, x(d), &Opnd::Reg((x(s), 128)), false, imm.as_slice()));
    Some(out)
}

/// The AVX2 forms, always with the three-byte VEX prefix: c4, then the high bits of the three
/// register fields inverted and the opcode map, then the second operand inverted, the bit for
/// 256 bits, and what stands for a 66 or f3 prefix.
fn wide(v: &Vector) -> Option<Vec<u8>> {
    let x = |r: u8| r - crate::model::XMM0;
    let reg = |r: u8| Opnd::Reg((r, crate::model::YMM));
    let mut imm = None;
    let (map, pp, opcode, field, second, rm) = match *v {
        Vector::Vzeroupper => return Some(vec![0xc5, 0xf8, 0x77]),
        Vector::Vload(d, m) => (1, 2, 0x6f, x(d), 0, Opnd::Mem(m)),
        Vector::Vstore(m, s) => (1, 2, 0x7f, x(s), 0, Opnd::Mem(m)),
        Vector::Vpbroadcastb(d, s) => (2, 1, 0x78, x(d), 0, reg(x(s))),
        Vector::Vlanes(Lanes::Eq, d, a, b) => (1, 1, 0x74, x(d), x(a), reg(x(b))),
        Vector::Vlanes(Lanes::Or, d, a, b) => (1, 1, 0xeb, x(d), x(a), reg(x(b))),
        Vector::Vlanes(Lanes::And, d, a, b) => (1, 1, 0xdb, x(d), x(a), reg(x(b))),
        Vector::Vlanes(Lanes::Xor, d, a, b) => (1, 1, 0xef, x(d), x(a), reg(x(b))),
        Vector::Vlanes(Lanes::Add, d, a, b) => (1, 1, 0xfe, x(d), x(a), reg(x(b))),
        Vector::Vlanes(Lanes::Bytes, d, a, b) => (2, 1, 0x00, x(d), x(a), reg(x(b))),
        Vector::Vwords(op, d, a, n) => {
            imm = Some(n);
            match op {
                // The shifts have a digit in the place of a register, and name the result in the prefix.
                Words::Shl => (1, 1, 0x72, 6, x(d), reg(x(a))),
                Words::Shr => (1, 1, 0x72, 2, x(d), reg(x(a))),
                Words::Shuffle => (1, 1, 0x70, x(d), 0, reg(x(a))),
            }
        }
        Vector::Vhalves(d, a, b, n) => {
            imm = Some(n);
            (3, 1, 0x46, x(d), x(a), reg(x(b)))
        }
        Vector::Vpmovmskb(d, s) => (1, 1, 0xd7, d, 0, reg(x(s))),
        _ => return None,
    };
    // `emit` with an empty opcode gives a REX byte, if one is needed, and the operands.
    let mut rest = emit(32, &[], field, &rm, true, &[]);
    let rex = rest.remove(0);
    let mut out = vec![0xc4, (!rex & 7) << 5 | map, (!second & 15) << 3 | 4 | pp, opcode];
    out.extend(rest);
    out.extend(imm);
    Some(out)
}

/// `push` and `pop`, which take only 64-bit registers.
fn stack_op(base: u8, r: u8) -> Vec<u8> {
    let op = base | (r & 7);
    if r >= 8 {
        vec![0x41, op]
    } else {
        vec![op]
    }
}

/// Bytes per body item, with zeros where `call` names its target; `link` fills
/// those in. Jumps start short and only ever grow.
pub fn assemble(b: &Block) -> Vec<Vec<u8>> {
    let n = b.body.len();
    let mut wide = vec![false; n];
    loop {
        let size = |i: usize| match &b.body[i].kind {
            Kind::Ins(x) => encode(x).len(),
            Kind::Vector(v) => vector(v).len(),
            Kind::Jcc(..) => [2, 6][wide[i] as usize],
            Kind::Jmp(_) => [2, 5][wide[i] as usize],
            Kind::Push(r) | Kind::Pop(r) => stack_op(0, *r).len(),
            Kind::Rep { .. } => 2,
            Kind::Port { .. } => 1,
            Kind::Call(_) => 5,
            Kind::Ret => 1,
            Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_) => 0,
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
                Kind::Vector(v) => vector(v),
                Kind::Ret => vec![0xc3],
                Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_) => vec![],
                Kind::Rep { copy } => vec![0xf3, if *copy { 0xa4 } else { 0xaa }],
                Kind::Port { write, .. } => vec![if *write { 0xee } else { 0xec }],
                Kind::Push(r) => stack_op(0x50, *r),
                Kind::Pop(r) => stack_op(0x58, *r),
                Kind::Call(_) => vec![0xe8, 0, 0, 0, 0],
                Kind::Jcc(_, l) | Kind::Jmp(l) => {
                    let (short, long) = match &b.body[i].kind {
                        Kind::Jcc(c, _) => (0x70 | c.code(), vec![0x0f, 0x80 | c.code()]),
                        _ => (0xeb, vec![0xe9]),
                    };
                    let d = at[target(b, l).unwrap()] - at[i + 1];
                    match (wide[i], i8::try_from(d)) {
                        (false, Ok(d)) => vec![short, d as u8],
                        (false, Err(_)) => {
                            wide[i] = true;
                            grew = true;
                            vec![]
                        }
                        (true, _) => [long, i32::try_from(d).unwrap().to_le_bytes().to_vec()].concat(),
                    }
                }
            });
        }
        if !grew {
            return out;
        }
    }
}

/// One block in a linked image.
pub struct Placed {
    pub id: String,
    /// Offset of its first byte.
    pub at: usize,
    /// Bytes per body item.
    pub items: Vec<Vec<u8>>,
}

/// `b` at offset 0, then every block it calls, directly or not, in the order
/// the calls are met, with nothing in between.
pub fn link(b: &Block, callees: &Callees) -> Vec<Placed> {
    let mut blocks = vec![b];
    let mut k = 0;
    while let Some(b) = blocks.get(k).copied() {
        for c in crate::calls::called(b) {
            if !blocks.iter().any(|x| x.name == c) {
                blocks.push(&callees[c].b);
            }
        }
        k += 1;
    }
    place(&blocks)
}
/// These blocks one after the other. They must include every block that they call.
pub fn place(blocks: &[&Block]) -> Vec<Placed> {
    let mut out: Vec<Placed> = vec![];
    let mut at = 0;
    for b in blocks {
        let items = assemble(b);
        let size = items.iter().map(|x| x.len()).sum::<usize>();
        out.push(Placed { id: b.name.clone(), at, items });
        at += size;
    }
    let start = |n: &str| out.iter().find(|p| p.id == n).unwrap().at;
    let mut fixes = vec![];
    for (k, b) in blocks.iter().enumerate() {
        let mut end = out[k].at;
        for (i, it) in b.body.iter().enumerate() {
            end += out[k].items[i].len();
            if let Kind::Call(c) = &it.kind {
                fixes.push((k, i, i32::try_from(start(c) as i64 - end as i64).unwrap()));
            }
        }
    }
    for (k, i, d) in fixes {
        out[k].items[i][1..].copy_from_slice(&d.to_le_bytes());
    }
    out
}
pub fn image(parts: &[Placed]) -> Vec<u8> {
    parts.iter().flat_map(|p| p.items.concat()).collect()
}
