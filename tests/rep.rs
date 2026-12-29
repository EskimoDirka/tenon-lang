//! `rep movsb` and `rep stosb`: the model against this CPU, the encoding against a
//! decoder, and programs to accept and to reject.
use tenon::calls;
use tenon::check::{check_source, Checked, Level};
use tenon::interp::{self, no_vectors, Machine, Rng, V};
use tenon::model::{Flags, REGS};
use tenon::native::{self, call, Map, Outcome, Regs};
use tenon::solve::Solver;
use tenon::syntax::*;
use tenon::term::{self, *};

const GOOD: &str = include_str!("programs/rep.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn codes(c: &Checked) -> Vec<(&'static str, usize)> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| (p.d.code, p.d.line))).collect()
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}

/// All registers, the flags and all memory after one instruction, for many lengths and
/// places, in two regions and in one.
#[test]
fn the_cpu_does_what_the_model_says() {
    let mut r = Rng(3);
    let mut refused = 0;
    for copy in [true, false] {
        let map = Map::code(&[0xf3, if copy { 0xa4 } else { 0xaa }, 0xc3]);
        for round in 0..4000 {
            let one = round % 2 == 0;
            let mem: Vec<Vec<u8>> = (0..2).map(|_| (0..300).map(|_| r.next() as u8).collect()).collect();
            let from = if one { 0 } else { 1 };
            let n = if round % 9 == 0 { 0 } else { r.next() % 200 };
            // Pointers can be anywhere when there is nothing to do.
            let place = |x: u64| if n == 0 { x } else { x % (301 - n) };
            let (to, at) = (place(r.next()), place(r.next()));
            let mut m = Machine { regs: no_vectors([0; 16].map(|_| V::Int(r.next()))), mem: mem.clone(), flags: Flags::default(), stack: vec![], skipped: false };
            (m.regs[1], m.regs[7]) = (V::Int(n), V::Ptr(0, to));
            m.regs[6] = if copy { V::Ptr(from, at) } else { m.regs[6] };
            let mut real_mem = mem.clone();
            let base: Vec<u64> = real_mem.iter_mut().map(|m| m.as_mut_ptr() as u64).collect();
            let bits = |v: V| match v {
                V::Int(v) => v,
                V::Ptr(p, off) => base[p].wrapping_add(off),
                V::Vec(_) | V::Wide(..) => unreachable!(),
            };
            let flags = 0x202 | r.next() & 0x8d5;
            let mut real = Regs { r: std::array::from_fn(|k| bits(m.regs[k])), flags, ..Default::default() };
            if m.rep(copy).is_none() {
                assert!(copy && one && n > 0 && to.abs_diff(at) < n, "{n} bytes from {at} to {to}");
                refused += 1;
                continue;
            }
            // The model has just checked both ranges.
            unsafe { call(&mut real, map.ptr()) };
            for k in (0..16).filter(|k| *k != 4) {
                assert_eq!(real.r[k], bits(m.regs[k]), "{} after {n} bytes from {at} to {to}", REGS[k]);
            }
            assert!(real_mem == m.mem, "{n} bytes from {at} to {to}");
            assert_eq!(real.flags & 0x8d5, flags & 0x8d5);
        }
    }
    assert!((100..1900).contains(&refused), "{refused}");
}

/// Outside a region, or overlapping by a single byte, the model refuses.
#[test]
fn the_model_refuses_bad_ranges() {
    let rep = |copy: bool, to: (usize, u64), from: (usize, u64), n: u64| {
        let mut regs = [V::Int(0); 16];
        (regs[1], regs[6], regs[7]) = (V::Int(n), V::Ptr(from.0, from.1), V::Ptr(to.0, to.1));
        Machine { regs: no_vectors(regs), mem: vec![vec![0; 10]; 2], flags: Flags::default(), stack: vec![], skipped: false }.rep(copy).is_some()
    };
    for copy in [true, false] {
        assert!(rep(copy, (0, 0), (1, 0), 10) && rep(copy, (0, 10), (1, 10), 0) && rep(copy, (0, 99), (0, 99), 0));
        assert!(!rep(copy, (0, 0), (1, 0), 11) && !rep(copy, (0, 1), (1, 0), 10) && !rep(copy, (0, u64::MAX), (1, 0), 2));
        assert!(!rep(copy, (0, 0), (1, 0), u64::MAX) && !rep(copy, (0, 1), (1, 0), u64::MAX));
    }
    assert!(!rep(true, (0, 0), (1, 1), 10) && rep(false, (0, 0), (1, 1), 10));
    assert!(rep(true, (0, 0), (0, 5), 5) && rep(true, (0, 5), (0, 0), 5));
    assert!(!rep(true, (0, 0), (0, 4), 5) && !rep(true, (0, 4), (0, 0), 5) && !rep(true, (0, 3), (0, 3), 1));
}

