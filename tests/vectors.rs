//! Vector registers and `bsf` (SPEC section 11): the model against this CPU, the
//! encodings against two decoders, and programs to accept and to reject.
mod common;
use common::*;
use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use tenon::check::{check_source, Checked, Level};
use tenon::encode;
use tenon::interp::{self, Machine, Rng, V};
use tenon::model::{self, Flags, Op, RSP, XMM0};
use tenon::native::{self, call, Map, Outcome, Regs};
use tenon::contract::Formula;
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::syntax::*;
use tenon::term::{self, *};
use tenon::{calls, symex};

const GOOD: &str = include_str!("programs/vectors.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}

/// Every form that has no memory operand, and every address with a few registers.
fn forms() -> Vec<Vector> {
    let xs = XMM0..XMM0 + 16;
    let mut v = vec![];
    for a in xs.clone() {
        for b in xs.clone() {
            v.extend([Vector::Punpcklqdq(a, b), Vector::Pcmpeqb(a, b)]);
        }
        v.extend(regs().flat_map(|r| [Vector::Movq(a, r), Vector::Pmovmskb(r, a)]));
    }
    for (n, (base, index, disp)) in addresses().into_iter().enumerate() {
        let m = Mem { size: 16, base, index, disp };
        let x = XMM0 + (n % 16) as u8;
        v.extend([Vector::Load(x, m), Vector::Store(m, x)]);
    }
    v
}
fn text(v: &Vector) -> String {
    print_kind(&Kind::Vector(*v))
}

#[test]
fn two_decoders_agree() {
    let mut f = IntelFormatter::new();
    let o = f.options_mut();
    o.set_hex_prefix("0x");
    o.set_hex_suffix("");
    o.set_uppercase_hex(false);
    o.set_space_after_operand_separator(true);
    o.set_leading_zeros(false);
    o.set_memory_size_options(iced_x86::MemorySizeOptions::Always);
    // Displacements are compared as decimal numbers.
    let tidy = |t: &str| {
        let t = t.to_lowercase().replace("ptr ", "").replace("*1", "").replace(", ", ",").replace(' ', "").replace("+0x0]", "]");
        let mut out = String::new();
        for p in t.split_inclusive(['[', ']', '+', ',', '*']) {
            let (body, end) = p.split_at(p.len() - p.ends_with(['[', ']', '+', ',', '*']) as usize);
            match body.strip_prefix("0x") {
                Some(h) => out += &u64::from_str_radix(h, 16).unwrap().to_string(),
                None => out += body,
            }
            out += end;
        }
        out
    };
    let forms = forms();
    let code: Vec<Vec<u8>> = forms.iter().map(encode::vector).collect();
    for (v, bytes) in forms.iter().zip(&code) {
        let x = Decoder::new(64, bytes, DecoderOptions::NONE).decode();
        assert!(!x.is_invalid() && x.len() == bytes.len(), "{}: {bytes:02x?}", text(v));
        let mut s = String::new();
        f.format(&x, &mut s);
        assert_eq!(tidy(&s), tidy(&text(v)), "{bytes:02x?}");
    }
    let file = std::env::temp_dir().join(format!("tenon-vec-{}.bin", std::process::id()));
    std::fs::write(&file, code.concat()).unwrap();
    let args = ["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn"];
    let out = std::process::Command::new("objdump").args(args).arg(&file).output().expect("objdump is needed for this test");
    std::fs::remove_file(&file).unwrap();
    let lines: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().filter_map(|l| Some(tidy(l.split_once(":\t")?.1))).collect();
    assert_eq!(lines.len(), forms.len());
    lines.iter().zip(&forms).for_each(|(l, v)| assert_eq!(*l, tidy(&text(v))));
}

#[test]
fn encodings_stay_fixed() {
    let one = |t: &str| {
        let b = parse(&block("clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))).unwrap().remove(0);
        assert_eq!(print_kind(&b.body[0].kind), t);
        encode::assemble(&b)[0].iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    for (t, want) in [
        ("movdqu xmm0, xmmword [rdi + rax]", "f30f6f0407"),
        ("movdqu xmmword [r13], xmm9", "f3450f7f4d00"),
        ("movdqu xmm3, xmmword [r12 + r9*2 + 300]", "f3430f6f9c4c2c010000"),
        ("movq xmm1, rcx", "66480f6ec9"),
        ("movq xmm12, r8", "664d0f6ee0"),
        ("punpcklqdq xmm1, xmm1", "660f6cc9"),
        ("pcmpeqb xmm10, xmm2", "66440f74d2"),
        ("pmovmskb ecx, xmm0", "660fd7c8"),
        ("pmovmskb r9d, xmm15", "66450fd7cf"),
        ("bsf ecx, ecx", "0fbcc9"),
        ("bsf r9, rax", "4c0fbcc8"),
    ] {
        assert_eq!(one(t), want, "{t}");
    }
}

fn random(r: &mut Rng) -> u128 {
    // Few different bytes, so that some are equal.
    let few = r.next() % 2 == 0;
    u128::from_le_bytes(std::array::from_fn(|_| if few { [0, 1, 0x7f, 0x80, 0xff][r.next() as usize % 5] } else { r.next() as u8 }))
}

/// All registers of both kinds, the flags and memory after each instruction.
#[test]
fn the_cpu_does_what_the_model_says() {
    let mut r = Rng(5);
    let forms = forms();
    let mut at = vec![];
    let mut code = vec![];
    for v in &forms {
        at.push(code.len());
        code.extend(encode::vector(v));
        code.push(0xc3);
    }
    let map = Map::code(&code);
    for (v, at) in forms.iter().zip(at) {
        for _ in 0..4 {
            let mem: Vec<u8> = (0..200).map(|_| r.next() as u8).collect();
            let mut m = Machine {
                regs: std::array::from_fn(|k| if k < 16 { V::Int(r.next()) } else { V::Vec(random(&mut r)) }),
                mem: vec![mem.clone()],
                flags: Flags::default(),
                stack: vec![],
                skipped: false,
            };
            let mut place = r.next() % 185;
            if let Vector::Load(_, a) | Vector::Store(a, _) = v {
                let mut off = a.disp as u64;
                if let Some((i, s)) = a.index {
                    // A base that is its own index holds one address, which is no number.
                    if i == a.base {
                        continue;
                    }
                    let n = r.next() % 1000;
                    m.regs[i as usize] = V::Int(n);
                    off += n * s as u64;
                }
                place = place.wrapping_sub(off);
                m.regs[a.base as usize] = V::Ptr(0, place);
            }
            let mut real_mem = mem.clone();
            let start = real_mem.as_mut_ptr() as u64;
            let bits = |v: V| match v {
                V::Int(v) => v,
                V::Ptr(_, o) => start.wrapping_add(o),
                V::Vec(_) | V::Wide(..) => unreachable!(),
            };
            let wide = |v: V| if let V::Vec(x) = v { x } else { unreachable!() };
            let flags = 0x202 | r.next() & 0x8d5;
            let mut real = Regs { r: std::array::from_fn(|k| bits(m.regs[k])), flags, x: std::array::from_fn(|k| wide(m.regs[k + 16])) };
            m.vector(v).unwrap_or_else(|e| panic!("{}: test made a bad address {e:?}", text(v)));
            // The model has just checked the address.
            unsafe { call(&mut real, map.ptr().add(at)) };
            for k in (0..16).filter(|k| *k != RSP as usize) {
                assert_eq!(real.r[k], bits(m.regs[k]), "{} in {}", model::REGS[k], text(v));
            }
            for k in 0..16 {
                assert_eq!(real.x[k], wide(m.regs[k + 16]), "xmm{k} in {}", text(v));
            }
            assert!(real_mem == m.mem[0], "memory in {}", text(v));
            assert_eq!(real.flags & 0x8d5, flags & 0x8d5, "{}", text(v));
        }
    }
}

/// `bsf` on this CPU, in the model, and in the claims that the solver gets.
#[test]
fn the_lowest_bit() {
    let mut r = Rng(9);
    for (d, s, w) in [(1u8, 1u8, 32u8), (9, 0, 32), (0, 14, 64), (12, 12, 64)] {
        let i = Ins { op: Op::Bsf, dst: Opnd::Reg((d, w)), src: Opnd::Reg((s, w)) };
        let mut code = encode::encode(&i);
        code.push(0xc3);
        let map = Map::code(&code);
        let mask = term::mask(w);
        let values = (0..w as u64).flat_map(|k| [1 << k, mask << k & mask, r.next() << k & mask | 1 << k]).collect::<Vec<u64>>();
        for v in values {
            let mut real = Regs { flags: 0x202, ..Default::default() };
            real.r[s as usize] = v | r.next() & !mask;
            unsafe { call(&mut real, map.ptr()) };
            let want = real.r[d as usize];
            let out = model::exec(Op::Bsf, None, bv(w, v), &Flags::default());
            assert_eq!(term::as_const(out.val.unwrap()), Some(want), "{v:x}");
            assert_eq!(out.flags.known(), 0);
            for x in 0..w as u64 + 3 {
                let all = model::is_first_bit(bv(w, x), bv(w, v)).into_iter().all(|t| term::as_bool(t).unwrap());
                assert_eq!(all, x == want, "{x} for {v:x}");
            }
        }
    }
}

#[test]
fn accepted_programs() {
    let c = check(GOOD);
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
    for b in &c.blocks {
        let f = calls::flow_of(b, &[]).ok().unwrap();
        let mut inputs = interp::small_inputs(b);
        inputs.extend(interp::generated(b, 3, 150));
        for i in &inputs {
            let want = interp::run(b, &f, i).unwrap().unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
            for end in [true, false] {
                let Outcome::Ret { before, after, mem } = native::run(b, &f.callees, i, end) else { panic!("crashed on {:?}", i.ints) };
                assert_eq!(mem, want.mem, "{} on {:?}", b.name, i.ints);
                for o in &b.outs {
                    assert_eq!(after.r[o.reg.0 as usize], want.outs[0].1, "{} on {:?}", b.name, i.ints);
                }
                for r in (XMM0..XMM0 + 16).filter(|r| !b.clobber.contains(r)) {
                    assert_eq!(before.x[(r - XMM0) as usize], after.x[(r - XMM0) as usize]);
                }
            }
        }
    }
}

#[test]
fn more_accepted_programs() {
    for (why, head, body) in [
        (
            "sixteen bytes, wide elements",
            "in rdi = d: &mut [u64; 2] / in rsi = s: &[u64; 2] / clobber xmm8 / stack 0 / give d[0] == s[0] / give d[1] == s[1]",
            "movdqu xmm8, xmmword [rsi] / movdqu xmmword [rdi], xmm8 / ret",
        ),
        (
            "a fill, and a register that is known on both ways in",
            "in rdi = d: &mut [u8; 16] / in rsi = k: u64 / clobber rax, xmm0, flags / stack 0 / give forall i in 0..16: d[i] == (if k == 0 then 0 else 255)",
            "xor eax, eax / movq xmm0, rax / punpcklqdq xmm0, xmm0 / test rsi, rsi / je @store / pcmpeqb xmm0, xmm0 / @store: / movdqu xmmword [rdi], xmm0 / ret",
        ),
        (
            "a register that the loop does not write stays known",
            "in rdi = d: &mut [u8; 32] / clobber rax, xmm1, flags / stack 0 / give forall i in 0..32: d[i] == 0",
            "xor eax, eax / movq xmm1, rax / loop @l / inv rax <= 16 / inv rax & 15 == 0 / inv forall i in 0..rax: d[i] == 0 / dec 32 - rax / movdqu xmmword [rdi + rax], xmm1 / add rax, 16 / cmp rax, 16 / jbe @l / ret",
        ),
        (
            "the lowest bit of a word",
            "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x != 0 / give r < 64 / give (x >> r) & 1 == 1 / give forall k in 0..r: (x >> k) & 1 == 0",
            "bsf rax, rdi / ret",
        ),
    ] {
        let c = check(&block(head, body));
        assert!(c.ok && c.reports[0].level == Level::Proven, "{why}: {}", c.json);
    }
}

#[test]
fn rejected_programs() {
    let none = "clobber none / stack 0 / give 0 == 0";
    let copy = "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; n] / in rdx = n: u64 / clobber xmm0 / stack 0 / give 0 == 0 / loose d";
    let set = "in rdi = d: &mut [u8; 16] / in sil = v: u8 / clobber rax, rcx, xmm0, flags / stack 0 / give forall i in 0..16: d[i] == v";
    let spread = "movzx eax, sil / mov rcx, 0x101010101010101 / imul rax, rcx / movq xmm0, rax";
    let same = "in rdi = a: &[u8; 16] / in rsi = b: &[u8; 16] / out rax = r: u64 / clobber xmm0, xmm1, flags / stack 0 / give r <= 1 / give r == 1 => (forall i in 0..16: a[i] == b[i])";
    let two = "movdqu xmm0, xmmword [rdi] / movdqu xmm1, xmmword [rsi]";
    for (why, head, body, want) in [
        ("reads past the end", format!("{copy} / need n >= 15"), "movdqu xmm0, xmmword [rsi] / ret".to_string(), "E-BOUNDS"),
        ("writes past the end", format!("{copy} / need n >= 16"), "movdqu xmm0, xmmword [rsi] / movdqu xmmword [rdi + 1], xmm0 / ret".into(), "E-BOUNDS"),
        ("a read-only target", copy.replace("&mut ", "&").replace(" / loose d", "") + " / need n >= 16", "movdqu xmm0, xmmword [rsi] / movdqu xmmword [rdi], xmm0 / ret".into(), "E-WRITE"),
        ("junk is stored", format!("{copy} / need n >= 16").replace("xmm0", "none"), "movdqu xmmword [rdi], xmm0 / ret".into(), "E-JUNK"),
        ("junk is compared", none.replace("none", "xmm3"), "pcmpeqb xmm3, xmm3 / ret".into(), "E-JUNK"),
        ("half of it is junk", none.replace("none", "rax, xmm3, flags"), "xor eax, eax / movq xmm3, rax / punpcklqdq xmm3, xmm4 / ret".into(), "E-JUNK"),
        ("a mask of junk", none.replace("none", "rax"), "pmovmskb eax, xmm15 / ret".into(), "E-JUNK"),
        ("junk moved in", none.replace("none", "xmm0"), "movq xmm0, rbx / ret".into(), "E-JUNK"),
        ("a pointer moved in", copy.into(), "movq xmm0, rdi / ret".into(), "E-PTR"),
        ("known on one way only", format!("{copy} / need n >= 16").replace("xmm0", "xmm0, flags"), "test rdx, rdx / je @a / movdqu xmm0, xmmword [rsi] / @a: / movdqu xmmword [rdi], xmm0 / ret".into(), "E-JUNK"),
        ("the header hides a register", format!("{copy} / need n >= 16").replace("xmm0", "none"), "movdqu xmm0, xmmword [rsi] / ret".into(), "E-CLOBBER"),
        ("the header lists one too many", format!("{copy} / need n >= 16").replace("xmm0", "xmm0, xmm1"), "movdqu xmm0, xmmword [rsi] / ret".into(), "E-CLOBBER"),
        ("the upper half is 0", set.into(), format!("{spread} / movdqu xmmword [rdi], xmm0 / ret"), "E-GIVE"),
        ("compares eight bytes only", same.into(), format!("xor eax, eax / {two} / punpcklqdq xmm0, xmm0 / punpcklqdq xmm1, xmm1 / pcmpeqb xmm0, xmm1 / pmovmskb eax, xmm0 / cmp eax, 65535 / mov eax, 0 / jne @a / mov eax, 1 / @a: / ret"), "E-GIVE"),
        ("some bytes are equal, not all", same.into(), format!("{two} / pcmpeqb xmm0, xmm1 / pmovmskb eax, xmm0 / test eax, eax / mov eax, 0 / je @a / mov eax, 1 / @a: / ret"), "E-GIVE"),
        ("bsf of 0", "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / give r < 64".into(), "bsf rax, rdi / ret".into(), "E-JUNK"),
        ("bsf leaves the flags unknown", "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x != 0 / give r < 64".into(), "bsf rax, rdi / je @a / @a: / ret".into(), "E-FLAG"),
        ("the lowest bit is not the highest", "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x != 0 / give x >> r <= 1".into(), "bsf rax, rdi / ret".into(), "E-GIVE"),
        (
            "a loop forgets what it writes",
            "in rdi = d: &mut [u8; 32] / clobber rax, xmm1, flags / stack 0 / give forall i in 0..32: d[i] == 0".into(),
            "xor eax, eax / movq xmm1, rax / loop @l / inv rax <= 16 / inv rax & 15 == 0 / inv forall i in 0..rax: d[i] == 0 / dec 32 - rax / movdqu xmmword [rdi + rax], xmm1 / pcmpeqb xmm1, xmm1 / add rax, 16 / cmp rax, 16 / jbe @l / ret".into(),
            "E-INV",
        ),
        (
            "a loop forgets the region it stores to",
            "in rdi = d: &mut [u8; 16] / clobber rax, xmm1, flags / stack 0 / give d[0] == old d[0]".into(),
            "xor eax, eax / movq xmm1, rax / loop @l / inv rax < 2 / dec 2 - rax / movdqu xmmword [rdi], xmm1 / add rax, 1 / cmp rax, 2 / jb @l / ret".into(),
            "E-GIVE",
        ),
        ("a mask of secrets decides", format!("{same} / secret a"), format!("{two} / pcmpeqb xmm0, xmm1 / pmovmskb eax, xmm0 / test eax, eax / mov eax, 0 / je @a / mov eax, 0 / @a: / ret"), "E-SECRET"),
        ("the other one is secret", format!("{same} / secret b"), format!("{two} / pcmpeqb xmm0, xmm1 / pmovmskb eax, xmm0 / test eax, eax / mov eax, 0 / je @a / mov eax, 0 / @a: / ret"), "E-SECRET"),
        ("a stored secret decides", format!("{copy} / need n >= 16 / secret s").replace("xmm0", "xmm0, flags"), "movdqu xmm0, xmmword [rsi] / movdqu xmmword [rdi], xmm0 / cmp byte [rdi], 0 / je @a / @a: / ret".into(), "E-SECRET"),
        ("a secret moved in decides", "in rdi = x: u64 / clobber rax, xmm0, xmm1, flags / stack 0 / give 0 == 0 / secret x".into(), "xor eax, eax / movq xmm1, rax / movq xmm0, rdi / punpcklqdq xmm1, xmm0 / pmovmskb eax, xmm1 / test eax, eax / je @a / @a: / ret".into(), "E-SECRET"),
        ("bsf of a secret", "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x != 0 / give r < 64 / secret x".into(), "bsf rax, rdi / ret".into(), "E-SECRET"),
        ("a secret address", "in rdi = d: &[u8; 32] / in rsi = k: u64 / clobber xmm0 / stack 0 / need k <= 16 / give 0 == 0 / secret k".into(), "movdqu xmm0, xmmword [rdi + rsi] / ret".into(), "E-SECRET"),
    ] {
        let c = check(&block(&head, &body));
        let codes: Vec<&str> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect();
        assert!(!c.ok && codes.contains(&want), "{why}: {}", c.json);
        assert!(["E-GIVE", "E-INV"].contains(&want) || c.reports[0].level == Level::None, "{why}: {}", c.json);
    }
}

/// A caller cannot rely on what a callee may change, and can on what it may not.
#[test]
fn calls() {
    let callee = "\nblock clear_two\n  clobber rax, xmm2, flags\n  stack 0\n  give 0 == 0\n{\n  xor eax, eax\n  movq xmm2, rax\n  ret\n}\n";
    let head = "in rdi = d: &mut [u8; 16] / in rsi = s: &[u8; 16] / clobber rax, xmmA, xmm2, flags / stack 8 / give forall i in 0..16: d[i] == s[i]";
    let body = "movdqu xmmA, xmmword [rsi] / call clear_two / movdqu xmmword [rdi], xmmA / ret";
    let c = check(&(block(&head.replace("xmmA", "xmm1"), &body.replace("xmmA", "xmm1")) + callee));
    assert!(c.ok, "{}", c.json);
    let c = check(&(block(&head.replace("xmmA, ", ""), &body.replace("xmmA", "xmm2")) + callee));
    assert!(!c.ok && c.reports[0].problems[0].d.code == "E-JUNK", "{}", c.json);
}

#[test]
fn other_forms_do_not_exist() {
    for t in [
        "movdqu xmm0, xmm1", "movdqu xmm0, qword [rdi]", "movdqu xmm16, xmmword [rdi]", "movdqu xmm0, xmmword [xmm1]", "movdqa xmm0, xmmword [rdi]",
        "movq rax, xmm0", "movq xmm0, eax", "movq xmm0, xmm1", "movq xmm0, rsp", "movq xmm0, qword [rdi]", "movq rax, rcx",
        "punpcklqdq xmm0, xmmword [rdi]", "pcmpeqb xmm0, xmmword [rdi]", "pcmpeqb xmm0, rax", "pcmpeqb xmm0", "pcmpeqb xmm0, xmm1, xmm2",
        "pmovmskb rax, xmm0", "pmovmskb esp, xmm0", "pmovmskb xmm0, eax", "xor xmm0, xmm0", "mov xmm0, xmm1", "mov rax, xmm0", "push xmm0", "cmp byte [xmm0], 0",
        "mov xmmword [rdi], 0", "lea rax, xmmword [rdi]", "bsf ax, cx", "bsf rax, ecx", "bsf rax, qword [rdi]", "bsf rax, 1", "add xmm01, xmm1", "bsf rsp",
    ] {
        let Err(e) = parse(&block("in rdi = d: &mut [u8; 64] / clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))) else { panic!("{t}") };
        assert!(["E-INSTR", "E-PARSE"].contains(&e.code), "{t}: {}", e.msg);
    }
    // Only `clobber` names a vector register in a header, and no contract line does.
    for h in ["in xmm0 = x: u64", "in xmm0 = x: &[u8; 4]", "out xmm0 = x: u64", "give xmm0 == 0", "need xmm0 == 0", "in rax = xmm0: u64"] {
        let src = block(&format!("{h} / clobber none / stack 0 / give 0 == 0"), "ret");
        assert!(!check(&src).ok, "{h}");
    }
    let c = check(&block("clobber rax, flags / stack 0 / give 0 == 0", "xor eax, eax / loop @l / inv xmm0 == 0 / dec 2 - rax / add rax, 1 / cmp rax, 2 / jb @l / ret"));
    assert!(!c.ok && c.json.to_string().contains("cannot name a vector register"), "{}", c.json);
}

/// What the walk asks, looked at directly: test runs find most wrong programs first.
#[test]
fn every_question_is_asked() {
    let head = "in rdi = d: &mut [u8; 64] / in rsi = k: u64 / clobber rax, rcx, xmm0, flags / stack 0 / give 0 == 0";
    let b = parse(&block(head, "movdqu xmm0, xmmword [rdi + rsi] / movdqu xmmword [rdi + rsi + 1], xmm0 / pmovmskb eax, xmm0 / bsf ecx, eax / ret")).unwrap().remove(0);
    let f = calls::flow_of(&b, &[]).ok().unwrap();
    let obs = symex::run(&b, &f, &symex::entry(&b)).unwrap();
    let asked: Vec<(&str, Option<u8>)> = obs.iter().filter(|o| o.l0 && o.d.code != "E-CLOBBER").map(|o| (o.d.code, o.access.as_ref().map(|a| a.size))).collect();
    assert_eq!(asked, [("E-BOUNDS", Some(16)), ("E-BOUNDS", Some(16)), ("E-JUNK", None)]);
}

/// The chapter names every instruction, and starting agents see where it is.
#[test]
fn the_chapter() {
    let text = tenon::help::help("vectors").unwrap();
    for n in ["movdqu", "movq", "punpcklqdq", "pcmpeqb", "pmovmskb", "bsf"] {
        assert!(text.contains(&format!("| `{n}` |")), "{n}");
    }
    assert!(tenon::help::help("").unwrap().contains("Vectors: `tenon help vectors`"));
}

/// Claims that the solver gets in pieces, asked without the test runs that would
/// show a false one first.
#[test]
fn claims_in_pieces() {
    let mut sv = Solver::new().unwrap();
    // The bytes below `p` are 7, and so are the 32 that were read from there.
    let (p, t, a) = (var(64), var(64), arr_var());
    let at = |k: u64| add(p, b64(k));
    let seven = |i: T| eq(sel(a, i), bv(8, 7));
    let cands: Vec<T> = (0..32).map(at).collect();
    let mut ask = |missing: Option<u64>, before: bool, len: u64| {
        let mut facts = vec![Fact::new(Formula::plain(ult(p, b64(1000))))];
        if before {
            facts.push(Fact::new(Formula { vars: vec![t], m: implies(ult(t, p), seven(t)), idx: vec![t] }));
        }
        let read = (0..32).filter(|k| Some(*k) != missing);
        facts.extend(read.map(|k| Fact { vector: true, ..Fact::new(Formula::plain(seven(at(k)))) }));
        let all = Formula { vars: vec![t], m: implies(ult(t, at(len)), seven(t)), idx: vec![t] };
        sv.prove(&facts, false, &all, &cands, &[]) == Verdict::Proved
    };
    assert!(ask(None, true, 32));
    for k in [0, 1, 17, 31] {
        assert!(!ask(Some(k), true, 32), "byte {k} is not known");
    }
    assert!(!ask(None, false, 32), "the bytes before are not known");
    assert!(!ask(None, true, 33), "one more than was read");

    // `r` is the place of the lowest bit of `b`.
    let (r, b) = (var(32), var(32));
    let first = model::is_first_bit(r, b).into_iter().enumerate();
    let facts: Vec<Fact> = first.map(|(n, f)| Fact { small: (n == 0).then_some((r, 32)), ..Fact::new(Formula::plain(f)) }).collect();
    let bit = |k: u8| eq(ext(k, k, b), bv(1, 1));
    let is = |k: u64| eq(r, bv(32, k));
    let mut ask = |claim: T| sv.prove(&facts, false, &Formula::plain(claim), &[], &[]) == Verdict::Proved;
    assert!(ask(ult(r, bv(32, 32))));
    for k in [0, 1, 20, 31] {
        assert!(ask(implies(is(k as u64), bit(k))));
        assert!(!ask(not(is(k as u64))), "{k} is possible");
        assert!(!ask(implies(bit(k), is(k as u64))) || k == 0, "a lower bit can be 1 too");
    }
}

/// A copy with 64 bytes per pass. The questions follow the bytes written, not also those read.
#[test]
fn long_copies() {
    let step = |at: &str| {
        let line = |k: usize| match k { 0 => format!("[X + {at}]"), _ => format!("[X + {at} + {}]", 16 * k) };
        let load = (0..4).map(|k| format!("movdqu xmm{k}, xmmword {}", line(k).replace('X', "rsi")));
        let store = (0..4).map(|k| format!("movdqu xmmword {}, xmm{k}", line(k).replace('X', "rdi")));
        load.chain(store).collect::<Vec<_>>().join(" / ")
    };
    let head = "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; n] / in rdx = n: u64 / clobber rcx, rdx, xmm0, xmm1, xmm2, xmm3, flags / stack 0 / need n > 64 / give forall i in 0..n: d[i] == s[i]";
    let loops = "xor ecx, ecx / loop @l / inv rdx == n - 64 / inv rcx < n - 64 / inv forall i in 0..rcx: d[i] == s[i] / inv forall i in n - 64..n: d[i] == s[i] / dec n - rcx";
    let good = block(head, &format!("sub rdx, 64 / {} / {loops} / {} / add rcx, 64 / cmp rcx, rdx / jb @l / ret", step("rdx"), step("rcx")));
    let mut sv = Solver::new().unwrap();
    let c = check_source(&good, &mut sv);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    // By the bytes read first, it would be 362 instead of 294, and 17 times as long.
    assert!(sv.queries < 330, "{} questions", sv.queries);
    for (from, to) in [("xmmword [rdi + rcx + 32], xmm2", "xmmword [rdi + rcx + 32], xmm1"), ("add rcx, 64", "add rcx, 65"), ("[rsi + rdx + 48]", "[rsi + rdx + 47]")] {
        assert_eq!(good.matches(from).count(), 1);
        let c = check(&good.replace(from, to));
        assert!(!c.ok && c.reports[0].problems.iter().any(|p| p.d.code == "E-INV"), "{to}: {}", c.json);
    }
    // With one more pass at `n - 64`, the last bytes are written twice when `n` is a multiple of 64.
    let same = good.replace("need n > 64", "need n >= 64").replace("inv rcx < n - 64", "inv rcx <= n - 64").replace("jb @l", "jbe @l");
    let c = check(&same);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
}

/// One written byte that is wrong settles a claim. The bytes read are then not asked about,
/// but the values of `bsf` are, since the byte may need them.
#[test]
fn a_wrong_byte_is_enough() {
    let (p, t, d, src, r) = (var(64), var(64), arr_var(), arr_var(), var(32));
    let at = |k: u64| add(p, b64(k));
    let ask = |wrong: Option<u64>, small: bool, inside: bool| {
        let mut sv = Solver::new().unwrap();
        let from = |k: u64| at(if Some(k) == wrong { k + 1 } else { k });
        let m = (0..32).fold(d, |m, k| store(m, at(k), sel(src, from(k))));
        // The bytes from `p` to `p + 32` come from `src`. Those read lie elsewhere.
        let same = eq(sel(m, t), sel(src, t));
        let mut now = if inside { implies(ult(sub(t, p), b64(32)), same) } else { same };
        let mut facts = vec![Fact { vector: true, ..Fact::new(Formula::plain(ult(p, b64(1000)))) }];
        if small {
            now = conj(now, ult(r, bv(32, 32)));
            facts.push(Fact { small: Some((r, 32)), ..Fact::new(Formula::plain(ult(r, bv(32, 32)))) });
        }
        let read: Vec<T> = (0..32).map(|k| at(1000 + k)).collect();
        let v = sv.prove(&facts, false, &Formula { vars: vec![t], m: now, idx: vec![t] }, &read, &[]);
        (v == Verdict::Proved, sv.queries)
    };
    let questions = |wrong, small| ask(wrong, small, true);
    assert!(questions(None, false).0 && questions(None, true).0);
    // All other places, the wrong byte with few facts and with all, and then the whole claim, for an example.
    assert_eq!(questions(Some(3), false), (false, 4));
    // A claim about more than was written fails before the 32 bytes are asked about.
    assert_eq!(ask(None, false, false), (false, 2));
    // Five to find the wrong byte, and more.
    let (proved, asked) = questions(Some(3), true);
    assert!(!proved && asked > 5, "{asked}");
}

/// What a loop forgets, looked at directly for the same reason.
#[test]
fn loops_know_what_they_write() {
    let head = "in rdi = d: &mut [u8; 16] / in rsi = s: &[u8; 16] / clobber rax, rcx, xmm0, xmm1, flags / stack 0 / give 0 == 0";
    let looped = |x: &str| {
        let start = "xor eax, eax / movq xmm0, rax / movq xmm1, rax / mov ecx, 1";
        let body = format!("{start} / loop @l / inv rax < 4 / dec 4 - rax / {x} / add rax, 1 / cmp rax, 4 / jb @l / ret");
        let b = parse(&block(head, &body)).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).ok().unwrap();
        let info = f.loops.iter().flatten().next().unwrap();
        (info.regs.iter().copied().collect::<Vec<_>>(), info.regions.iter().copied().collect::<Vec<_>>())
    };
    for (x, regs, regions) in [
        ("movdqu xmmword [rdi], xmm0", vec![0], vec![0]),
        ("movdqu xmm1, xmmword [rsi]", vec![0, 17], vec![]),
        ("movq xmm0, rcx", vec![0, 16], vec![]),
        ("punpcklqdq xmm1, xmm0", vec![0, 17], vec![]),
        ("pcmpeqb xmm0, xmm1", vec![0, 16], vec![]),
        ("pmovmskb ecx, xmm1", vec![0, 1], vec![]),
        ("bsf ecx, ecx", vec![0, 1], vec![]),
    ] {
        assert_eq!(looped(x), (regs, regions), "{x}");
    }
}

/// A lane missing from the load facts is known only through a quantified
/// promise. The quick question cannot prove it. The full question must.
#[test]
fn vector_lane_needs_a_quantified_fact() {
    let (a, t) = (arr_var(), var(64));
    let at = |i| eq(sel(a, i), bv(8, 7));
    let bytes: Vec<_> = (0..32).map(b64).collect();
    let mut facts: Vec<_> = bytes.iter().copied().filter(|&i| i != b64(17))
        .map(|i| Fact { vector: true, ..Fact::new(Formula::plain(at(i))) }).collect();
    let goal = Formula { vars: vec![t], m: implies(ult(t, b64(32)), at(t)), idx: vec![t] };
    let proved = |facts: &[Fact], l0| {
        let mut sv = Solver::new().unwrap();
        let result = sv.prove(facts, l0, &goal, &bytes, &[]) == Verdict::Proved;
        (result, sv.queries)
    };
    assert!(!proved(&facts, false).0);
    facts.push(Fact::new(Formula { vars: vec![t], m: implies(eq(t, b64(17)), at(t)), idx: vec![t] }));
    // One question for the rest, one per byte, and a retry for byte 17.
    assert_eq!(proved(&facts, false), (true, 34));
    assert!(!proved(&facts, true).0, "memory contents cannot prove safety");
}

/// A partial last group still needs every byte. Byte 17 can also be
/// supplied by a quantified fact, which requires falling back.
#[test]
fn grouped_vector_proofs_cover_every_lane() {
    let (a, t, r) = (arr_var(), var(64), var(64));
    let seven = |i| eq(sel(a, i), bv(8, 7));
    let bytes: Vec<_> = (0..19).map(b64).collect();
    let bound = Fact { small: Some((r, 19)), ..Fact::new(Formula::plain(ult(r, b64(19)))) };
    let goal = Formula { vars: vec![t], m: implies(ule(t, r), seven(t)), idx: vec![t] };
    let check = |missing: Option<usize>, supplied: u64| {
        let mut facts = vec![bound.clone(), Fact::new(Formula {
            vars: vec![t], m: implies(eq(t, b64(supplied)), seven(t)), idx: vec![t],
        })];
        for (k, &i) in bytes.iter().enumerate() {
            if Some(k) != missing {
                facts.push(Fact { vector: true, ..Fact::new(Formula::plain(seven(i))) });
            }
        }
        let mut sv = Solver::new().unwrap();
        let v = sv.prove(&facts, false, &goal, &bytes, &[]);
        (v == Verdict::Proved, sv.queries)
    };
    // One for all other positions and five groups of at most four.
    assert_eq!(check(None, 19), (true, 6));
    for k in [0, 3, 4, 16, 17, 18] {
        assert!(!check(Some(k), 19).0, "missing byte {k}");
    }
    // The failed final group adds three individual checks and one full retry.
    assert_eq!(check(Some(17), 17), (true, 10));
    let mut sv = Solver::new().unwrap();
    assert_eq!(sv.prove(&[bound], false, &Formula::plain(ule(r, b64(18))), &[], &[]), Verdict::Proved);
    assert_eq!(sv.queries, 1, "the bound needs no enumeration");
}

#[test]
fn grouped_vector_proofs_find_nested_loads_across_groups() {
    let (a, t, r) = (arr_var(), var(64), var(64));
    let bytes: Vec<_> = (0..17).map(b64).collect();
    let goal = Formula {
        vars: vec![t], m: implies(ule(t, r), eq(sel(a, t), bv(8, 7))), idx: vec![t],
    };
    let mut facts = vec![
        Fact { small: Some((r, 17)), ..Fact::new(Formula::plain(ult(r, b64(17)))) },
        Fact::new(Formula { vars: vec![t], m: implies(eq(t, b64(17)), eq(sel(a, t), bv(8, 7))), idx: vec![t] }),
    ];
    let vector = |m| Fact { vector: true, ..Fact::new(Formula::plain(m)) };
    for &i in &bytes {
        let load = var(8);
        facts.push(vector(eq(load, sel(a, i))));
        facts.push(vector(implies(ule(i, r), eq(load, bv(8, 7)))));
    }
    let mut sv = Solver::new().unwrap();
    assert_eq!(sv.prove(&facts, false, &goal, &bytes, &[]), Verdict::Proved);
    assert_eq!(sv.queries, 6, "no individual retry, including the last partial group");
}

/// A claim about all elements is split at the bytes just written. If it is false for the other places, it is
/// false, so it is not asked again as a whole, and the values shown are those of that piece.
#[test]
fn false_elsewhere_settles_the_claim() {
    let (a, t, n) = (arr_var(), var(64), var(64));
    let seven = |m, i| eq(sel(m, i), bv(8, 7));
    let below = |m| Formula { vars: vec![t], m: implies(ult(t, n), seven(m, t)), idx: vec![t] };
    let written = |wrong: u64| (0..16).fold(a, |m, k| store(m, b64(k), bv(8, if k == wrong { 8 } else { 7 })));
    let past = Fact::new(Formula { vars: vec![t], m: implies(conj(ule(b64(16), t), ult(t, n)), seven(a, t)), idx: vec![t] });
    let ask = |facts: &[Fact], m| {
        let mut sv = Solver::new().unwrap();
        (sv.prove(facts, false, &below(m), &[], &[n]), sv.queries)
    };
    let all = [past.clone()];
    assert_eq!(ask(&all, written(16)).0, Verdict::Proved);
    // Nothing is known past the bytes written: few facts, then all.
    let (v, asked) = ask(&[], written(16));
    let Verdict::Refuted(at) = v else { panic!("{v:?}") };
    assert!(at[0] > 16 && asked <= 2, "n = {at:?}, {asked} questions");
    // One wrong byte, the first, one in the middle and the last.
    for k in [0, 5, 15] {
        let (v, asked) = ask(&all, written(k));
        let Verdict::Refuted(at) = v else { panic!("{v:?}") };
        assert!(at[0] > k, "n = {at:?}, byte {k}, {asked} questions");
    }
}

/// Bytes moved by `rep movsb` and then loaded again. What is known about `d[i]` is a fact about `s[i + 8]`, which is
/// tried for the claim as a whole, but not for a single byte that was loaded. So a byte that fails does not
/// settle the claim. Found by the reviewer of D124, whose first version refused the right programs here.
#[test]
fn a_byte_that_fails_does_not_settle_the_claim() {
    let program = |known: &str, end: &str| {
        let head = "block t\n  in rdi = d: &mut [u8; n]\n  in rsi = s: &[u8; m]\n  in rdx = n: u64\n  in rcx = m: u64\n  clobber rcx, rsi, rdi, r8, xmm0, xmm1, flags\n  stack 0\n";
        let need = format!("  need n >= 40\n  need n <= 1000\n  need m >= 8\n  need n <= m - 8\n  need forall i in {known}..m: s[i] == 7\n  give forall i in 0..n: d[i] == 7\n");
        format!("{head}{need}{{\n  mov r8, rdi\n  add rsi, 8\n  mov rcx, rdx\n  rep movsb\n{end}  ret\n}}\n")
    };
    let load = "  movdqu xmm0, xmmword [r8]\n  movdqu xmm1, xmmword [r8 + 16]\n";
    let store = "  movdqu xmm0, xmmword [r8 + 1]\n  movdqu xmm1, xmmword [r8 + 17]\n  movdqu xmmword [r8 + 2], xmm0\n";
    for end in [load, store] {
        let c = check_source(&program("0", end), &mut Solver::new().unwrap());
        assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
        // The first byte that is copied may be another one.
        let c = check_source(&program("9", end), &mut Solver::new().unwrap());
        assert!(!c.ok && c.reports[0].problems.iter().any(|p| p.d.code == "E-GIVE"), "{}", c.json);
    }
}
