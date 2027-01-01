//! The instructions of `cpu sha` (SPEC section 17): the model against this CPU, the encodings against three decoders,
//! and programs to accept and to reject.
use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use tenon::check::{check_source, Checked, Level};
use tenon::decode::{decode, Code};
use tenon::interp::{Machine, Rng, V};
use tenon::model::{Flags, RSP, XMM0};
use tenon::native::{call, Map, Regs};
use tenon::contract::{elem_off, Formula};
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::syntax::*;
use tenon::term::{add, all, and, arr_var, b64, bv, eq, ext, implies, load, not, store_n, sub, ult, var, T};
use tenon::{cabi, encode, help};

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
/// Every pair of registers, and every number with two pairs.
fn forms() -> Vec<Vector> {
    let xs = XMM0..XMM0 + 16;
    let mut v = vec![];
    for a in xs.clone() {
        for b in xs.clone() {
            v.extend([Four::Add, Four::Bytes, Four::Rounds, Four::Msg1, Four::Msg2].map(|op| Vector::Four(op, a, b)));
            v.extend([Vector::Shuffle(a, b, 0x0e), Vector::Along(a, b, 4)]);
        }
    }
    for (a, b) in [(1, 12), (9, 9)] {
        v.extend((0..=255).map(|n| Vector::Shuffle(XMM0 + a, XMM0 + b, n)));
        v.extend((1..=15).map(|n| Vector::Along(XMM0 + a, XMM0 + b, n)));
    }
    v
}

#[test]
fn three_decoders_agree() {
    let mut f = IntelFormatter::new();
    f.options_mut().set_space_after_operand_separator(true);
    // Numbers in decimal, and the third operand of the rounds left out, as some decoders do.
    let tidy = |t: &str| {
        let mut t = t.to_lowercase().replace(' ', "");
        if t.contains("rnds2") && t.matches(',').count() == 2 {
            t.truncate(t.len() - ",xmm0".len());
        }
        let (front, n) = t.rsplit_once(',').unwrap();
        let hex = n.strip_prefix("0x").or(n.strip_suffix('h')).and_then(|h| u64::from_str_radix(h, 16).ok());
        hex.map_or(t.clone(), |n| format!("{front},{n}"))
    };
    let forms = forms();
    let code: Vec<Vec<u8>> = forms.iter().map(encode::vector).collect();
    for (v, bytes) in forms.iter().zip(&code) {
        let x = Decoder::new(64, bytes, DecoderOptions::NONE).decode();
        assert!(!x.is_invalid() && x.len() == bytes.len(), "{}: {bytes:02x?}", text(v));
        let mut s = String::new();
        f.format(&x, &mut s);
        assert_eq!(tidy(&s), tidy(&text(v)), "{bytes:02x?}");
        let kind = Code::Plain(Kind::Vector(*v));
        assert_eq!(decode(bytes), Some((kind.clone(), bytes.len())), "{}: {bytes:02x?}", text(v));
        assert!(decode(&bytes[..bytes.len() - 1]).is_none_or(|d| d.0 != kind));
        for bit in 0..8 * bytes.len() {
            let mut wrong = bytes.clone();
            wrong[bit / 8] ^= 1 << (bit % 8);
            assert!(decode(&wrong).is_none_or(|d| d.0 != kind), "{} also reads as {wrong:02x?}", text(v));
        }
    }
    let file = std::env::temp_dir().join(format!("tenon-sha-{}.bin", std::process::id()));
    std::fs::write(&file, code.concat()).unwrap();
    let args = ["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn"];
    let out = std::process::Command::new("objdump").args(args).arg(&file).output().expect("objdump is needed for this test");
    std::fs::remove_file(&file).unwrap();
    let lines: Vec<String> = String::from_utf8(out.stdout).unwrap().lines().filter_map(|l| Some(tidy(l.split_once(":\t")?.1))).collect();
    assert_eq!(lines.len(), forms.len());
    lines.iter().zip(&forms).for_each(|(l, v)| assert_eq!(*l, tidy(&text(v))));
}