#[test]
fn a_decoder_agrees() {
    use iced_x86::{Code, Decoder, DecoderOptions};
    for (bytes, want) in [([0xf3, 0xa4], Code::Movsb_m8_m8), ([0xf3, 0xaa], Code::Stosb_m8_AL)] {
        let i = Decoder::new(64, &bytes, DecoderOptions::NONE).decode();
        assert!(i.code() == want && i.has_rep_prefix() && i.len() == 2);
    }
}

/// The term for the memory left behind, byte by byte, against the interpreter.
#[test]
fn terms_say_the_same() {
    let bytes = |m: &[u8]| m.iter().enumerate().fold(arr_var(), |a, (i, b)| store(a, b64(i as u64), bv(8, *b as u64)));
    let a: Vec<u8> = (0..12).collect();
    let b: Vec<u8> = (100..112).collect();
    for (to, from, n) in [(0u64, 0u64, 12u64), (3, 3, 4), (2, 7, 5), (7, 2, 5), (11, 0, 1), (4, 4, 0)] {
        let run = |copy: bool| {
            let mut regs = [V::Int(0x42); 16];
            (regs[1], regs[6], regs[7]) = (V::Int(n), V::Ptr(1, from), V::Ptr(0, to));
            let mut m = Machine { regs: no_vectors(regs), mem: vec![a.clone(), b.clone()], flags: Flags::default(), stack: vec![], skipped: false };
            m.rep(copy).unwrap();
            m.mem.remove(0)
        };
        let copied = splice(bytes(&a), b64(to), b64(n), moved(bytes(&b), b64(from.wrapping_sub(to))));
        let set = splice(bytes(&a), b64(to), b64(n), filled(bv(8, 0x42)));
        for (t, want) in [(copied, run(true)), (set, run(false))] {
            let got: Vec<Option<u64>> = (0..12).map(|i| term::as_const(sel(t, b64(i)))).collect();
            assert_eq!(got, want.iter().map(|x| Some(*x as u64)).collect::<Vec<_>>(), "{n} bytes from {from} to {to}");
        }
    }
}

