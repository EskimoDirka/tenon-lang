//! The 32-byte registers (SPEC section 16): the model against this CPU, the encodings against
//! two decoders, and programs to accept and to reject.
mod common;
use common::*;
use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use tenon::cabi;
use tenon::check::{check_source, Checked, Level};
use tenon::decode::{decode, Code};
use tenon::encode;
use tenon::interp::{self, Machine, Rng, V};
use tenon::model::{Flags, LOGS, RAX, RSP, XMM0};
use tenon::native::{self, Map, Outcome};
use tenon::solve::Solver;
use tenon::symex;
use tenon::syntax::*;
use tenon::{calls, help};

const GOOD: &str = include_str!("programs/avx2.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}
fn text(v: &Vector) -> String {
    print_kind(&Kind::Vector(*v))
}
/// Online the CPU has AVX2, so there a missing one is a mistake and not a reason to skip.
fn has_avx2() -> bool {
    let yes = std::is_x86_feature_detected!("avx2");
    assert!(yes || std::env::var("CI").is_err(), "the online tests need a CPU with AVX2");
    yes
}

const LANES: [Lanes; 6] = [Lanes::Eq, Lanes::Or, Lanes::And, Lanes::Xor, Lanes::Add, Lanes::Bytes];

/// Every form that has no memory operand, and every address with a few registers.
fn forms() -> Vec<Vector> {
    let xs = XMM0..XMM0 + 16;
    let mut v = vec![Vector::Vzeroupper];
    for a in xs.clone() {
        for b in xs.clone() {
            v.push(Vector::Vpbroadcastb(a, b));
            v.extend(xs.clone().flat_map(|c| LANES.map(|op| Vector::Vlanes(op, a, b, c))));
            // Every number with a few registers, and every register with a few numbers.
            let some = |n: u8| n % 16 == a - XMM0 && n / 16 == b - XMM0 || (a as u32 * 16 + b as u32 + n as u32) % 83 == 0;
            v.extend((1..32).filter(|n| some(n * 8) || some(n * 8 + 3) || some(*n)).flat_map(|n| [Words::Shl, Words::Shr].map(|op| Vector::Vwords(op, a, b, n))));
            v.extend((0..=255).filter(|n| some(*n)).map(|n| Vector::Vwords(Words::Shuffle, a, b, n)));
            v.extend((0..16).map(|n| Vector::Vhalves(a, b, XMM0 + (a + 3 * b + n) % 16, n / 4 << 4 | n % 4)));
        }
        v.extend(regs().map(|r| Vector::Vpmovmskb(r, a)));
    }
    for (n, (base, index, disp)) in addresses().into_iter().enumerate() {
        let m = Mem { size: 32, base, index, disp };
        let x = XMM0 + (n % 16) as u8;
        v.extend([Vector::Vload(x, m), Vector::Vstore(m, x)]);
    }
    v
}

#[test]
fn three_decoders_agree() {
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
    for (n, (v, bytes)) in forms.iter().zip(&code).enumerate() {
        let x = Decoder::new(64, bytes, DecoderOptions::NONE).decode();
        assert!(!x.is_invalid() && x.len() == bytes.len(), "{}: {bytes:02x?}", text(v));
        let mut s = String::new();
        f.format(&x, &mut s);
        assert_eq!(tidy(&s), tidy(&text(v)), "{bytes:02x?}");
        // Our own decoder says the same. Cut short, or with a bit changed, it is not this one.
        let kind = Code::Plain(Kind::Vector(*v));
        assert_eq!(decode(bytes), Some((kind.clone(), bytes.len())), "{}: {bytes:02x?}", text(v));
        assert!(decode(&bytes[..bytes.len() - 1]).is_none_or(|d| d.0 != kind));
        for bit in (0..8 * bytes.len()).filter(|_| n % 7 == 0) {
            let mut wrong = bytes.clone();
            wrong[bit / 8] ^= 1 << (bit % 8);
            assert!(decode(&wrong).is_none_or(|d| d.0 != kind), "{} also reads as {wrong:02x?}", text(v));
        }
    }
    let file = std::env::temp_dir().join(format!("tenon-ymm-{}.bin", std::process::id()));
    std::fs::write(&file, code.concat()).unwrap();
    let args = ["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn"];
    let out = std::process::Command::new("objdump").args(args).arg(&file).output().expect("objdump is needed for this test");
    std::fs::remove_file(&file).unwrap();
    let lines: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().filter_map(|l| Some(tidy(l.split_once(":\t")?.1))).collect();
    assert_eq!(lines.len(), forms.len());
    lines.iter().zip(&forms).for_each(|(l, v)| assert_eq!(*l, tidy(&text(v))));
}

/// What our decoder accepts behind a VEX prefix, iced reads the same way.
#[test]
fn our_decoder_reads_no_more_than_iced() {
    let mut r = Rng(8);
    let mut read = 0;
    for n in 0..3_000_000u32 {
        let mut b: Vec<u8> = (0..12).map(|_| r.next() as u8).collect();
        // Mostly close to what Tenon writes, so that much of it is accepted.
        b[0] = if n % 16 == 0 { 0xc5 } else { 0xc4 };
        if n % 4 != 0 {
            b[1] = b[1] & 0xe0 | if n % 3 == 0 { 2 } else { 1 };
            b[2] &= 0x7f;
            let (op, map) = [(0x6f, 1), (0x7f, 1), (0x74, 1), (0xeb, 1), (0xdb, 1), (0xd7, 1), (0x78, 2), (0x77, 1), (0xef, 1), (0xfe, 1), (0x00, 2), (0x70, 1), (0x72, 1), (0x46, 3)][r.next() as usize % 14];
            b[3] = op;
            if n % 8 != 1 {
                b[1] = b[1] & 0xe0 | map;
            }
            if n % 5 != 0 {
                b[5] &= 0x33;
            }
        }
        let Some((Code::Plain(k), len)) = decode(&b) else { continue };
        read += 1;
        let x = Decoder::new(64, &b, DecoderOptions::NONE).decode();
        assert!(!x.is_invalid() && x.len() == len, "{} {b:02x?}", print_kind(&k));
        let Kind::Vector(v) = k else { panic!("{b:02x?}") };
        assert_eq!(encode::vector(&v), b[..len], "{}", text(&v));
        // And it is a form of the language. Only a mask into `esp` is one for the CPU alone.
        let t = text(&v);
        if t.starts_with("vpmovmskb esp") {
            continue;
        }
        let again = parse(&block("clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))).unwrap_or_else(|e| panic!("{t}: {}", e.msg)).remove(0);
        assert_eq!(again.body[0].kind, Kind::Vector(v));
    }
    assert!(read > 5_000, "{read}");
}

#[test]
fn encodings_stay_fixed() {
    let one = |t: &str| {
        let b = parse(&block("clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))).unwrap().remove(0);
        assert_eq!(print_kind(&b.body[0].kind), t);
        encode::assemble(&b)[0].iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    for (t, want) in [
        ("vmovdqu ymm0, ymmword [rdi + rax]", "c4e17e6f0407"),
        ("vmovdqu ymmword [r13], ymm9", "c4417e7f4d00"),
        ("vmovdqu ymm3, ymmword [r12 + r9*2 + 300]", "c4817e6f9c4c2c010000"),
        ("vpbroadcastb ymm1, xmm1", "c4e27d78c9"),
        ("vpcmpeqb ymm10, ymm2, ymm15", "c4416d74d7"),
        ("vpor ymm3, ymm0, ymm2", "c4e17debda"),
        ("vpand ymm0, ymm8, ymm9", "c4c13ddbc1"),
        ("vpxor ymm9, ymm1, ymm10", "c44175efca"),
        ("vpaddd ymm1, ymm2, ymm3", "c4e16dfecb"),
        ("vpshufb ymm8, ymm7, ymm1", "c4624500c1"),
        ("vpslld ymm1, ymm12, 7", "c4c17572f407"),
        ("vpsrld ymm12, ymm1, 25", "c4e11d72d119"),
        ("vpshufd ymm3, ymm9, 0x4e", "c4c17d70d94e"),
        ("vperm2i128 ymm0, ymm1, ymm2, 0x31", "c4e37546c231"),
        ("vpmovmskb ecx, ymm0", "c4e17dd7c8"),
        ("vpmovmskb r9d, ymm15", "c4417dd7cf"),
        ("vzeroupper", "c5f877"),
    ] {
        assert_eq!(one(t), want, "{t}");
    }
}

// ---- this CPU ----

#[repr(C)]
#[derive(Clone, Copy)]
struct State {
    r: [u64; 16],
    flags: u64,
    y: [[u8; 32]; 16],
}
macro_rules! all_ymm {
    ($a:literal, $b:literal, $c:literal) => {
        concat!(
            $a, "0", $b, "136", $c, "0;", $a, "1", $b, "168", $c, "1;", $a, "2", $b, "200", $c, "2;", $a, "3", $b, "232", $c, "3;",
            $a, "4", $b, "264", $c, "4;", $a, "5", $b, "296", $c, "5;", $a, "6", $b, "328", $c, "6;", $a, "7", $b, "360", $c, "7;",
            $a, "8", $b, "392", $c, "8;", $a, "9", $b, "424", $c, "9;", $a, "10", $b, "456", $c, "10;", $a, "11", $b, "488", $c, "11;",
            $a, "12", $b, "520", $c, "12;", $a, "13", $b, "552", $c, "13;", $a, "14", $b, "584", $c, "14;", $a, "15", $b, "616", $c, "15;",
        )
    };
}
std::arch::global_asm!(
    // tenon_enter_wide(state: rdi, code: rsi), as `tenon_enter` with all of the ymm registers
    ".globl tenon_enter_wide",
    "tenon_enter_wide:",
    "push rbx; push rbp; push r12; push r13; push r14; push r15",
    "push rdi",
    "push rsi",
    "push qword ptr [rdi + 128]",
    "popfq",
    ".macro wide_load n, at, m",
    "vmovdqu ymm\\n, [rdi + \\at]",
    ".endm",
    ".macro wide_store n, at, m",
    "vmovdqu [rdi + \\at], ymm\\n",
    ".endm",
    all_ymm!("wide_load ", ", ", ", "),
    "mov rax, [rdi]; mov rcx, [rdi + 8]; mov rdx, [rdi + 16]; mov rbx, [rdi + 24]",
    "mov rbp, [rdi + 40]; mov rsi, [rdi + 48]; mov r8, [rdi + 64]; mov r9, [rdi + 72]",
    "mov r10, [rdi + 80]; mov r11, [rdi + 88]; mov r12, [rdi + 96]; mov r13, [rdi + 104]",
    "mov r14, [rdi + 112]; mov r15, [rdi + 120]; mov rdi, [rdi + 56]",
    "call [rsp]",
    "pushfq",
    "push rdi",
    "mov rdi, [rsp + 24]",
    all_ymm!("wide_store ", ", ", ", "),
    "mov [rdi], rax; mov [rdi + 8], rcx; mov [rdi + 16], rdx; mov [rdi + 24], rbx",
    "mov [rdi + 40], rbp; mov [rdi + 48], rsi; mov [rdi + 64], r8; mov [rdi + 72], r9",
    "mov [rdi + 80], r10; mov [rdi + 88], r11; mov [rdi + 96], r12; mov [rdi + 104], r13",
    "mov [rdi + 112], r14; mov [rdi + 120], r15",
    "pop rax; mov [rdi + 56], rax",
    "pop rax; mov [rdi + 128], rax",
    "add rsp, 16",
    "pop r15; pop r14; pop r13; pop r12; pop rbp; pop rbx",
    "vzeroupper",
    "cld",
    "ret",
);
extern "C" {
    fn tenon_enter_wide(state: *mut State, code: *const u8);
}

fn random(r: &mut Rng) -> [u8; 32] {
    // Few different bytes, so that some are equal.
    let few = r.next() % 2 == 0;
    std::array::from_fn(|_| if few { [0, 1, 0x7f, 0x80, 0xff][r.next() as usize % 5] } else { r.next() as u8 })
}
fn wide(b: [u8; 32]) -> V {
    V::Wide(u128::from_le_bytes(b[..16].try_into().unwrap()), u128::from_le_bytes(b[16..].try_into().unwrap()))
}

/// All registers in full, the flags and memory after each instruction.
#[test]
fn the_cpu_does_what_the_model_says() {
    if !has_avx2() {
        return;
    }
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
    let mut ran = 0;
    for (v, at) in forms.iter().zip(at) {
        let mem: Vec<u8> = (0..200).map(|_| r.next() as u8).collect();
        let ymm: [[u8; 32]; 16] = std::array::from_fn(|_| random(&mut r));
        let mut m = Machine {
            regs: std::array::from_fn(|k| if k < 16 { V::Int(r.next()) } else { ymm.get(k - 16).map_or(V::Int(0), |y| wide(*y)) }),
            mem: vec![mem.clone()],
            flags: Flags::default(),
            stack: vec![],
            skipped: false,
        };
        if let Vector::Vload(_, a) | Vector::Vstore(a, _) = v {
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
            m.regs[a.base as usize] = V::Ptr(0, (r.next() % 169).wrapping_sub(off));
        }
        let mut real_mem = mem.clone();
        let start = real_mem.as_mut_ptr() as u64;
        let bits = |v: V| match v {
            V::Int(v) => v,
            V::Ptr(_, o) => start.wrapping_add(o),
            _ => unreachable!(),
        };
        let flags = 0x202 | r.next() & 0x8d5;
        let mut real = State { r: std::array::from_fn(|k| bits(m.regs[k])), flags, y: ymm };
        m.vector(v).unwrap_or_else(|e| panic!("{}: test made a bad address {e:?}", text(v)));
        // The model has just checked the address.
        unsafe { tenon_enter_wide(&mut real, map.ptr().add(at)) };
        ran += 1;
        for k in (0..16).filter(|k| *k != RSP as usize) {
            assert_eq!(real.r[k], bits(m.regs[k]), "register {k} in {}", text(v));
        }
        for k in 0..16 {
            match m.regs[k + 16] {
                // The model has given the upper half up. On the CPU it is 0.
                V::Vec(x) => assert_eq!(real.y[k], [x.to_le_bytes(), [0; 16]].concat()[..], "ymm{k} in {}", text(v)),
                w => assert_eq!(wide(real.y[k]), w, "ymm{k} in {}", text(v)),
            }
        }
        assert_eq!(matches!(m.regs[16], V::Vec(_)), *v == Vector::Vzeroupper);
        assert!(real_mem == m.mem[0], "memory in {}", text(v));
        assert_eq!(real.flags & 0x8d5, flags & 0x8d5, "{}", text(v));
    }
    assert!(ran > 13_000, "{ran}");
}

// ---- programs ----

#[test]
fn accepted_programs() {
    let c = check(GOOD);
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
    assert!(c.json.to_string().contains("\"cpu-has-avx2\""));
    for b in c.blocks.iter().filter(|_| has_avx2()) {
        let f = calls::flow_of(b, &[]).ok().unwrap();
        let mut inputs = interp::small_inputs(b);
        inputs.extend(interp::generated(b, 3, 150));
        for i in inputs.iter().filter(|i| interp::allowed(b, &tenon::contract::regions(b), i).is_some()) {
            let want = interp::run(b, &f, i).unwrap().unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
            for end in [true, false] {
                let Outcome::Ret { before, after, mem } = native::run(b, &f.callees, i, end) else { panic!("crashed on {:?}", i.ints) };
                assert_eq!(mem, want.mem, "{} on {:?}", b.name, i.ints);
                for (o, w) in b.outs.iter().zip(&want.outs) {
                    assert_eq!(after.r[o.reg.0 as usize], w.1, "{} on {:?}", b.name, i.ints);
                }
                for r in (XMM0..XMM0 + 16).filter(|r| !b.clobber.contains(r)) {
                    assert_eq!(before.x[(r - XMM0) as usize], after.x[(r - XMM0) as usize]);
                }
            }
        }
    }
}

const COPY: &str = "in rdi = d: &mut [u8; 32] / in rsi = s: &[u8; 32] / clobber xmm0 / stack 0 / cpu avx2 / give forall i in 0..32: d[i] == s[i]";
const WORDS: &str = "in rdi = d: &mut [u32; 8] / in rsi = a: &[u32; 8] / in rdx = b: &[u32; 8] / clobber xmm0, xmm1 / stack 0 / cpu avx2 / give forall i in 0..8: d[i] == $";
const TWO: &str = "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymm1, ymmword [rdx]";
const STORE: &str = "vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret";
const NONE: &str = "clobber none / stack 0 / cpu avx2 / give 0 == 0";

#[test]
fn more_accepted_programs() {
    let callee = "\nblock help\n  clobber none\n  stack 0\n  cpu avx2\n  give 0 == 0\n{\n  vzeroupper\n  ret\n}\n";
    for (why, src) in [
        ("a copy", block(COPY, "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret")),
        (
            "a register xor itself is 0, and no junk or secret",
            block(
                "in rdi = d: &mut [u8; 32] / in rsi = s: &[u8; 32] / clobber rax, xmm0, xmm1, flags / stack 0 / cpu avx2 / give forall i in 0..32: d[i] == 0 / secret s",
                "vpxor ymm1, ymm1, ymm1 / vmovdqu ymm0, ymmword [rsi] / vpxor ymm0, ymm0, ymm0 / vmovdqu ymmword [rdi], ymm0 / vpor ymm1, ymm1, ymm0 / vpmovmskb eax, ymm1 / vzeroupper / test eax, eax / jne @a / @a: / ret",
            ),
        ),
        (
            "sums of 32-bit numbers, written as the scalar ones are",
            block(&WORDS.replace("$", "(a[i] & 0xffffffff) + (b[i] & 0xffffffff) & 0xffffffff"), &format!("{TWO} / vpaddd ymm0, ymm0, ymm1 / {STORE}")),
        ),
        (
            "a rotation",
            block(&WORDS.replace("$", "((a[i] ^ b[i]) * 128 & 0xffffffff) + ((a[i] ^ b[i]) >> 25)"), &format!("{TWO} / vpxor ymm0, ymm0, ymm1 / vpslld ymm1, ymm0, 7 / vpsrld ymm0, ymm0, 25 / vpor ymm0, ymm0, ymm1 / {STORE}")),
        ),
        (
            "two xmm registers joined, whose upper halves are junk",
            block(&WORDS.replace("$", "(if i < 4 then a[i] else b[i - 4])"), &format!("movdqu xmm0, xmmword [rsi] / movdqu xmm1, xmmword [rdx] / vperm2i128 ymm0, ymm0, ymm1, 0x20 / {STORE}")),
        ),
        (
            "one xmm register twice, and the upper half of another",
            block(
                &WORDS.replace("$", "(if i < 4 then a[i + 4] else b[i - 4])"),
                &format!("movdqu xmm1, xmmword [rdx] / vmovdqu ymm0, ymmword [rsi] / vperm2i128 ymm1, ymm1, ymm1, 0x00 / vperm2i128 ymm0, ymm1, ymm0, 0x03 / {STORE}"),
            ),
        ),
        ("each number one place on in its half", block(&WORDS.replace("$", "a[(i & 4) + (i + 1 & 3)]"), &format!("{TWO} / vpshufd ymm0, ymm0, 0x39 / {STORE}"))),
        ("the upper half of `a`, then the lower one of `b`", block(&WORDS.replace("$", "(if i < 4 then a[i + 4] else b[i - 4])"), &format!("{TWO} / vperm2i128 ymm0, ymm0, ymm1, 0x21 / {STORE}"))),
        (
            "sums that change halves and are added to again",
            block(
                &WORDS.replace("give forall", "def low(w) = w & 0xffffffff / give forall").replace("$", "low(low(a[i ^ 4]) + low(b[i ^ 4]) + low(b[i]))"),
                &format!("{TWO} / vpaddd ymm0, ymm0, ymm1 / vperm2i128 ymm0, ymm0, ymm0, 0x01 / vpaddd ymm0, ymm0, ymm1 / {STORE}"),
            ),
        ),
        (
            "bytes picked by other bytes",
            block(
                &WORDS.replace("u32; 8", "u8; 32").replace("0..8", "0..32").replace("$", "(if b[i] >= 128 then 0 else a[(i & 16) + (b[i] & 15)])"),
                &format!("{TWO} / vpshufb ymm0, ymm0, ymm1 / {STORE}"),
            ),
        ),
        (
            "bytes that the block has just written pick others",
            block(
                "in rdi = d: &mut [u8; 32] / in rsi = s: &[u8; 32] / clobber rax, xmm0, xmm1 / stack 0 / cpu avx2 / give forall i in 0..32: d[i] == s[i ^ 7]",
                "mov rax, 0x1020304050607 / mov qword [rdi], rax / mov qword [rdi + 16], rax / mov rax, 0x8090a0b0c0d0e0f / mov qword [rdi + 8], rax / mov qword [rdi + 24], rax / vmovdqu ymm1, ymmword [rdi] / vmovdqu ymm0, ymmword [rsi] / vpshufb ymm0, ymm0, ymm1 / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret",
            ),
        ),
        ("`vzeroupper` may stand anywhere", block(NONE, "vzeroupper / vzeroupper / ret")),
        (
            "the lower half stays, and xmm instructions work again",
            block(COPY, "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / movdqu xmmword [rdi], xmm0 / ret"),
        ),
        ("a ymm register after an xmm one", block(&COPY.replace("xmm0", "xmm0, xmm1"), "movdqu xmm1, xmmword [rsi] / vpbroadcastb ymm0, xmm1 / vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret")),
        ("a call after `vzeroupper`", block(&COPY.replace("stack 0", "stack 8"), "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / call help / ret") + callee),
        (
            "the lower half stays through a loop with `vzeroupper` in it",
            block(
                "in rdi = d: &mut [u8; 16] / clobber rax, xmm1, flags / stack 0 / cpu avx2 / give forall i in 0..16: d[i] == 7",
                "mov eax, 7 / movq xmm1, rax / vpbroadcastb ymm1, xmm1 / xor eax, eax / loop @l / inv rax < 4 / dec 4 - rax / vzeroupper / add rax, 1 / cmp rax, 4 / jb @l / movdqu xmmword [rdi], xmm1 / ret",
            ),
        ),
        (
            "a byte written, then perhaps again through a register, then loaded",
            block(
                "in rdi = d: &mut [u8; 32] / in rsi = e: &mut [u8; 32] / in rcx = i: u64 / clobber xmm0 / stack 0 / cpu avx2 / need i < 32 / give forall k in 0..32: d[k] == (if k == i then 9 else if k == 0 then 7 else old d[k]) / give forall k in 0..32: e[k] == d[k]",
                "mov byte [rdi], 7 / mov byte [rdi + rcx], 9 / vmovdqu ymm0, ymmword [rdi] / vmovdqu ymmword [rsi], ymm0 / vzeroupper / ret",
            ),
        ),
        (
            "halves of a register that has no numbers yet, after sums",
            block(
                "in rdi = d: &mut [u32; 8] / in rsi = a: &[u32; 8] / in rdx = b: &[u32; 8] / clobber xmm0, xmm1 / stack 0 / cpu avx2 / def low(w) = w & 0xffffffff / give forall i in 0..8: d[i] == low(low(b[i & 3]) * 2)",
                "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymm1, ymmword [rdx] / vpaddd ymm0, ymm0, ymm0 / vperm2i128 ymm0, ymm0, ymm1, 0x22 / vpslld ymm0, ymm0, 1 / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret",
            ),
        ),
        (
            "a rotation by a whole byte, whose pieces join in the middle",
            block(
                "in rdi = d: &mut [u32; 8] / in rsi = a: &[u32; 8] / in rdx = b: &[u32; 8] / clobber rax, xmm0, xmm1 / stack 0 / cpu avx2 / def low(w) = w & 0xffffffff / give forall i in 0..8: d[i] == low(low(low(a[i] * 2) * 0x100000001 >> 8) + low(b[i]))",
                "mov rax, 0x407060500030201 / mov qword [rdi], rax / mov rax, 0xc0f0e0d080b0a09 / mov qword [rdi + 8], rax / mov rax, 0x407060500030201 / mov qword [rdi + 16], rax / mov rax, 0xc0f0e0d080b0a09 / mov qword [rdi + 24], rax / vmovdqu ymm0, ymmword [rsi] / vmovdqu ymm1, ymmword [rdi] / vpaddd ymm0, ymm0, ymm0 / vpshufb ymm0, ymm0, ymm1 / vmovdqu ymm1, ymmword [rdx] / vpaddd ymm0, ymm0, ymm1 / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret",
            ),
        ),
        (
            "`wipe`: the upper halves go, and the lower ones are cleared",
            block(&(COPY.replace("clobber xmm0", "clobber rax, xmm0, flags") + " / secret s / wipe"), "vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / xor eax, eax / movq xmm0, rax / ret"),
        ),
    ] {
        let c = check(&src);
        assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{why}: {}", c.json);
    }
}

#[test]
fn rejected_programs() {
    let load = "vmovdqu ymm0, ymmword [rsi]";
    let both = format!("{load} / vmovdqu ymmword [rdi], ymm0");
    let same = "in rdi = a: &[u8; 32] / in rsi = b: &[u8; 32] / out rax = r: u64 / clobber xmm0, xmm1, flags / stack 0 / cpu avx2 / give r <= 1 / give r == 1 => forall i in 0..32: a[i] == b[i]";
    let two = "vmovdqu ymm0, ymmword [rdi] / vmovdqu ymm1, ymmword [rsi]";
    let answer = "vzeroupper / mov eax, 0 / jne @a / mov eax, 1 / @a: / ret";
    let s = |t: &str| t.to_string();
    for (why, head, body, want) in [
        ("no `cpu` line", COPY.replace(" / cpu avx2", ""), format!("{both} / vzeroupper / ret"), "E-CPU"),
        ("no `cpu` line for `vzeroupper`", NONE.replace(" / cpu avx2", ""), s("vzeroupper / ret"), "E-CPU"),
        ("a `cpu` line without need", s(NONE), s("ret"), "E-CPU"),
        ("no `vzeroupper`", s(COPY), format!("{both} / ret"), "E-UPPER"),
        ("`vzeroupper` too early", s(COPY), format!("{load} / vzeroupper / vmovdqu ymmword [rdi], ymm0 / ret"), "E-JUNK"),
        ("a ymm instruction after it", s(COPY), format!("{both} / vzeroupper / {load} / ret"), "E-UPPER"),
        ("on one way only", COPY.replace("xmm0", "xmm0, flags"), format!("{both} / test rdi, rdi / vzeroupper / je @a / {load} / @a: / ret").replace("test rdi, rdi", "cmp byte [rdi], 0"), "E-UPPER"),
        ("on the other way only", COPY.replace("xmm0", "xmm0, flags"), format!("{both} / cmp byte [rdi], 0 / je @a / vzeroupper / @a: / ret"), "E-UPPER"),
        ("an xmm load before it", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / movdqu xmm1, xmmword [rsi] / vzeroupper / ret"), "E-UPPER"),
        ("an xmm store before it", s(COPY), format!("{both} / movdqu xmmword [rdi], xmm0 / vzeroupper / ret"), "E-UPPER"),
        ("`movq` before it", COPY.replace("clobber ", "clobber rax, ").replace("xmm0", "xmm0, xmm1"), format!("{both} / mov eax, 0 / movq xmm1, rax / vzeroupper / ret"), "E-UPPER"),
        ("an xmm mask before it", COPY.replace("clobber ", "clobber rax, "), format!("{both} / pmovmskb eax, xmm0 / vzeroupper / ret"), "E-UPPER"),
        ("junk is stored", s(COPY), s("vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("the upper half of an xmm load is junk", s(COPY), s("movdqu xmm0, xmmword [rsi] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("junk is compared", NONE.replace("none", "xmm3"), s("vpcmpeqb ymm3, ymm3, ymm3 / vzeroupper / ret"), "E-JUNK"),
        ("the second is junk", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vpor ymm1, ymm2, ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("the third is junk", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vpand ymm1, ymm0, ymm2 / vzeroupper / ret"), "E-JUNK"),
        ("junk is added", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vpaddd ymm1, ymm0, ymm2 / vzeroupper / ret"), "E-JUNK"),
        ("junk is shifted", NONE.replace("none", "xmm3"), s("vpslld ymm3, ymm4, 7 / vzeroupper / ret"), "E-JUNK"),
        ("junk is halved", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vperm2i128 ymm1, ymm0, ymm2, 0x01 / vzeroupper / ret"), "E-JUNK"),
        ("the upper half of an xmm load is picked", s(COPY), s("movdqu xmm0, xmmword [rsi] / vperm2i128 ymm0, ymm0, ymm0, 0x10 / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("the same with the other number for it", s(COPY), s("movdqu xmm0, xmmword [rsi] / vperm2i128 ymm0, ymm0, ymm0, 0x30 / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("the junk half of the second is picked", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / movdqu xmm1, xmmword [rsi] / vperm2i128 ymm1, ymm1, ymm0, 0x21 / vzeroupper / ret").replace(&both, load), "E-JUNK"),
        ("the junk half of the third is picked", COPY.replace("xmm0", "xmm0, xmm1"), format!("movdqu xmm1, xmmword [rsi] / {load} / vperm2i128 ymm1, ymm0, ymm1, 0x30 / vzeroupper / ret"), "E-JUNK"),
        ("no half of a whole junk register is picked", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vperm2i128 ymm1, ymm0, ymm2, 0x00 / vzeroupper / ret"), "E-JUNK"),
        ("junk picks bytes", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vpshufb ymm1, ymm0, ymm2 / vzeroupper / ret"), "E-JUNK"),
        ("a mask of junk", NONE.replace("none", "rax"), s("vpmovmskb eax, ymm15 / vzeroupper / ret"), "E-JUNK"),
        ("junk is spread", NONE.replace("none", "xmm3"), s("vpbroadcastb ymm3, xmm4 / vzeroupper / ret"), "E-JUNK"),
        ("known in full on one way only", COPY.replace("xmm0", "xmm0, flags"), format!("cmp byte [rsi], 0 / je @a / {load} / jmp @b / @a: / movdqu xmm0, xmmword [rsi] / @b: / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-JUNK"),
        ("reads past the end", s(COPY), s("vmovdqu ymm0, ymmword [rsi + 1] / vmovdqu ymmword [rdi], ymm0 / vzeroupper / ret"), "E-BOUNDS"),
        ("writes past the end", COPY.replace("d: &mut [u8; 32]", "d: &mut [u8; 31]").replace("0..32", "0..31"), format!("{both} / vzeroupper / ret"), "E-BOUNDS"),
        ("a read-only target", COPY.replace("&mut ", "&"), format!("{both} / vzeroupper / ret"), "E-WRITE"),
        ("the header hides a register", COPY.replace("clobber xmm0", "clobber none"), format!("{both} / vzeroupper / ret"), "E-CLOBBER"),
        ("the header lists one too many", COPY.replace("xmm0", "xmm0, xmm1"), format!("{both} / vzeroupper / ret"), "E-CLOBBER"),
        ("copies 32 bytes of 33", COPY.replace("; 32", "; 33").replace("0..32", "0..33"), format!("{both} / vzeroupper / ret"), "E-GIVE"),
        ("only the first half is compared", s(same), format!("{two} / vpcmpeqb ymm0, ymm0, ymm1 / vpmovmskb eax, ymm0 / and eax, 65535 / cmp eax, 65535 / {answer}"), "E-GIVE"),
        ("some bytes are equal, not all", s(same), format!("{two} / vpcmpeqb ymm0, ymm0, ymm1 / vpmovmskb eax, ymm0 / test eax, eax / {}", answer.replace("jne", "je")), "E-GIVE"),
        ("sums of 32-bit numbers pass nothing on", WORDS.replace("u32; 8", "u64; 4").replace("0..8", "0..4").replace("$", "a[i] + b[i]"), format!("{TWO} / vpaddd ymm0, ymm0, ymm1 / {STORE}"), "E-GIVE"),
        ("rotates the wrong way", WORDS.replace("$", "(a[i] * 128 & 0xffffffff) + (a[i] >> 25)"), format!("{TWO} / vpslld ymm1, ymm0, 25 / vpsrld ymm0, ymm0, 7 / vpor ymm0, ymm0, ymm1 / {STORE}"), "E-GIVE"),
        ("no number crosses the halves", WORDS.replace("$", "a[i + 1 & 7]"), format!("{TWO} / vpshufd ymm0, ymm0, 0x39 / {STORE}"), "E-GIVE"),
        ("the two registers swapped", WORDS.replace("$", "(if i < 4 then a[i + 4] else b[i - 4])"), format!("{TWO} / vperm2i128 ymm0, ymm1, ymm0, 0x21 / {STORE}"), "E-GIVE"),
        (
            "a top bit gives 0, not the byte",
            WORDS.replace("u32; 8", "u8; 32").replace("0..8", "0..32").replace("$", "a[(i & 16) + (b[i] & 15)]"),
            format!("{TWO} / vpshufb ymm0, ymm0, ymm1 / {STORE}"),
            "E-GIVE",
        ),
        ("a shifted secret decides", format!("{same} / secret a"), format!("{two} / vpslld ymm0, ymm0, 7 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"), "E-SECRET"),
        ("half a secret decides", format!("{same} / secret b"), format!("{two} / vperm2i128 ymm0, ymm0, ymm1, 0x20 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"), "E-SECRET"),
        ("compares a register with itself", s(same), format!("{two} / vpcmpeqb ymm0, ymm1, ymm1 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"), "E-GIVE"),
        (
            "`or` where it must be `and`",
            same.replace("; 32", "; 64").replace("0..32", "0..64").replace("xmm1", "xmm1, xmm2, xmm3"),
            format!("{two} / vmovdqu ymm2, ymmword [rdi + 32] / vmovdqu ymm3, ymmword [rsi + 32] / vpcmpeqb ymm0, ymm0, ymm1 / vpcmpeqb ymm2, ymm2, ymm3 / vpor ymm0, ymm0, ymm2 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"),
            "E-GIVE",
        ),
        (
            "a loop forgets what it writes",
            s("in rdi = d: &mut [u8; 32] / clobber rax, xmm1, flags / stack 0 / cpu avx2 / give forall i in 0..32: d[i] == 7"),
            s("mov eax, 7 / movq xmm1, rax / vpbroadcastb ymm1, xmm1 / xor eax, eax / loop @l / inv rax < 4 / dec 4 - rax / vmovdqu ymmword [rdi], ymm1 / vpcmpeqb ymm1, ymm1, ymm1 / add rax, 1 / cmp rax, 4 / jb @l / vzeroupper / ret"),
            "E-GIVE",
        ),
        ("a mask of secrets decides", format!("{same} / secret a"), format!("{two} / vpcmpeqb ymm0, ymm0, ymm1 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"), "E-SECRET"),
        ("the other one is secret", format!("{same} / secret b"), format!("{two} / vpcmpeqb ymm0, ymm0, ymm1 / vpmovmskb eax, ymm0 / cmp eax, -1 / {answer}"), "E-SECRET"),
        ("a stored secret decides", COPY.replace("xmm0", "xmm0, flags") + " / secret s", format!("{both} / vzeroupper / cmp byte [rdi], 0 / je @a / @a: / ret"), "E-SECRET"),
        ("a spread secret decides", s("in rdi = x: u64 / clobber rax, xmm0, flags / stack 0 / cpu avx2 / give 0 == 0 / secret x"), s("movq xmm0, rdi / vpbroadcastb ymm0, xmm0 / vpmovmskb eax, ymm0 / vzeroupper / test eax, eax / je @a / @a: / ret"), "E-SECRET"),
        ("`wipe` with a secret left in the lower half", COPY.to_string() + " / secret s / wipe", format!("{both} / vzeroupper / ret"), "E-SECRET"),
    ] {
        let c = check(&block(&head, &body));
        let codes: Vec<&str> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect();
        assert!(!c.ok && codes.contains(&want), "{why}: {}", c.json);
        assert!(want == "E-GIVE" || c.reports[0].level == Level::None, "{why}: {}", c.json);
    }
}

#[test]
fn calls_pass_the_need_for_a_cpu_on() {
    let leaf = |cpu: &str| format!("\nblock leaf\n  clobber xmm2\n  stack 0\n{cpu}  give 0 == 0\n{{\n  vpbroadcastb ymm2, xmm2\n  vzeroupper\n  ret\n}}\n").replace("vpbroadcastb ymm2, xmm2", "movdqu xmm2, xmmword [rdi]").replace("  clobber", "  in rdi = p: &[u8; 16]\n  clobber");
    let head = "in rdi = p: &[u8; 32] / clobber xmm2, xmm3 / stack 8 / cpu avx2 / give 0 == 0";
    let code = |c: &Checked, k: usize| c.reports[k].problems.first().map(|p| p.d.code);
    let c = check(&(block(head, "call leaf / ret") + &leaf("  cpu avx2\n")).replace("xmm2, xmm3", "xmm2"));
    assert!(c.ok, "{}", c.json);
    let c = check(&(block(&head.replace(" / cpu avx2", ""), "call leaf / ret") + &leaf("  cpu avx2\n")).replace("xmm2, xmm3", "xmm2"));
    assert_eq!((c.ok, code(&c, 0)), (false, Some("E-CPU")), "{}", c.json);
    let c = check(&(block(head, "vmovdqu ymm3, ymmword [rdi] / call leaf / vzeroupper / ret") + &leaf("  cpu avx2\n")));
    assert_eq!((c.ok, code(&c, 0)), (false, Some("E-UPPER")), "{}", c.json);
    // What the callee changes is junk. What it does not name has lost its upper half before the call.
    let copy = "in rdi = p: &mut [u8; 32] / clobber xmm2, xmm3 / stack 8 / cpu avx2 / give forall i in 0..32: p[i] == old p[i]";
    for (x, ok) in [("xmm3", true), ("xmm2", false)] {
        let body = format!("vmovdqu ymm3, ymmword [rdi] / vmovdqu ymm2, ymmword [rdi] / vzeroupper / call leaf / movdqu xmmword [rdi], {x} / ret");
        let c = check(&(block(copy, &body) + &leaf("  cpu avx2\n")));
        assert_eq!(c.ok, ok, "{x}: {}", c.json);
    }
}

#[test]
fn other_forms_do_not_exist() {
    for t in [
        "vmovdqu ymm0, ymm1", "vmovdqu ymm0, xmmword [rdi]", "vmovdqu xmm0, ymmword [rdi]", "vmovdqu xmm0, xmmword [rdi]", "vmovdqu xmmword [rdi], ymm0",
        "vmovdqu ymmword [rdi], xmm0", "movdqu ymm0, ymmword [rdi]", "movdqu xmm0, ymmword [rdi]", "movdqu ymmword [rdi], xmm0", "vmovdqu ymm16, ymmword [rdi]",
        "vmovdqu ymm0, ymmword [ymm1]", "vmovdqa ymm0, ymmword [rdi]", "vpbroadcastb ymm0, ymm1", "vpbroadcastb xmm0, xmm1", "vpbroadcastb ymm0, eax",
        "vpbroadcastb ymm0, byte [rdi]", "vpcmpeqb ymm0, ymm1", "vpcmpeqb xmm0, xmm1, xmm2", "vpcmpeqb ymm0, ymm1, xmm2", "vpcmpeqb ymm0, ymm1, ymmword [rdi]",
        "vpor ymm0, ymm1, ymm2, ymm3", "vpxor ymm0, ymm0", "vpand ymm0, ymm1, rax", "vpmovmskb rax, ymm0", "vpmovmskb esp, ymm0", "vpmovmskb eax, xmm0",
        "pmovmskb eax, ymm0", "pcmpeqb ymm0, ymm1", "vzeroupper ymm0", "vzeroall", "xor ymm0, ymm0", "mov ymm0, ymm1", "push ymm0", "lea rax, ymmword [rdi]",
        "vpxor xmm0, xmm0, xmm0", "vpaddd ymm0, ymm1", "vpaddd ymm0, ymm1, ymmword [rdi]", "vpaddd ymm0, ymm1, 1", "vpaddb ymm0, ymm0, ymm0", "vpshufb ymm0, ymm1, 1",
        "vpslld ymm0, ymm1", "vpslld ymm0, ymm1, 0", "vpslld ymm0, ymm1, 32", "vpslld ymm0, ymm1, ymm2", "vpslld ymm0, 7", "vpslld xmm0, xmm1, 7", "vpsrld ymm0, ymm1, 263",
        "vpsrld ymm0, ymm1, -1", "vpslld ymmword [rdi], ymm1, 7", "vpshufd ymm0, ymm1, 256", "vpshufd ymm0, ymmword [rdi], 0x4e", "vpshufd ymm0, ymm1",
        "vperm2i128 ymm0, ymm1, 0x20", "vperm2i128 ymm0, ymm1, ymm2", "vperm2i128 ymm0, ymm1, ymm2, 0x08", "vperm2i128 ymm0, ymm1, ymm2, 0x80", "vperm2i128 ymm0, ymm1, ymm2, 0x24",
        "vperm2i128 ymm0, ymm1, ymm2, 0x120", "vperm2i128 xmm0, xmm1, xmm2, 0x20", "movq ymm0, rax", "mov ymmword [rdi], 0", "cmp ymmword [rdi], 0",
    ] {
        let Err(e) = parse(&block("in rdi = d: &mut [u8; 64] / clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))) else { panic!("{t}") };
        assert!(["E-INSTR", "E-PARSE"].contains(&e.code), "{t}: {}", e.msg);
    }
    for h in ["in ymm0 = x: u64", "in ymm0 = x: &[u8; 4]", "out ymm0 = x: u64", "give ymm0 == 0", "need ymm0 == 0", "in rax = ymm0: u64", "in rax = ymmword: u64", "cpu avx", "cpu", "cpu avx2, avx", "cpu avx2 / cpu avx2"] {
        let src = block(&format!("{h} / clobber none / stack 0 / give 0 == 0"), "ret");
        assert!(!check(&src).ok, "{h}");
    }
    let c = check(&block(&COPY.replace("xmm0", "ymm0"), "ret"));
    assert!(!c.ok && c.json.to_string().contains("clobber lists `xmm0`"), "{}", c.json);
    // The line has one place.
    let c = check(&block("clobber none / stack 0 / give 0 == 0 / cpu avx2", "ret"));
    assert!(!c.ok && c.json.to_string().contains("E-CANON"), "{}", c.json);
}

/// What the walk asks, looked at directly: test runs find most wrong programs first.
#[test]
fn every_question_is_asked() {
    let head = "in rdi = d: &mut [u8; 64] / in rsi = k: u64 / clobber xmm0 / stack 0 / cpu avx2 / give 0 == 0";
    let b = parse(&block(head, "vmovdqu ymm0, ymmword [rdi + rsi] / vmovdqu ymmword [rdi + rsi + 1], ymm0 / vzeroupper / ret")).unwrap().remove(0);
    let f = calls::flow_of(&b, &[]).ok().unwrap();
    let obs = symex::run(&b, &f, &symex::entry(&b)).unwrap();
    let asked: Vec<(&str, Option<u8>)> = obs.iter().filter(|o| o.l0 && o.d.code != "E-CLOBBER").map(|o| (o.d.code, o.access.as_ref().map(|a| a.size))).collect();
    assert_eq!(asked, [("E-BOUNDS", Some(32)), ("E-BOUNDS", Some(32))]);
}

/// A run holds all 32 bytes to a `live` line, in both directions.
#[test]
fn runs_know_what_is_live() {
    for (body, at) in [("vmovdqu ymm0, ymmword [rdi]", 0), ("vmovdqu ymm0, ymmword [rsi] / vmovdqu ymmword [rdi], ymm0", 1)] {
        for (k, live) in [(0, false), (9, false), (31, false), (32, true)] {
            let head = format!("in rdi = d: &mut [u8; 33] / in rsi = s: &[u8; 32] / clobber xmm0 / stack 0 / cpu avx2 / live d[k]: k != {k} / give 0 == 0");
            let b = parse(&block(&head, &format!("{body} / vzeroupper / ret"))).unwrap().remove(0);
            let f = calls::flow_of(&b, &[]).ok().unwrap();
            match interp::run(&b, &f, &interp::Input { ints: vec![], mem: vec![vec![1; 33], vec![2; 32]] }).unwrap() {
                Ok(_) => assert!(live, "{k} in {body}"),
                Err(e) => assert_eq!((live, e.code, e.line), (false, "E-LIVE", b.body[at].line), "{k} in {body}"),
            }
        }
    }
}

/// What a loop forgets, looked at directly for the same reason.
#[test]
fn loops_know_what_they_write() {
    let head = "in rdi = d: &mut [u8; 32] / in rsi = s: &[u8; 32] / clobber rax, rcx, xmm0, xmm1, flags / stack 0 / cpu avx2 / give 0 == 0 / loose d";
    let looped = |x: &str| {
        let start = "xor eax, eax / movq xmm0, rax / vpbroadcastb ymm0, xmm0 / vpor ymm1, ymm0, ymm0 / mov ecx, 1";
        let body = format!("{start} / loop @l / inv rax < 4 / dec 4 - rax / {x} / add rax, 1 / cmp rax, 4 / jb @l / vzeroupper / ret");
        let b = parse(&block(head, &body)).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).ok().unwrap();
        let info = f.loops.iter().flatten().next().unwrap();
        (info.regs.iter().copied().collect::<Vec<_>>(), info.regions.iter().copied().collect::<Vec<_>>())
    };
    for (x, regs, regions) in [
        ("vmovdqu ymmword [rdi], ymm0", vec![RAX], vec![0]),
        ("vmovdqu ymm1, ymmword [rsi]", vec![0, 17], vec![]),
        ("vpbroadcastb ymm0, xmm1", vec![0, 16], vec![]),
        ("vpor ymm1, ymm0, ymm0", vec![0, 17], vec![]),
        ("vpand ymm0, ymm1, ymm1", vec![0, 16], vec![]),
        ("vpcmpeqb ymm0, ymm1, ymm0", vec![0, 16], vec![]),
        ("vpslld ymm1, ymm0, 7", vec![0, 17], vec![]),
        ("vperm2i128 ymm1, ymm0, ymm0, 0x01", vec![0, 17], vec![]),
        ("vpmovmskb ecx, ymm1", vec![0, 1], vec![]),
        ("vzeroupper", vec![0], vec![]),
    ] {
        assert_eq!(looped(x), (regs, regions), "{x}");
    }
}

/// What the walk knows after a loop, also looked at directly.
#[test]
fn a_loop_forgets_vectors() {
    let head = "in rdi = d: &mut [u8; 32] / clobber rax, rcx, xmm0, xmm1, xmm2, flags / stack 0 / cpu avx2 / give 0 == 0 / loose d";
    let state = |inside: &str| {
        let start = "mov eax, 7 / movq xmm0, rax / vpbroadcastb ymm0, xmm0 / vpor ymm1, ymm0, ymm0 / xor eax, eax";
        let body = format!("{start} / loop @l / inv rax < 4 / dec 4 - rax / {inside} / add rax, 1 / cmp rax, 4 / jb @l / vzeroupper / ret");
        let b = parse(&block(head, &body)).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).ok().unwrap();
        let at = b.body.iter().position(|i| matches!(i.kind, Kind::Loop { .. })).unwrap() + 1;
        let (ways, _) = symex::arrivals(&b, &f, &symex::entry(&b), at).unwrap();
        assert_eq!(ways.len(), 1);
        [ways[0].regs[16], ways[0].regs[17]]
    };
    let seven = tenon::term::bv(8, 7);
    let all = symex::Val::Wide([seven; 32].into());
    let [a, b] = state("vpor ymm1, ymm1, ymm0");
    assert_eq!(a, all);
    let symex::Val::Wide(b) = b else { panic!("{b:?}") };
    assert!(b.bytes.iter().enumerate().all(|(k, x)| *x != seven && !b.bytes[..k].contains(x)), "each byte is unknown, and on its own");
    // With `vzeroupper` in the loop, only the lower halves outlast it.
    assert_eq!(state("vzeroupper"), [symex::Val::Vec([seven; 16]); 2]);
}

/// Runs of the model and the walk agree, also where only a part of a register is known.
#[test]
fn runs_stay_within_the_walk() {
    let head = "in rdi = d: &mut [u8; 64] / in rsi = k: u64 / clobber rcx, xmm0, xmm1, xmm2 / stack 0 / cpu avx2 / need k <= 32 / give 0 == 0 / loose d";
    let parts = [
        "vmovdqu ymm0, ymmword [rdi + rsi]", "vmovdqu ymmword [rdi + rsi], ymm1", "vpbroadcastb ymm2, xmm0", "vpcmpeqb ymm1, ymm0, ymm2", "vpor ymm2, ymm1, ymm0",
        "vpand ymm0, ymm2, ymm1", "vpmovmskb ecx, ymm1", "vmovdqu ymmword [rdi], ymm2",
        "vpxor ymm0, ymm0, ymm2", "vpaddd ymm1, ymm2, ymm0", "vpshufb ymm2, ymm1, ymm0", "vpslld ymm1, ymm0, 12", "vpsrld ymm0, ymm2, 25", "vpshufd ymm2, ymm0, 0x93",
        "vperm2i128 ymm1, ymm0, ymm2, 0x21", "vpxor ymm0, ymm0, ymm0", "vpcmpeqb ymm2, ymm2, ymm0", "vmovdqu ymm1, ymmword [rdi]",
    ];
    let mut r = Rng(77);
    let mut sv = Solver::new().unwrap();
    for _ in 0..25 {
        let some: Vec<&str> = (0..8).map(|_| parts[r.next() as usize % parts.len()]).collect();
        let body = format!("vmovdqu ymm0, ymmword [rdi] / vmovdqu ymm1, ymmword [rdi + 32] / vpor ymm2, ymm0, ymm1 / {} / vpmovmskb ecx, ymm0 / vzeroupper / ret", some.join(" / "));
        let b = parse(&block(head, &body)).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).unwrap_or_else(|e| panic!("{body}: {}", e[0].msg));
        let bytes: Vec<u8> = (0..64).map(|_| [0, 1, 128, 255][r.next() as usize % 4]).collect();
        let input = interp::Input { ints: vec![("k".into(), r.next() % 33)], mem: vec![bytes] };
        let end = interp::run(&b, &f, &input).unwrap().unwrap();
        // The walk ends in one state. With the input put in, the solver must find the same bytes.
        let e = symex::entry(&b);
        let at = b.body.len() - 1;
        let (ways, _) = symex::arrivals(&b, &f, &e, at).unwrap();
        let mut facts = ways[0].facts.clone();
        let mut want = vec![];
        let (tenon::symex::Val::Int(k), mem) = (e.regs[6], e.mem[0]) else { unreachable!() };
        use tenon::term::*;
        facts.push(symex::Fact::new(tenon::contract::Formula::plain(eq(k, b64(input.ints[0].1)))));
        for (i, v) in input.mem[0].iter().enumerate() {
            facts.push(symex::Fact::new(tenon::contract::Formula::plain(eq(sel(mem, b64(i as u64)), bv(8, *v as u64)))));
            want.push(eq(sel(ways[0].mem[0], b64(i as u64)), bv(8, end.mem[0][i] as u64)));
        }
        for (v, t) in end.regs.iter().zip(&ways[0].regs).skip(16).take(3) {
            let (V::Vec(v), symex::Val::Vec(t)) = (v, t) else { panic!("the upper halves are still there") };
            want.extend(t.iter().zip(v.to_le_bytes()).map(|(t, b)| eq(*t, bv(8, b as u64))));
        }
        let all = want.into_iter().fold(bool(true), conj);
        assert_eq!(sv.prove(&facts, false, &tenon::contract::Formula::plain(all), &[], &[]), tenon::solve::Verdict::Proved, "{body}");
    }
}

#[test]
fn the_reports_say_what_it_needs() {
    assert!(!check(&block("clobber none / stack 0 / give 0 == 0", "ret")).json.to_string().contains("avx2"));
    let h = cabi::header(&parse(&block(COPY, "vzeroupper / ret")).unwrap());
    assert!(h.contains("  cpu avx2\n") && h.contains("if (!(__builtin_cpu_supports(\"avx2\"))) TENON_FAIL(\"t\", \"cpu avx2\");"), "{h}");
}

/// The chapter names every instruction, and agents who write everyday code see no more of it than one line.
#[test]
fn the_chapter() {
    let text = help::help("avx2").unwrap();
    for n in ["vmovdqu", "vpbroadcastb", "vpcmpeqb", "vpor", "vpand", "vpxor", "vpaddd", "vpslld", "vpsrld", "vpshufd", "vpshufb", "vperm2i128", "vpmovmskb", "vzeroupper"] {
        assert!(text.lines().any(|l| l.starts_with("| `") && l.split(" | ").next().unwrap().contains(&format!("`{n}`"))), "{n}");
    }
    assert!(help::help("vectors").unwrap().contains("`tenon help avx2`") && !help::help("").unwrap().contains("avx2"));
    let program = text.split("```tenon\n").nth(1).unwrap().split("```").next().unwrap();
    assert!(GOOD.starts_with(program));
    let c = check(&program.replace("  vzeroupper\n", ""));
    assert_eq!(c.reports[0].problems[0].d.code, "E-UPPER");
    assert_eq!(LOGS as usize, 32);
}
