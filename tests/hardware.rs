//! The instruction model against this CPU: all registers, the four modelled
//! flags and memory, for every form. Agreement on tried inputs, not a proof.
mod common;
use common::*;
use tenon::encode::encode;
use tenon::interp::{no_vectors, Machine, Rng, V};
use tenon::model::{Flags, Op, ALL_FLAGS, RDX, RSP};
use tenon::native::{call, Map, Regs};
use tenon::syntax::*;
use tenon::term;

const EDGE: [u64; 16] = [
    0,
    1,
    2,
    0x7f,
    0x80,
    0xff,
    0x7fff,
    0x8000,
    0xffff,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ff80,
    u64::MAX,
];
const FLAGS: [(&str, u64); 4] = [("cf", 1), ("zf", 1 << 6), ("sf", 1 << 7), ("of", 1 << 11)];

fn value(r: &mut Rng) -> u64 {
    match r.next() % 3 {
        0 => r.next(),
        _ => EDGE[(r.next() % 16) as usize],
    }
}
fn flags(bits: u64) -> Flags {
    let f = |i: usize| Some(term::bool(bits & FLAGS[i].1 != 0));
    Flags { cf: f(0), zf: f(1), sf: f(2), of: f(3) }
}

/// Code for many instructions, each followed by `ret`.
struct Batch {
    map: Map,
    at: Vec<usize>,
}
fn batch(forms: &[Ins]) -> Batch {
    let (mut code, mut at) = (vec![], vec![]);
    for i in forms {
        at.push(code.len());
        code.extend(encode(i));
        code.push(0xc3);
    }
    Batch { map: Map::code(&code), at }
}

/// Run one instruction both ways. `mem` is region 0; `base` points into it.
fn compare(i: &Ins, code: *const u8, regs: [u64; 16], fl: u64, base: Option<(u8, u64)>, mem: &[u8]) {
    let mut real_mem = mem.to_vec();
    let start = real_mem.as_mut_ptr() as u64;
    let mut m = Machine { regs: no_vectors(regs.map(V::Int)), mem: vec![mem.to_vec()], flags: flags(fl), stack: vec![], skipped: false };
    let mut real = Regs { r: regs, flags: 0x202 | fl, ..Default::default() };
    if let Some((b, off)) = base {
        m.regs[b as usize] = V::Ptr(0, off);
        real.r[b as usize] = start.wrapping_add(off);
    }
    m.step(i).unwrap_or_else(|e| panic!("{}: test made a bad address {e:?}", print_ins(i)));
    // Every address was just checked against the region by the model.
    unsafe { call(&mut real, code) };
    let say = || format!("{} with {regs:x?} flags {fl:x}", print_ins(i));
    for r in (0..16).filter(|r| *r != RSP as usize) {
        let want = match m.regs[r] {
            V::Int(v) => v,
            V::Ptr(_, o) => start.wrapping_add(o),
            V::Vec(_) | V::Wide(..) => unreachable!(),
        };
        assert_eq!(real.r[r], want, "{} in {}", tenon::model::REGS[r], say());
    }
    assert!(real_mem == m.mem[0], "memory in {}", say());
    let f = m.flags;
    for ((n, bit), t) in FLAGS.iter().zip([f.cf, f.zf, f.sf, f.of]) {
        if let Some(t) = t {
            assert_eq!(real.flags & bit != 0, term::as_bool(t).unwrap(), "{n} in {}", say());
        }
    }
    // What the flow analysis calls known is what the model computes.
    let pointer = i.op.sets_flags() && matches!(i.dst, Opnd::Reg((d, _)) if base.is_some_and(|b| b.0 == d));
    assert_eq!(f.known(), if pointer { 0 } else { i.op.flags_after(ALL_FLAGS) }, "{}", say());
}

fn random_flags(r: &mut Rng) -> u64 {
    r.next() & FLAGS.iter().map(|f| f.1).sum::<u64>()
}

#[test]
fn register_forms() {
    let forms = reg_forms();
    let b = batch(&forms);
    let mut r = Rng(11);
    let mut n = 0;
    for (i, at) in forms.iter().zip(&b.at) {
        for _ in 0..24 {
            let mut regs = [0; 16].map(|_: u64| value(&mut r));
            if let (Op::Div, Opnd::Reg((s, _))) = (i.op, i.src) {
                // What the checker asks for before it lets a `div` through.
                regs[RDX as usize] = 0;
                if s == RDX {
                    continue;
                }
                regs[s as usize] = regs[s as usize].max(1);
            }
            compare(i, unsafe { b.map.ptr().add(*at) }, regs, random_flags(&mut r), None, &[]);
            n += 1;
        }
    }
    println!("{} register forms, {n} comparisons", forms.len());
}

#[test]
fn every_pair_of_bytes() {
    let forms: Vec<Ins> = ALU.iter().map(|op| Ins { op: *op, dst: Opnd::Reg((0, 8)), src: Opnd::Reg((1, 8)) }).collect();
    let b = batch(&forms);
    for (i, at) in forms.iter().zip(&b.at) {
        for x in 0..65536u64 {
            let mut regs = [0; 16];
            (regs[0], regs[1]) = (x & 255, x >> 8);
            compare(i, unsafe { b.map.ptr().add(*at) }, regs, x & 1, None, &[]);
            compare(i, unsafe { b.map.ptr().add(*at) }, regs, !x & 1, None, &[]);
        }
    }
}