/// What our decoder accepts here, iced reads the same way, and it is what we would write.
#[test]
fn our_decoder_reads_no_more_than_iced() {
    let (mut r, mut read) = (Rng(8), 0);
    for n in 0..1_000_000u32 {
        let mut b: Vec<u8> = (0..12).map(|_| r.next() as u8).collect();
        let starts: [&[u8]; 9] = [&[0x0f, 0x38, 0xcb], &[0x0f, 0x38, 0xcc], &[0x0f, 0x38, 0xcd], &[0x0f, 0x38], &[0x0f, 0xfe], &[0x0f, 0x38, 0x00], &[0x0f, 0x3a, 0x0f], &[0x0f, 0x70], &[0x0f]];
        let (prefix, rex) = (r.next() % 2 == 0, r.next() % 2 == 0);
        let byte = [0x40 | n as u8 & 15];
        let start = [if prefix { &[0x66][..] } else { &[] }, if rex { &byte[..] } else { &[] }, starts[r.next() as usize % 9]].concat();
        b.splice(..start.len(), start);
        let Some((Code::Plain(Kind::Vector(v)), len)) = decode(&b) else { continue };
        read += 1;
        let x = Decoder::new(64, &b, DecoderOptions::NONE).decode();
        assert!(!x.is_invalid() && x.len() == len, "{} {b:02x?}", text(&v));
        assert_eq!(x.mnemonic(), Decoder::new(64, &encode::vector(&v), DecoderOptions::NONE).decode().mnemonic(), "{b:02x?}");
    }
    assert!(read > 50_000, "{read}");
}