#[test]
fn accepted_programs() {
    let c = check(GOOD);
    assert!(c.ok, "{}", c.json);
    assert!(c.json.to_string().contains("\"direction-flag-clear\""));
    // Only a program that uses `rep` relies on it.
    let other = check(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/copy.tn")).unwrap());
    assert!(!other.json.to_string().contains("direction-flag-clear"));

    // Beside pages that may not be touched, with the results of the interpreter.
    for b in &c.blocks {
        let f = calls::flow_of(b, &[]).ok().unwrap();
        let mut inputs = interp::small_inputs(b);
        inputs.extend(interp::generated(b, 3, 60));
        for i in &inputs {
            let want = interp::run(b, &f, i).unwrap().unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
            for end in [true, false] {
                let Outcome::Ret { mem, .. } = native::run(b, &f.callees, i, end) else { panic!("crashed on {:?}", i.ints) };
                assert_eq!(mem, want.mem, "{} on {:?}", b.name, i.ints);
            }
        }
    }
}

#[test]
fn more_accepted_programs() {
    for (why, head, body) in [
        (
            "within one region, where the halves cannot meet",
            "in rdi = d: &mut [u8; 16] / clobber rcx, rsi, rdi / stack 0 / give forall i in 0..8: d[i] == old d[i] / give forall i in 0..8: d[i + 8] == old d[i]",
            "mov rsi, rdi / lea rdi, [rdi + 8] / mov ecx, 8 / rep movsb / ret",
        ),
        (
            "wider elements, counted in bytes",
            "in rdi = d: &mut [u32; n] / in rsi = n: u64 / clobber rax, rcx, rdi, flags / stack 0 / give forall i in 0..n: d[i] == 0",
            "mov rcx, rsi / shl rcx, 2 / xor eax, eax / rep stosb / ret",
        ),
        (
            "both pointers and the count are known afterwards",
            "in rdi = d: &mut [u8; 4] / in rsi = s: &[u8; 3] / out rcx = r: u64 / clobber rax, rsi, rdi, flags / stack 0 / give r == 0 / give forall i in 0..2: d[i] == s[i] / give d[2] == s[2] / give d[3] == s[1]",
            "mov ecx, 2 / rep movsb / mov al, byte [rsi] / mov byte [rdi], al / sub rsi, 1 / mov al, byte [rsi] / mov byte [rdi + 1], al / ret",
        ),
        (
            "a loop that fills four bytes on each pass",
            "in rdi = d: &mut [u8; 40] / clobber rax, rcx, rdx, rdi, r8, flags / stack 0 / give forall i in 0..40: d[i] == 7",
            "mov r8, rdi / mov al, 7 / xor edx, edx / loop @l / inv rdx < 10 / inv forall i in 0..4 * rdx: d[i] == 7 / dec 10 - rdx / lea rdi, [r8 + rdx*4] / mov ecx, 4 / rep stosb / add rdx, 1 / cmp rdx, 10 / jb @l / ret",
        ),
        (
            "secret bytes, when their number and places are public",
            "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; n] / in rdx = n: u64 / clobber rcx, rsi, rdi / stack 0 / give forall i in 0..n: d[i] == s[i] / secret s",
            "mov rcx, rdx / rep movsb / ret",
        ),
    ] {
        let c = check(&block(head, body));
        assert!(c.ok, "{why}: {}", c.json);
    }
}

#[test]
fn rejected_programs() {
    let two = "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; m] / in rdx = n: u64 / in rcx = m: u64 / clobber rcx, rsi, rdi / stack 0";
    let copied = "give forall i in 0..m: d[i] == s[i] / give forall i in m..n: d[i] == old d[i]";
    let one = "in rdi = d: &mut [u8; 16] / clobber rcx, rsi, rdi / stack 0 / give forall i in 0..8: d[i] == old d[i]";
    let half = "give forall i in 8..16: d[i] == old d[i - 8]";
    let set = "in rdi = d: &mut [u8; n] / in rsi = n: u64 / in dl = v: u8 / clobber rax, rcx, rdi / stack 0 / give forall i in 0..n: d[i] == v";
    let loops = "in rdi = d: &mut [u8; 8] / clobber rax, rcx, rdx, rdi, flags / stack 0 / give forall i in 0..8: d[i] == 7";
    for (why, head, body, want) in [
        ("writes past the end", format!("{two} / {copied}"), "rep movsb / ret", "E-BOUNDS"),
        ("reads past the end", format!("{two} / need m <= n / {copied}"), "mov rcx, rdx / rep movsb / ret", "E-BOUNDS"),
        ("one byte too many", set.into(), "lea rcx, [rsi + 1] / mov al, dl / rep stosb / ret", "E-BOUNDS"),
        ("one byte too few", format!("{set} / need n > 0"), "lea rcx, [rsi] / mov al, dl / mov byte [rdi], 0 / lea rdi, [rdi + 1] / rep stosb / ret", "E-BOUNDS"),
        ("the ranges share a byte", format!("{one} / {half}"), "mov rsi, rdi / lea rdi, [rdi + 8] / mov ecx, 8 / lea rsi, [rsi + 1] / rep movsb / ret", "E-BOUNDS"),
        ("the ranges are the same", format!("{one} / {half}"), "mov rsi, rdi / mov ecx, 8 / rep movsb / ret", "E-BOUNDS"),
        ("read-only target", "in rdi = d: &[u8; 4] / clobber rax, rcx, rdi / stack 0 / give 0 == 0".into(), "mov eax, 0 / mov ecx, 4 / rep stosb / ret", "E-WRITE"),
        ("rcx is not set", "in rdi = d: &mut [u8; 4] / clobber rax, rcx, rdi / stack 0 / give 0 == 0".into(), "mov eax, 0 / rep stosb / ret", "E-JUNK"),
        ("only half of rcx is set", "in rdi = d: &mut [u8; 4] / in ecx = n: u32 / clobber rax, rcx, rdi / stack 0 / give 0 == 0".into(), "mov eax, 0 / rep stosb / ret", "E-JUNK"),
        ("al is not set", "in rdi = d: &mut [u8; 4] / clobber rcx, rdi / stack 0 / give 0 == 0".into(), "mov ecx, 4 / rep stosb / ret", "E-JUNK"),
        ("rsi is a number", "in rdi = d: &mut [u8; 4] / in rsi = n: u64 / clobber rcx, rsi, rdi / stack 0 / give 0 == 0".into(), "mov ecx, 4 / rep movsb / ret", "E-PTR"),
        ("rdi is not set", "in rsi = s: &[u8; 4] / clobber rcx, rsi, rdi / stack 0 / give 0 == 0".into(), "mov ecx, 4 / rep movsb / ret", "E-JUNK"),
        ("rcx is a pointer", "in rdi = d: &mut [u8; 4] / in rcx = s: &[u8; 4] / clobber rax, rcx, rdi / stack 0 / give 0 == 0".into(), "mov eax, 0 / rep stosb / ret", "E-PTR"),
        ("rdi changes, but the header hides it", set.replace("rcx, rdi", "rcx"), "mov rcx, rsi / mov al, dl / rep stosb / ret", "E-CLOBBER"),
        ("rcx changes, but the header hides it", "in rdi = d: &mut [u8; n] / in rcx = n: u64 / clobber rax, rdi / stack 0 / give forall i in 0..n: d[i] == 0".into(), "mov eax, 0 / rep stosb / ret", "E-CLOBBER"),
        ("the wrong value", set.into(), "mov rcx, rsi / mov eax, 0 / rep stosb / ret", "E-GIVE"),
        ("the start is missing", format!("{two} / need m <= n / need m > 0 / {copied}").replace("rdi / stack", "rdi, flags / stack"), "sub rcx, 1 / lea rsi, [rsi + 1] / lea rdi, [rdi + 1] / rep movsb / ret", "E-GIVE"),
        ("a loop forgets where rdi points", loops.into(), "mov al, 7 / xor edx, edx / loop @l / inv rdx < 2 / dec 2 - rdx / mov ecx, 4 / rep stosb / add rdx, 1 / cmp rdx, 2 / jb @l / ret", "E-BOUNDS"),
        ("the length is secret", format!("{set} / secret n"), "mov rcx, rsi / mov al, dl / rep stosb / ret", "E-SECRET"),
        ("the place is secret", "in rdi = d: &mut [u8; 8] / in rsi = k: u64 / clobber rax, rcx, rsi, rdi, flags / stack 0 / give 0 == 0 / loose d / secret k".into(), "and rsi, 1 / add rdi, rsi / mov eax, 0 / mov ecx, 4 / rep stosb / ret", "E-SECRET"),
        ("a jump on a copied secret", "in rdi = d: &mut [u8; 4] / in rsi = s: &[u8; 4] / clobber rcx, rsi, rdi, flags / stack 0 / give forall i in 0..4: d[i] == s[i] / secret s".into(), "mov ecx, 4 / rep movsb / sub rdi, 4 / cmp byte [rdi], 0 / je @a / @a: / ret", "E-SECRET"),
        // Intel said in November 2026 that `rep stos` leaves its list of instructions with a fixed time.
        ("a fill with a secret byte", "in rdi = d: &mut [u8; 4] / in al = v: u8 / clobber rcx, rdi / stack 0 / give forall i in 0..4: d[i] == v / secret v".into(), "mov ecx, 4 / rep stosb / ret", "E-SECRET"),
        ("a jump on a filled secret", "in rdi = d: &mut [u8; 4] / in al = v: u8 / clobber rcx, rdi, flags / stack 0 / give forall i in 0..4: d[i] == v / secret v".into(), "mov ecx, 4 / rep stosb / sub rdi, 4 / cmp byte [rdi], 0 / je @a / @a: / ret", "E-SECRET"),
    ] {
        let c = check(&block(&head, body));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == want), "{why}: {}", c.json);
        assert!(want == "E-GIVE" || c.reports[0].level == Level::None, "{why}: {}", c.json);
    }
}