/// Every byte value and every count.
#[test]
fn every_byte_and_count() {
    let r = Opnd::Reg((6, 8));
    let mut forms: Vec<Ins> = [Op::Neg, Op::Not].map(|op| Ins { op, dst: r, src: r }).to_vec();
    for op in SHIFTS {
        forms.extend((1..8).map(|k| Ins { op, dst: r, src: Opnd::Imm(k) }));
    }
    let b = batch(&forms);
    for (i, at) in forms.iter().zip(&b.at) {
        for x in 0..256u64 {
            for fl in [0, FLAGS.iter().map(|f| f.1).sum()] {
                let mut regs = [0; 16];
                regs[6] = 0x1100 | x;
                compare(i, unsafe { b.map.ptr().add(*at) }, regs, fl, None, &[]);
            }
        }
    }
}

/// `lea` on plain numbers.
#[test]
fn address_arithmetic() {
    let mut r = Rng(14);
    for (k, (base, index, disp)) in addresses().into_iter().enumerate() {
        let src = Opnd::Mem(Mem { size: 8, base, index, disp });
        let i = Ins { op: Op::Lea, dst: Opnd::Reg(([0, 5, 9, 12][k % 4], 64)), src };
        let b = batch(&[i]);
        let regs = [0; 16].map(|_: u64| value(&mut r));
        compare(&i, b.map.ptr(), regs, random_flags(&mut r), None, &[]);
    }
}

#[test]
fn memory_forms() {
    let mut r = Rng(12);
    let (mut n, mut count) = (0, 0);
    for (k, (base, index, disp)) in addresses().into_iter().enumerate() {
        if index.is_some_and(|i| i.0 == base) {
            continue; // a pointer is never an index
        }
        let data = [(k % 16) as u8, (k / 16 % 16) as u8].into_iter().filter(|d| *d != RSP && *d != base);
        let forms = mem_forms(base, index, disp, data);
        let b = batch(&forms);
        count += forms.len();
        for (i, at) in forms.iter().zip(&b.at) {
            for _ in 0..2 {
                let mut regs = [0; 16].map(|_: u64| value(&mut r));
                let mem: Vec<u8> = (0..64).map(|_| r.next() as u8).collect();
                let Opnd::Mem(m) = (if let Opnd::Mem(_) = i.dst { i.dst } else { i.src }) else { unreachable!() };
                // Aim at a random legal offset, including both ends.
                let aim = r.next() % (64 - m.size as u64 + 1);
                let mut off = aim.wrapping_sub(disp as u64);
                if let Some((x, s)) = index {
                    // Any index works, because addresses wrap; the base makes up the difference.
                    regs[x as usize] = value(&mut r);
                    off = off.wrapping_sub(regs[x as usize].wrapping_mul(s as u64));
                }
                compare(i, unsafe { b.map.ptr().add(*at) }, regs, random_flags(&mut r), Some((base, off)), &mem);
                n += 1;
            }
        }
    }
    println!("{count} memory forms, {n} comparisons");
}

#[test]
fn pointer_moves() {
    let mut r = Rng(13);
    for b in regs() {
        for o in regs().filter(|o| *o != b) {
            let (rb, ro) = (Opnd::Reg((b, 64)), Opnd::Reg((o, 64)));
            let forms = [Ins { op: Op::Mov, dst: ro, src: rb }, Ins { op: Op::Add, dst: rb, src: ro }];
            let c = batch(&forms);
            for (i, at) in forms.iter().zip(&c.at) {
                let regs = [0; 16].map(|_: u64| value(&mut r));
                compare(i, unsafe { c.map.ptr().add(*at) }, regs, 0, Some((b, 8)), &[0; 16]);
            }
        }
    }
}

/// Each condition, every flag combination, short and long jumps.
#[test]
fn jumps() {
    for c in ["je", "jne", "jb", "jae", "jbe", "ja", "jl", "jge", "jle", "jg", "jmp"] {
        for pad in [0, 40] {
            // Code after `jmp` needs another way in.
            let (first, extra) = if c == "jmp" { ("  je @on\n", "@on:\n") } else { ("", "") };
            let filler = "  mov edx, 5\n".repeat(pad);
            let src = format!(
                "block j\n  clobber rcx, rdx\n  stack 0\n  give 0 == 0\n{{\n{first}  {c} @yes\n{extra}  mov ecx, 1\n{filler}@yes:\n  ret\n}}\n"
            );
            let b = parse(&src).unwrap().remove(0);
            let bytes = tenon::encode::assemble(&b);
            let at = (c == "jmp") as usize;
            assert_eq!(bytes[at].len(), if pad == 0 { 2 } else { 6 - at });
            let map = Map::code(&bytes.concat());
            for k in 0..16u64 {
                let fl = FLAGS.iter().enumerate().map(|(i, f)| f.1 * (k >> i & 1)).sum::<u64>();
                let mut regs = Regs { flags: 0x202 | fl, ..Default::default() };
                unsafe { call(&mut regs, map.ptr()) };
                let Kind::Jcc(cond, _) = b.body[0].kind else { unreachable!() };
                // With `jmp`, the leading `je` skips over it.
                let want = term::as_bool(tenon::model::taken(cond, &flags(fl))).unwrap() != (c == "jmp");
                assert_eq!(regs.r[1] == 0, want, "{c} with flags {fl:x}");
            }
        }
    }
}