#[test]
fn encodings_stay_fixed() {
    for (t, want) in [
        ("paddd xmm1, xmm2", "660ffeca"),
        ("pshufd xmm3, xmm9, 0x4e", "66410f70d94e"),
        ("pshufb xmm8, xmm1", "66440f3800c1"),
        ("palignr xmm7, xmm5, 4", "660f3a0ffd04"),
        ("sha256rnds2 xmm2, xmm1, xmm0", "0f38cbd1"),
        ("sha256msg1 xmm3, xmm12", "410f38ccdc"),
        ("sha256msg2 xmm10, xmm6", "440f38cdd6"),
    ] {
        let b = parse(&block("clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))).unwrap().remove(0);
        assert_eq!(print_kind(&b.body[0].kind), t);
        assert_eq!(encode::assemble(&b)[0].iter().map(|b| format!("{b:02x}")).collect::<String>(), want, "{t}");
    }
}

/// All registers of both kinds and the flags after each instruction.
#[test]
fn the_cpu_does_what_the_model_says() {
    if !Cpu::Sha.here() {
        println!("this CPU has no SHA instructions");
        return;
    }
    let mut r = Rng(5);
    let forms = forms();
    let (mut at, mut code) = (vec![], vec![]);
    for v in &forms {
        at.push(code.len());
        code.extend(encode::vector(v));
        code.push(0xc3);
    }
    let map = Map::code(&code);
    for (v, at) in forms.iter().zip(at) {
        for _ in 0..20 {
            let few = r.next() % 4 == 0;
            let mut any = || u128::from_le_bytes(std::array::from_fn(|_| if few { [0, 1, 0x7f, 0x80, 0xff][r.next() as usize % 5] } else { r.next() as u8 }));
            let mut m = Machine { regs: std::array::from_fn(|k| if k < 16 { V::Int(any() as u64) } else { V::Vec(any()) }), mem: vec![], flags: Flags::default(), stack: vec![], skipped: false };
            let flags = 0x202 | r.next() & 0x8d5;
            let int = |v: V| if let V::Int(x) = v { x } else { unreachable!() };
            let wide = |v: V| if let V::Vec(x) = v { x } else { unreachable!() };
            let mut real = Regs { r: std::array::from_fn(|k| int(m.regs[k])), flags, x: std::array::from_fn(|k| wide(m.regs[k + 16])) };
            m.vector(v).unwrap();
            unsafe { call(&mut real, map.ptr().add(at)) };
            for k in (0..16).filter(|k| *k != RSP as usize) {
                assert_eq!(real.r[k], int(m.regs[k]), "{}", text(v));
            }
            for k in 0..16 {
                assert_eq!(real.x[k], wide(m.regs[k + 16]), "xmm{k} in {}", text(v));
            }
            assert_eq!(real.flags & 0x8d5, flags & 0x8d5, "{}", text(v));
        }
    }
}

/// Reads three times four numbers, works on `xmm1` with `xmm2`, and `xmm0` beside them, and stores `xmm1`.
fn three(body: &str, gives: &str) -> String {
    let defs = "def low(w) = w & 0xffffffff / def plus(v, w) = low(low(v) + low(w)) / def turn(w, m) = low(low(w) * 0x100000001 >> m)";
    block(
        &format!("in rdi = x: &[u32; 4] / in rsi = y: &[u32; 4] / in rdx = z: &[u32; 4] / in rcx = o: &mut [u32; 4] / clobber xmm0, xmm1, xmm2 / stack 0 / cpu sha / {defs} / {gives}"),
        &format!("movdqu xmm0, xmmword [rdx] / movdqu xmm1, xmmword [rdi] / movdqu xmm2, xmmword [rsi] / {body} / movdqu xmmword [rcx], xmm1 / ret"),
    )
}
const SMALL0: &str = "def small0(w) = turn(w, 7) ^ turn(w, 18) ^ (low(w) >> 3)";
const SMALL1: &str = "def small1(w) = turn(w, 17) ^ turn(w, 19) ^ (low(w) >> 10)";
/// Two rounds as FIPS 180-4 has them. `x` is h, g, d, c and `y` is f, e, b, a.
const ROUNDS: &str = "def big1(e) = turn(e, 6) ^ turn(e, 11) ^ turn(e, 25) / def big0(a) = turn(a, 2) ^ turn(a, 13) ^ turn(a, 22) / def choose(e, f, g) = (e & f) ^ ((e ^ 0xffffffff) & g) / def most(a, b, c) = (a & b) ^ (a & c) ^ (b & c) / def first(e, f, g, h, kw) = plus(plus(plus(h, big1(e)), choose(e, f, g)), kw) / def upper(t, a, b, c) = plus(t, plus(big0(a), most(a, b, c))) / def t1 = first(y[1], y[0], x[1], x[0], z[0]) / def a1 = upper(t1, y[3], y[2], x[3]) / def e1 = plus(x[2], t1) / def t2 = first(e1, y[1], y[0], x[1], z[1]) / give o[3] == upper(t2, a1, y[3], y[2]) / give o[2] == a1 / give o[1] == plus(x[3], t2) / give o[0] == e1";

#[test]
fn accepted_programs() {
    let each = |f: &str| format!("give forall i in 0..4: o[i] == {f}");
    for (name, src) in [
        ("four sums", three("paddd xmm1, xmm2", &each("plus(x[i], y[i])"))),
        ("the other way round", three("pshufd xmm1, xmm1, 0x1b", &each("x[3 - i]")).replace("  movdqu xmm2, xmmword [rsi]\n", "").replace(", xmm2", "").replace("  movdqu xmm0, xmmword [rdx]\n", "").replace("xmm0, ", "")),
        ("one number on", three("palignr xmm2, xmm1, 4 / pshufd xmm1, xmm2, 0xe4", "give forall i in 0..3: o[i] == x[i + 1] / give o[3] == y[0]")),
        ("two rounds", three("sha256rnds2 xmm1, xmm2, xmm0", ROUNDS)),
        ("first half of the schedule", three("sha256msg1 xmm1, xmm2", &format!("{SMALL0} / give forall i in 0..3: o[i] == plus(x[i], small0(x[i + 1])) / give o[3] == plus(x[3], small0(y[0]))"))),
        ("second half of the schedule", three("sha256msg2 xmm1, xmm2", &format!("{SMALL1} / give o[0] == plus(x[0], small1(y[2])) / give o[1] == plus(x[1], small1(y[3])) / give o[2] == plus(x[2], small1(o[0])) / give o[3] == plus(x[3], small1(o[1]))"))),
        ("big-endian words", block("in rdi = m: &[u8; 16] / in rsi = o: &mut [u32; 4] / clobber rax, rcx, xmm1, xmm2, xmm3 / stack 0 / cpu sha / give forall i in 0..4: o[i] == m[4 * i] * 0x1000000 + m[4 * i + 1] * 0x10000 + m[4 * i + 2] * 256 + m[4 * i + 3]",
            "mov rax, 0x405060700010203 / mov rcx, 0xc0d0e0f08090a0b / movq xmm2, rax / movq xmm3, rcx / punpcklqdq xmm2, xmm3 / movdqu xmm1, xmmword [rdi] / pshufb xmm1, xmm2 / movdqu xmmword [rsi], xmm1 / ret")),
    ] {
        let c = check(&src);
        assert!(c.ok && c.reports[0].level == Level::Proven, "{name}: {}\n{src}", c.json);
        assert!(c.json.to_string().contains("\"cpu-has-sha\""));
    }
}

#[test]
fn rejected_programs() {
    let each = |f: &str| format!("give forall i in 0..4: o[i] == {f}");
    for (name, src, code) in [
        ("sums run over", three("paddd xmm1, xmm2", &each("x[i] + y[i]")), "E-GIVE"),
        ("the wrong order of the state", three("sha256rnds2 xmm1, xmm2, xmm0", &ROUNDS.replace("o[3] ==", "o[9] ==").replace("o[0] ==", "o[3] ==").replace("o[9] ==", "o[0] ==")), "E-GIVE"),
        ("another number after the sum", three("sha256rnds2 xmm1, xmm2, xmm0", &ROUNDS.replace("z[1]", "z[2]")), "E-GIVE"),
        ("the halves of the state swapped", three("sha256rnds2 xmm2, xmm1, xmm0 / pshufd xmm1, xmm2, 0xe4", ROUNDS), "E-GIVE"),
        ("another turn", three("sha256msg1 xmm1, xmm2", &format!("{} / give forall i in 0..3: o[i] == plus(x[i], small0(x[i + 1])) / give o[3] == plus(x[3], small0(y[0]))", SMALL0.replace("18", "17"))), "E-GIVE"),
        ("no new words in the last two", three("sha256msg2 xmm1, xmm2", &format!("{SMALL1} / give o[0] == plus(x[0], small1(y[2])) / give o[1] == plus(x[1], small1(y[3])) / give o[2] == plus(x[2], small1(x[0])) / give o[3] == plus(x[3], small1(x[1]))")), "E-GIVE"),
        ("one byte on is not one number on", three("palignr xmm2, xmm1, 1 / pshufd xmm1, xmm2, 0xe4", "give forall i in 0..3: o[i] == x[i + 1] / give o[3] == y[0]"), "E-GIVE"),
        ("no `cpu` line", three("paddd xmm1, xmm2", &each("plus(x[i], y[i])")).replace("  cpu sha\n", ""), "E-CPU"),
        ("the wrong one", three("paddd xmm1, xmm2", &each("plus(x[i], y[i])")).replace("cpu sha", "cpu avx2"), "E-CPU"),
        ("no need for it", three("punpcklqdq xmm1, xmm2", "give o[0] == x[0] / give o[1] == x[1] / give o[2] == y[0] / give o[3] == y[1]"), "E-CPU"),
        ("junk in xmm0", three("sha256rnds2 xmm1, xmm2, xmm0", ROUNDS).replace("  movdqu xmm0, xmmword [rdx]\n", ""), "E-JUNK"),
        ("junk in the first", three("paddd xmm1, xmm2", &each("plus(x[i], y[i])")).replace("  movdqu xmm1, xmmword [rdi]\n", ""), "E-JUNK"),
        ("junk in the second", three("pshufb xmm1, xmm2", &each("plus(x[i], y[i])")).replace("  movdqu xmm2, xmmword [rsi]\n", ""), "E-JUNK"),
        ("a 32-byte instruction beside them", three("paddd xmm1, xmm2 / vzeroupper", &each("plus(x[i], y[i])")), "E-CPU"),
        ("not in `clobber`", three("paddd xmm1, xmm2", &each("plus(x[i], y[i])")).replace("clobber xmm0, xmm1, xmm2", "clobber xmm0, xmm2"), "E-CLOBBER"),
        ("a secret mask in a jump", three("paddd xmm1, xmm2 / pmovmskb eax, xmm1 / test eax, eax / je @end / @end:", &format!("{} / secret z", each("plus(x[i], y[i])"))).replace("  paddd", "  sha256rnds2 xmm2, xmm1, xmm0\n  paddd").replace("clobber xmm0", "clobber rax, xmm0").replace("xmm2\n  stack", "xmm2, flags\n  stack"), "E-SECRET"),
    ] {
        let c = check(&src);
        assert!(!c.ok && c.reports.iter().flat_map(|r| &r.problems).any(|p| p.d.code == code), "{name}: {}\n{src}", c.json);
    }
}

#[test]
fn other_forms_do_not_exist() {
    for t in [
        "sha256rnds2 xmm1, xmm2", "sha256rnds2 xmm1, xmm2, xmm3", "sha256msg1 xmm1, xmm2, xmm0", "sha256msg2 xmm1, xmmword [rdi]", "paddd xmm1, xmm2, xmm3", "paddd ymm1, ymm2", "pshufd xmm1, xmm2",
        "pshufd xmm1, xmm2, 256", "palignr xmm1, xmm2, 0", "palignr xmm1, xmm2, 16", "pshufb xmm1, rax", "paddq xmm1, xmm2", "sha1msg1 xmm1, xmm2", "sha256rnds2 xmm1, xmm2, ymm0",
    ] {
        let src = block("in rdi = p: &mut [u8; 32] / clobber xmm1 / stack 0 / cpu sha / give 0 == 0", &format!("{t} / ret"));
        assert!(parse(&src).is_err_and(|e| ["E-INSTR", "E-PARSE"].contains(&e.code)), "{t}");
    }
    assert!(parse(&block("clobber none / stack 0 / cpu aes / give 0 == 0", "ret")).is_err_and(|e| e.code == "E-PARSE"));
    assert!(parse(&block("clobber none / stack 0 / cpu sha / cpu avx2 / give 0 == 0", "ret")).is_err());
}

#[test]
fn calls_pass_the_need_for_a_cpu_on() {
    let leaf = three("paddd xmm1, xmm2", "give forall i in 0..4: o[i] == plus(x[i], y[i])").replace("block t", "block leaf");
    for (cpu, ok) in [("  cpu sha\n", true), ("", false), ("  cpu avx2\n", false)] {
        let t = three("X", "give forall i in 0..4: o[i] == plus(x[i], y[i])").replace("  cpu sha\n", cpu).replace("stack 0", "stack 8");
        let (head, _) = t.split_once("{\n").unwrap();
        let c = check(&format!("{head}{{\n  call leaf\n  ret\n}}\n\n{leaf}"));
        assert_eq!(c.ok, ok, "{}", c.json);
        assert_eq!(c.reports[0].problems.iter().any(|p| p.d.code == "E-CPU"), !ok, "{}", c.json);
    }
}

/// C sees the line, and with TENON_CHECK asks the CPU, with each compiler there is.
#[test]
fn c_asks_for_the_cpu() {
    let blocks = parse(&three("paddd xmm1, xmm2", "give forall i in 0..4: o[i] == plus(x[i], y[i])")).unwrap();
    let h = cabi::header(&blocks);
    assert!(h.contains("  cpu sha\n") && h.contains("if (!(tenon_cpu_sha())) TENON_FAIL(\"t\", \"cpu sha\");"), "{h}");
    let d = std::env::temp_dir().join(format!("tenon-sha-c-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("t.h"), h).unwrap();
    std::fs::write(d.join("t.c"), "#define TENON_CHECK\n#include \"t.h\"\nint main(void) { return tenon_cpu_sha(); }\n").unwrap();
    for cc in ["cc", "clang"] {
        let Ok(o) = std::process::Command::new(cc).args(["-Wall", "-Wextra", "-Werror", "-Wno-unused-function", "-o"]).arg(d.join("t")).arg(d.join("t.c")).output() else {
            assert!(cc == "clang");
            continue;
        };
        assert!(o.status.success(), "{cc}: {}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(std::process::Command::new(d.join("t")).status().unwrap().code(), Some(Cpu::Sha.here() as i32), "{cc}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// The chapter names every instruction, and the short reference does not speak of it.
#[test]
fn the_chapter() {
    let text = help::help("sha").unwrap();
    for n in ["paddd", "pshufd", "pshufb", "palignr", "sha256rnds2", "sha256msg1", "sha256msg2"] {
        assert!(text.lines().any(|l| l.starts_with(&format!("| `{n}` | xmm, xmm"))), "{n}");
    }
    assert!(help::help("4").unwrap().contains("`tenon help sha`") && !help::help("").unwrap().contains("sha256"));
}

fn sha_block() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/sha_block.tn")).unwrap()
}
/// `block` of `sha_block.tn` with some text exchanged in it.
fn changed(block: &str, from: &str, to: &str) -> Checked {
    let src = sha_block();
    let part = src.split("\n\n").find(|b| b.starts_with(&format!("block {block}\n"))).unwrap();
    assert!(from.is_empty() || part.contains(from), "{from}");
    check(&format!("{}\n", part.trim_end().replacen(from, to, 1)))
}

/// The schedule in a loop that goes on from memory, and all 64 rounds without a loop.
#[test]
fn a_hash_block_is_proven() {
    for block in ["sha256_schedule_sha", "sha256_block_sha"] {
        let c = changed(block, "", "");
        assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    }
}
#[test]
fn mistakes_in_a_hash_block_are_refused() {
    for (block, from, to) in [
        ("sha256_schedule_sha", "palignr xmm7, xmm5, 4", "palignr xmm7, xmm5, 8"),
        ("sha256_schedule_sha", "sha256msg1 xmm4, xmm5", "sha256msg1 xmm4, xmm6"),
        ("sha256_schedule_sha", "x[k - 14]", "x[k - 13]"),
        ("sha256_block_sha", "xmmword [rdi + 304]", "xmmword [rdi + 320]"),
        ("sha256_block_sha", "sha256rnds2 xmm2, xmm1, xmm0", "sha256rnds2 xmm1, xmm2, xmm0"),
        ("sha256_block_sha", "turn(a, 13)", "turn(a, 12)"),
    ] {
        let c = changed(block, from, to);
        assert!(!c.ok && c.reports[0].problems.iter().any(|p| ["E-GIVE", "E-INV"].contains(&p.d.code)), "{from} -> {to}: {}", c.json);
    }
}
/// Wrong for one of 2^32 numbers, which no test run meets: only the proof can fail.
#[test]
fn rare_mistakes_are_refused() {
    let rare = |of: &str, is: &str| format!("(if {of} == z[3] ^ 0x5bd1e995 then 7 else {is})");
    let sums = |f: &str| format!("give forall i in 0..4: o[i] == {f}");
    for src in [
        three("sha256rnds2 xmm1, xmm2, xmm0", &ROUNDS.replace("plus(x[3], t2)", &rare("y[0]", "plus(x[3], t2)"))),
        three("sha256rnds2 xmm1, xmm2, xmm0", &ROUNDS.replace("o[2] == a1", &format!("o[2] == {}", rare("a1", "a1")))),
        three("paddd xmm1, xmm2", &sums(&rare("x[i]", "plus(x[i], y[i])"))).replace("  movdqu xmm0, xmmword [rdx]\n", "").replace("clobber xmm0, ", "clobber "),
    ] {
        let c = check(&src);
        assert!(!c.ok && c.reports[0].level != Level::Proven && c.reports[0].problems.iter().all(|p| ["E-UNKNOWN", "E-GIVE"].contains(&p.d.code)), "{}\n{src}", c.json);
    }
}

/// A loop that turns the numbers around, and runs only for one of 2^64 pairs `j` and `k`. Its head has to forget them.
#[test]
fn a_loop_forgets_what_each_instruction_writes() {
    for turn in ["paddd xmm1, xmm1", "pshufb xmm1, xmm1", "pshufd xmm1, xmm1, 0x1b", "palignr xmm1, xmm1, 4", "sha256msg1 xmm1, xmm1", "sha256msg2 xmm1, xmm1", "sha256rnds2 xmm1, xmm1, xmm0", ""] {
        let src = block(
            "in rdi = x: &[u32; 4] / in rsi = o: &mut [u32; 4] / in rdx = j: u64 / in rcx = k: u64 / clobber rax, xmm0, xmm1, xmm2, flags / stack 0 / cpu sha / give forall i in 0..4: o[i] == x[i]",
            &format!("movdqu xmm0, xmmword [rdi] / movdqu xmm1, xmmword [rdi] / pshufd xmm2, xmm0, 0x00 / mov rax, rdx / xor rax, rcx / cmp rax, 0x5bd1e995 / jne @end / mov eax, 2 / loop @next / inv rax <= 2 / inv rax != 0 / dec rax / sub rax, 1 / je @end / {turn} / jmp @next / @end: / movdqu xmmword [rsi], xmm1 / ret").replace(" /  / ", " / "),
        );
        let c = check(&src);
        assert_eq!(c.ok, turn.is_empty(), "{turn}: {}\n{src}", c.json);
        assert!(c.ok || c.reports[0].problems.iter().any(|p| ["E-GIVE", "E-UNKNOWN", "E-INV"].contains(&p.d.code)), "{turn}: {}", c.json);
    }
}

/// What is known only for most numbers `j` and `k` does not count for all of them.
#[test]
fn a_rare_condition_of_what_is_known_counts() {
    let with = |place: &str| {
        let src = three("paddd xmm1, xmm1", &format!("need forall i in 0..4: if {place} then x[i] == y[i] else 0 == 0 / give forall i in 0..4: o[i] == plus(y[i], y[i])"));
        check(&src.replace("  clobber", "  in r8 = j: u64\n  in r9 = k: u64\n  clobber").replace("  movdqu xmm0, xmmword [rdx]\n", "").replace("  movdqu xmm2, xmmword [rsi]\n", "").replace("clobber xmm0, xmm1, xmm2", "clobber xmm1"))
    };
    let c = with("i < 4");
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    let c = with("j ^ k != 0x5bd1e995");
    assert!(!c.ok && c.reports[0].level != Level::Proven, "{}", c.json);
}

/// `new[i] == old[i] + 1` for 32-bit elements, where eight elements `p..p + 8` were written and the same was true of all others
/// before. The writes may be wrong in one way.
#[test]
fn every_written_element_counts() {
    let (old, before, p) = (arr_var(), arr_var(), var(64));
    let word = |m: T, i: T| load(m, elem_off(i, 4), 4);
    let next = |i: T| add(word(old, i), bv(32, 1));
    // `but`: a number of an element, where its bytes go, and what is added to what is written there.
    let proven = |known: u64, but: Option<(u64, u64, u64)>| {
        let t = var(64);
        let inside = |i: T| ult(i, b64(100));
        let range = |i: T| if known == 100 { inside(i) } else { all(&[inside(i), not(eq(i, b64(known)))]) };
        let fact = Formula { vars: vec![t], m: implies(all(&[range(t), not(ult(sub(t, p), b64(8)))]), eq(word(before, t), next(t))), idx: vec![] };
        let mut m = before;
        for k in 0..8 {
            let (off, more) = but.filter(|b| b.0 == k).map_or((4 * k, 0), |b| (b.1, b.2));
            m = store_n(m, add(elem_off(p, 4), b64(off)), add(next(add(p, b64(k))), bv(32, more)));
        }
        let goal = Formula { vars: vec![t], m: implies(inside(t), eq(word(m, t), next(t))), idx: vec![] };
        let facts = [Fact::new(fact), Fact::new(Formula::plain(ult(p, b64(90))))];
        let mut s = Solver::new().unwrap();
        let way = s.prove_elements(&facts, &goal, &[p]);
        assert!(way || known != 100 || but.is_some());
        way || s.prove_numbers(&facts, false, &goal, &[p], &[]) == Verdict::Proved
    };
    assert!(proven(100, None));
    // One that was not written, and is not known.
    assert!(!proven(95, None));
    for k in 0..8 {
        // Another number, and the right one two bytes on, where it also changes the element after.
        assert!(!proven(100, Some((k, 4 * k, 1))), "{k}");
        assert!(!proven(100, Some((k, 4 * k + 2, 0))), "{k}");
    }
}

/// The elements `t` and `t + 2^62` have the same bytes, so a claim about both is more than one about the eight that were written.
#[test]
fn other_places_of_the_same_bytes_count() {
    let (p, t) = (var(64), var(64));
    let high = |t: T| ext(63, 32, t);
    let written = (0..8).fold(arr_var(), |m, k| store_n(m, add(elem_off(p, 4), b64(4 * k)), bv(32, 0)));
    let facts = [Fact::new(Formula::plain(ult(p, b64(90))))];
    let proven = |mask: u64| {
        let goal = Formula { vars: vec![t], m: implies(ult(and(sub(t, p), b64(mask)), b64(8)), eq(load(written, elem_off(t, 4), 4), high(t))), idx: vec![] };
        Solver::new().unwrap().prove_elements(&facts, &goal, &[p])
    };
    assert!(proven(u64::MAX));
    assert!(!proven(u64::MAX >> 2));
}