#[test]
fn other_forms_do_not_exist() {
    for t in ["rep", "movsb", "stosb", "rep movsw", "rep stosq", "rep ret", "rep rep movsb", "rep movsb 4", "repe movsb", "repne stosb", "rep @a"] {
        let e = parse(&block("clobber none / stack 0 / give 0 == 0", &format!("{t} / ret"))).unwrap_err();
        assert!(["E-INSTR", "E-PARSE"].contains(&e.code), "{t}: {}", e.msg);
    }
    let b = &parse(GOOD).unwrap()[0];
    assert!(print_block(b).contains("\n  rep movsb\n"));
}

/// What the walk asks and forgets, looked at directly: test runs find most wrong
/// programs first, and would hide a question that is never asked.
#[test]
fn every_question_is_asked_and_everything_is_forgotten() {
    let head = "in rdi = d: &mut [u8; 16] / in rsi = s: &[u8; 16] / clobber rcx, rdx, rsi, rdi, flags / stack 0 / give 0 == 0";
    let asked = |body: &str| {
        let b = parse(&block(head, body)).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).ok().unwrap();
        let obs = tenon::symex::run(&b, &f, &tenon::symex::entry(&b)).unwrap();
        let n = |t: &str| obs.iter().filter(|o| o.l0 && o.d.code == "E-BOUNDS" && o.d.msg.contains(t)).count();
        [n("from rdi can leave"), n("from rsi can leave"), n("can overlap")]
    };
    let count = "xor edx, edx / mov ecx, 4";
    assert_eq!(asked(&format!("{count} / rep movsb / ret")), [1, 1, 0]);
    assert_eq!(asked(&format!("{count} / mov rsi, rdi / rep movsb / ret")), [1, 1, 1]);

    let looped = |rep: &str| {
        let body = format!("xor edx, edx / loop @l / inv rdx < 4 / dec 4 - rdx / mov ecx, 1 / {rep} / add rdx, 1 / cmp rdx, 4 / jb @l / ret");
        let b = parse(&block(&head.replace("rdx,", "rdx,"), &body.replacen("xor", "xor eax, eax / xor", 1))).unwrap().remove(0);
        let f = calls::flow_of(&b, &[]).ok().unwrap();
        let info = f.loops.iter().flatten().next().unwrap();
        (info.regs.iter().copied().collect::<Vec<_>>(), info.regions.iter().copied().collect::<Vec<_>>())
    };
    assert_eq!(looped("rep movsb"), (vec![1, 2, 6, 7], vec![0]));
    assert_eq!(looped("rep stosb"), (vec![1, 2, 7], vec![0]));
}

/// Doubles a pattern: each pass copies what the passes before it wrote (D74).
const REPEAT: &str = "block repeat_byte
  in rdi = a: &mut [u8; 4096]
  in sil = v: u8
  clobber rcx, rsi, rdi, r8, r9, flags
  stack 0
  give forall i in 0..4096: a[i] == v
{
  mov r8, rdi
  mov byte [rdi], sil
  mov r9d, 1
loop @double
  inv r9 >= 1
  inv r9 <= 2048
  inv forall i in 0..r9: a[i] == v
  dec 4096 - r9
  mov rsi, r8
  lea rdi, [r8 + r9]
  mov rcx, r9
  rep movsb
  add r9, r9
  cmp r9, 2048
  jbe @double
  mov rsi, r8
  lea rdi, [r8 + r9]
  mov ecx, 4096
  sub rcx, r9
  rep movsb
  ret
}
";
#[test]
fn copies_in_a_loop() {
    let c = check(REPEAT);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    for (from, to, code) in [
        ("inv r9 <= 2048\n", "inv r9 <= 2049\n", "E-BOUNDS"),
        // The bytes are taken from one place further on, where nothing is known yet.
        ("  mov rsi, r8\n  lea rdi, [r8 + r9]\n  mov rcx, r9\n  rep movsb\n", "  lea rsi, [r8 + 1]\n  lea rdi, [r8 + r9 + 1]\n  mov rcx, r9\n  sub rcx, 1\n  rep movsb\n", "E-INV"),
        ("  mov byte [rdi], sil\n", "", "E-INV"),
        ("  sub rcx, r9\n", "  sub rcx, r9\n  shr rcx, 1\n", "E-GIVE"),
    ] {
        assert_eq!(REPEAT.matches(from).count(), 1, "{from}");
        let c = check(&REPEAT.replace(from, to));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{to}: {}", c.json);
    }
}
