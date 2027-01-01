//! Calls, the stack and the instructions added in milestone 3.
use tenon::calls::flow_of;
use tenon::check::{check_part, check_source, Checked, Level, Opts, Scope};
use tenon::interp::{self, Rng};
use tenon::native::{self, Outcome};
use tenon::json::{self, J};
use tenon::solve::{Solver, Verdict};
use tenon::syntax::*;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// Header lines and body lines, separated by ` / `.
fn block(name: &str, head: &str, body: &str) -> String {
    let line = |l: &str| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") };
    let ind = |t: &str| t.split(" / ").map(line).collect::<String>();
    format!("block {name}\n{}{{\n{}}}\n", ind(head), ind(body))
}
/// The block under test comes first, then whatever it calls.
fn program(first: (&str, &str), rest: &[&str]) -> String {
    let mut all = vec![block("t", first.0, first.1)];
    all.extend(rest.iter().map(|n| helper(n)));
    all.join("\n")
}
fn helper(n: &str) -> String {
    let (head, body) = match n {
        "copy" => (
            "in rdi = dst: &mut [u8; n] / in rsi = src: &[u8; n] / in rdx = n: u64 / clobber rax, rcx, flags / stack 0 / give forall i in 0..n: dst[i] == src[i]",
            "xor ecx, ecx / test rdx, rdx / je @done / loop @next / inv rcx < n / inv forall i in 0..rcx: dst[i] == src[i] / dec n - rcx / movzx eax, byte [rsi + rcx] / mov byte [rdi + rcx], al / add rcx, 1 / cmp rcx, rdx / jb @next / @done: / ret",
        ),
        "fill" => (
            "in rdi = d: &mut [u8; n] / in rsi = n: u64 / in dl = v: u8 / clobber rcx, flags / stack 0 / give forall i in 0..n: d[i] == v",
"xor ecx, ecx / test rsi, rsi / je @done / loop @next / inv rcx < n / inv forall i in 0..rcx: d[i] == v / dec n - rcx / mov byte [rdi + rcx], dl / add rcx, 1 / cmp rcx, rsi / jb @next / @done: / ret",
        ),
        "fill4" => (
            "in rdi = d: &mut [u8; 4] / in dl = v: u8 / clobber none / stack 0 / give forall i in 0..4: d[i] == v",
            "mov byte [rdi], dl / mov byte [rdi + 1], dl / mov byte [rdi + 2], dl / mov byte [rdi + 3], dl / ret",
        ),
        "inc" => ("in rax = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x < 100 / give r == x + 1", "add rax, 1 / ret"),
        "inc2" => ("in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x < 90 / give r == x + 2", "call inc / call inc / ret"),
        "put" => ("in rdi = d: &mut [u64; 1] / in rax = x: u64 / clobber none / stack 0 / give d[0] == x", "mov qword [rdi], rax / ret"),
        "bump" => ("in rdi = d: &mut [u64; 1] / clobber flags / stack 0 / give old d[0] < MAX => d[0] == old d[0] + 1 / give old d[0] == MAX => d[0] == 0", "add qword [rdi], 1 / ret"),
        "zero_first" => ("in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 0 / need n > 0 / need d[0] == 0 / give r == 0", "movzx eax, byte [rdi] / ret"),
        "small" => ("in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 0 / need n > 0 / give r < n / give d[0] < n => r == d[0] / give d[0] >= n => r == 0", "movzx eax, byte [rdi] / cmp rax, rsi / jb @ok / xor eax, eax / @ok: / ret"),
        // Promises `r < n` and does not keep it.
        "small_wrong" => ("in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 0 / need n > 0 / give r < n / give r == d[0]", "movzx eax, byte [rdi] / ret"),
        "small_unsafe" => ("in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 0 / need n > 0 / give r < n / give r == 0", "movzx eax, byte [rdi + 1] / mov eax, 0 / ret"),
        _ => panic!("{n}"),
    };
    block(n, head, body)
}

/// Run the first block on this CPU beside unmapped pages and compare with the model.
fn runs_natively(blocks: &[Block], more: &[u64]) {
    let b = &blocks[0];
    let f = flow_of(b, blocks).ok().unwrap();
    let mut inputs = interp::small_inputs(b);
    inputs.extend(interp::generated(b, 3, 60));
    let mut rng = Rng(5);
    for n in more {
        let ints: Vec<_> = inputs[0].ints.iter().map(|(k, _)| (k.clone(), *n)).collect();
        let mem = interp::fill(&tenon::contract::regions(b), &ints, &mut rng, 1).unwrap();
        inputs.push(interp::Input { ints, mem });
    }
    let mut ran = 0;
    for i in &inputs {
        // Large counters hit the step limit.
        let Some(want) = interp::run(b, &f, i) else { continue };
        ran += 1;
        let want = want.unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
        for end in [true, false] {
            let Outcome::Ret { before, after, mem } = native::run(b, &f.callees, i, end) else { panic!("crashed on {i:?}") };
            assert_eq!(mem, want.mem, "{i:?}");
            for r in LISTED.into_iter().filter(|r| *r < 16) {
                match b.outs.iter().position(|o| o.reg.0 == r) {
                    Some(k) => assert_eq!(after.r[r as usize] & tenon::term::mask(b.outs[k].reg.1), want.outs[k].1, "{i:?}"),
                    None if b.clobber.contains(&r) => {}
                    None => assert_eq!(before.r[r as usize], after.r[r as usize], "register {r} not preserved"),
                }
            }
        }
    }
    assert!(ran >= 10 || b.ins.is_empty(), "only {ran} inputs");
}

const D8: &str = "in rdi = d: &mut [u8; 8]";
const X: &str = "in rdi = x: u64 / out rax = r: u64";
const DS: &str = "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; n] / in rdx = n: u64";

#[test]
fn accepted() {
    let two = |t: &str| t.replace("X / ", &format!("{X} / "));
    let cases: Vec<(&str, String, &str, &[&str])> = vec![
        // calls
        ("one call", "in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x < 9 / give r == x + 1".into(), "call inc / ret", &["inc"]),
        ("calls that call", "in rax = x: u64 / out rax = r: u64 / clobber flags / stack 16 / need x < 9 / give r == x + 3".into(), "call inc2 / call inc / ret", &["inc", "inc2"]),
        ("two parts of one region, one after the other", format!("{D8} / in sil = a: u8 / in dl = b: u8 / clobber flags / stack 24 / give forall i in 0..4: d[i] == a / give forall i in 4..8: d[i] == b"), "push rdi / push rdx / mov edx, 0 / mov dl, sil / call fill4 / pop rdx / add rdi, 4 / call fill4 / pop rdi / ret", &["fill4"]),
        ("one part copied to another", format!("{D8} / clobber rax, rcx, rdx, rsi, rdi, flags / stack 8 / give forall i in 0..4: d[i] == old d[i] / give forall i in 4..8: d[i] == old d[i - 4]"), "mov rsi, rdi / add rdi, 4 / mov edx, 4 / call copy / ret", &["copy"]),
        ("a copy of a copy", "in rdi = a: &mut [u8; n] / in rsi = b: &[u8; n] / in rbx = c: &mut [u8; n] / in rdx = n: u64 / clobber rax, rcx, rsi, rdi, flags / stack 8 / give forall i in 0..n: a[i] == b[i] / give forall i in 0..n: c[i] == b[i]".into(), "call copy / mov rsi, rdi / mov rdi, rbx / call copy / ret", &["copy"]),
        ("a region at an unknown offset", "in rdi = d: &mut [u8; n] / in rsi = n: u64 / in rcx = k: u64 / clobber rcx, rdx, rsi, rdi, flags / stack 8 / need k <= n / give forall i in 0..k: d[i] == old d[i] / give forall i in k..n: d[i] == 7".into(), "add rdi, rcx / sub rsi, rcx / mov dl, 7 / call fill / ret", &["fill"]),
        ("an empty part past the end", format!("{D8} / clobber rcx, rdx, rsi, rdi, flags / stack 8 / give forall i in 0..8: d[i] == old d[i]"), "lea rdi, [rdi + 100] / xor esi, esi / mov dl, 7 / call fill / ret", &["fill"]),
        ("bytes handed over as a word", format!("{D8} / clobber rax / stack 8 / give forall i in 0..8: d[i] == 0"), "mov eax, 0 / call put / ret", &["put"]),
        ("a call in a loop", "in rdi = n: u64 / out rax = r: u64 / clobber flags / stack 8 / need n > 0 && n < 50 / give r == n".into(), "xor eax, eax / loop @l / inv rax < n / dec n - rax / call inc / cmp rax, rdi / jb @l / ret", &["inc"]),
        ("safety from what a callee promises", "in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 8 / need n > 0 / give d[0] < n => r == d[d[0]] / give d[0] >= n => r == d[0]".into(), "call small / movzx eax, byte [rdi + rax] / ret", &["small"]),
        ("bytes just before and after the written part stay", format!("{D8} / in dl = v: u8 / clobber rdi, flags / stack 8 / give forall i in 0..2: d[i] == old d[i] / give forall i in 2..6: d[i] == v / give forall i in 6..8: d[i] == old d[i]"), "add rdi, 2 / call fill4 / ret", &["fill4"]),
        ("a store after a call", format!("{D8} / in dl = v: u8 / clobber none / stack 8 / give d[0] == 7 / give forall i in 1..4: d[i] == v / give forall i in 4..8: d[i] == old d[i]"), "call fill4 / mov byte [rdi], 7 / ret", &["fill4"]),
        ("a need about memory", format!("{D8} / out rax = r: u64 / clobber rsi / stack 8 / give r == 0 / give d[0] == 0 / give forall i in 1..8: d[i] == old d[i]"), "mov byte [rdi], 0 / mov esi, 8 / call zero_first / ret", &["zero_first"]),
        ("old in a callee means just before that call", "in rdi = d: &mut [u64; 1] / clobber flags / stack 8 / give old d[0] < MAX - 1 => d[0] == old d[0] + 2 / give old d[0] >= MAX - 1 => d[0] == old d[0] - (MAX - 1)".into(), "call bump / call bump / ret", &["bump"]),
        // stack
        ("a register saved around its use", two("X / clobber none / stack 8 / need x < 9 / give r == x"), "push rbx / mov rbx, rdi / mov rax, rbx / pop rbx / ret", &[]),
        ("a pointer saved and restored", format!("{D8} / clobber none / stack 8 / give forall i in 0..8: d[i] == old d[i]"), "push rdi / mov edi, 5 / pop rdi / ret", &[]),
        ("a swap through the stack", "in rdi = x: u64 / in rsi = y: u64 / out rdi = a: u64 / out rsi = b: u64 / clobber none / stack 16 / give a == y / give b == x".into(), "push rdi / push rsi / pop rdi / pop rsi / ret", &[]),
        ("a saved register outlives a loop with its own stack use", "in rdi = n: u64 / out rax = r: u64 / clobber flags / stack 16 / need n > 0 / give r == n".into(), "push rbx / xor ebx, ebx / loop @l / inv rbx < n / dec n - rbx / add rbx, 1 / push rbx / pop rax / cmp rbx, rdi / jb @l / pop rbx / ret", &[]),
        ("a loop that replaces what was pushed before it", "in rdi = n: u64 / out rax = r: u64 / clobber rcx, flags / stack 8 / need n > 0 / give r <= n / give r >= n".into(), "xor ecx, ecx / push rcx / loop @l / inv rcx < n / dec n - rcx / pop rax / add rcx, 1 / push rcx / cmp rcx, rdi / jb @l / pop rax / mov rax, rcx / ret", &[]),
        ("leaving from inside a loop", "in rdi = p: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 8 / need n > 0 / give r <= n / give forall i in 0..r: p[i] != 0 / give r < n => p[r] == 0".into(), "push rbx / xor ebx, ebx / loop @l / inv rbx < n / inv forall i in 0..rbx: p[i] != 0 / dec n - rbx / cmp byte [rdi + rbx], 0 / jne @on / mov rax, rbx / pop rbx / ret / @on: / add rbx, 1 / cmp rbx, rsi / jb @l / mov rax, rbx / pop rbx / ret", &[]),
        // instructions
        ("not", two("X / clobber none / stack 0 / give r == MAX - x"), "mov rax, rdi / not rax / ret", &[]),
        ("neg", two("X / clobber flags / stack 0 / give x == 0 => r == 0 / give x > 0 => r == MAX - x + 1"), "mov rax, rdi / neg rax / ret", &[]),
        ("lea on numbers", two("X / clobber none / stack 0 / need x < 1000 / give r == 5 * x + 7"), "lea rax, [rdi + rdi*4 + 7] / ret", &[]),
        ("shr", two("X / clobber flags / stack 0 / give r <= MAX - 7 && r < 0x2000000000000000 / give r * 8 <= x / give x - r * 8 < 8"), "mov rax, rdi / shr rax, 3 / ret", &[]),
        ("shl and or", "in edi = x: u32 / in esi = y: u32 / out rax = r: u64 / clobber rsi, rdi, flags / stack 0 / give r == x * 0x100000000 + y".into(), "mov edi, edi / mov esi, esi / mov rax, rdi / shl rax, 32 / or rax, rsi / ret", &[]),
        ("rol and bswap undo each other", "in di = x: u16 / out ax = r: u16 / clobber flags / stack 0 / give r == x".into(), "movzx eax, di / bswap eax / rol eax, 16 / rol ax, 8 / ret", &[]),
        ("imul", two("X / clobber none / stack 0 / need x < 0x10000 / give r == x * x").replace("clobber none", "clobber flags"), "mov rax, rdi / imul rax, rdi / ret", &[]),
        ("mul", "in rdi = x: u64 / out rax = r: u64 / out rdx = h: u64 / clobber flags / stack 0 / need x < 0x10000 / give r == x * 3 / give h == 0".into(), "mov eax, 3 / mul rdi / ret", &[]),
        ("cmov picks the smaller", "in rdi = x: u64 / in rsi = y: u64 / out rax = r: u64 / clobber flags / stack 0 / give x <= y => r == x / give x > y => r == y".into(), "mov rax, rdi / cmp rsi, rdi / cmovb rax, rsi / ret", &[]),
        ("two-word addition", "in rdi = a: u64 / in rsi = b: u64 / out rax = lo: u64 / out rdx = hi: u64 / clobber flags / stack 0 / give a <= MAX - b => lo == a + b && hi == 0 / give a > MAX - b => lo == a - (MAX - b) - 1 && hi == 1".into(), "mov rax, rdi / mov edx, 0 / add rax, rsi / adc rdx, 0 / ret", &[]),
        ("borrow", "in rdi = a: u64 / in rsi = b: u64 / out rax = r: u64 / clobber flags / stack 0 / give a < b => r == MAX / give a >= b => r == 0".into(), "mov eax, 0 / cmp rdi, rsi / sbb rax, 0 / ret", &[]),
        ("signed compare", "in rdi = x: u64 / out rax = r: u64 / clobber flags / stack 0 / give x < 0x8000000000000000 => r == x / give x >= 0x8000000000000000 => r == 0".into(), "mov rax, rdi / cmp rdi, 0 / jge @ok / mov eax, 0 / @ok: / ret", &[]),
        ("sar", two("X / clobber flags / stack 0 / give x < 0x8000000000000000 => r == 0 / give x >= 0x8000000000000000 => r == MAX"), "mov rax, rdi / sar rax, 63 / ret", &[]),
        ("a loop closed by jmp", "in rdi = n: u64 / out rax = r: u64 / clobber flags / stack 0 / give r == n".into(), "xor eax, eax / loop @l / inv rax <= n / dec n - rax / cmp rax, rdi / je @done / add rax, 1 / jmp @l / @done: / ret", &[]),
        ("sub and lea on pointers", format!("{D8} / out rax = r: u64 / clobber rdi, flags / stack 0 / give r == d[3] / give forall i in 0..8: d[i] == old d[i]"), "lea rdi, [rdi + 9] / sub rdi, 6 / movzx eax, byte [rdi] / ret", &[]),
    ];
    let mut wrong = vec![];
    let done = tenon::check::in_parallel(cases.len(), |i| {
        let c = check(&program((&cases[i].1, cases[i].2), cases[i].3));
        if !c.ok {
            return Some(format!("{}: {}", cases[i].0, c.json));
        }
        runs_natively(&c.blocks, &[]);
        None
    });
    wrong.extend(done.into_iter().flatten());
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn rejected() {
    let ds = |x: &str| format!("{DS} / {x}");
    let none = "clobber none / stack 0 / give 0 == 0";
    let fl = "in rax = x: u64 / clobber rax, flags / stack 0 / give 0 == 0";
    let cases: Vec<(&str, String, &str, &[&str], &str)> = vec![
        // stack
        ("push left behind", none.replace("stack 0", "stack 8"), "push rax / ret", &[], "E-STACK"),
        ("pop of nothing", "clobber rax / stack 0 / give 0 == 0".into(), "pop rax / ret", &[], "E-STACK"),
        ("different depths at a label", "in rax = x: u64 / clobber flags / stack 8 / give 0 == 0".into(), "test rax, rax / je @a / push rax / @a: / ret", &[], "E-STACK"),
        ("a loop that grows the stack", "in rax = x: u64 / clobber rax, flags / stack 8 / give 0 == 0".into(), "loop @l / inv 0 == 0 / dec rax / push rax / sub rax, 1 / jne @l / ret", &[], "E-STACK"),
        ("stack not declared", none.into(), "push rax / pop rax / ret", &[], "E-STACK"),
        ("stack of a callee not counted", "in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x < 9 / give r == x + 2".into(), "call inc2 / ret", &["inc", "inc2"], "E-STACK"),
        ("saved in one register, restored to another", "clobber none / stack 16 / give 0 == 0".into(), "push rbx / push rbp / pop rbx / pop rbp / ret", &[], "E-CLOBBER"),
        ("junk stays junk on the stack", "clobber rax, rbx, rcx / stack 8 / give 0 == 0".into(), "push rbx / pop rax / mov rcx, rax / ret", &[], "E-JUNK"),
        ("a pushed pointer is still a pointer", ds("clobber rax, flags / stack 8 / give 0 == 0"), "push rsi / pop rax / add rax, rdi / ret", &[], "E-PTR"),
        ("a loop changes what was pushed before it", "in rdi = n: u64 / in rsi = p: &[u8; 1] / clobber rax, rcx, flags / stack 8 / need n > 0 / give 0 == 0".into(), "xor ecx, ecx / push rcx / loop @l / inv rcx < n / dec n - rcx / pop rax / add rcx, 1 / push rcx / cmp rcx, rdi / jb @l / pop rax / mov al, byte [rsi + rax] / ret", &[], "E-BOUNDS"),
        ("a loop reads back what its last pass pushed", "in rdi = n: u64 / in rsi = p: &[u8; 1] / clobber rax, rcx, flags / stack 8 / need n > 0 / give 0 == 0".into(), "xor ecx, ecx / push rcx / loop @l / inv rcx < n / dec n - rcx / pop rax / mov al, byte [rsi + rax] / add rcx, 1 / push rcx / cmp rcx, rdi / jb @l / pop rax / ret", &[], "E-BOUNDS"),
        // calls: shape
        ("no such block", "clobber none / stack 8 / give 0 == 0".into(), "call nothing / ret", &[], "E-CALL"),
        ("a block that calls itself", "clobber none / stack 8 / give 0 == 0".into(), "call t / ret", &[], "E-CALL"),
        ("a number where a pointer belongs", "in rdi = x: u64 / in rax = y: u64 / clobber none / stack 8 / give 0 == 0".into(), "call put / ret", &["put"], "E-PTR"),
        ("a pointer where a number belongs", ds("clobber rax / stack 8 / need n >= 8 / give 0 == 0"), "mov rax, rsi / call put / ret", &["put"], "E-PTR"),
        ("junk as an argument", ds("clobber none / stack 8 / need n >= 8 / give 0 == 0"), "call put / ret", &["put"], "E-JUNK"),
        ("read-only passed as writable", "in rdi = d: &[u64; 1] / in rax = x: u64 / clobber none / stack 8 / give 0 == 0".into(), "call put / ret", &["put"], "E-WRITE"),
        ("reads what the callee clobbered", ds("clobber rax, rcx, flags / stack 8 / give forall i in 0..n: d[i] == s[i]"), "xor ecx, ecx / call copy / mov rax, rcx / ret", &["copy"], "E-JUNK"),
        ("clobbers of the callee not declared", ds("clobber rax, flags / stack 8 / give forall i in 0..n: d[i] == s[i]"), "call copy / ret", &["copy"], "E-CLOBBER"),
        ("flags of the callee not declared", ds("clobber rax, rcx / stack 8 / give forall i in 0..n: d[i] == s[i]"), "call copy / ret", &["copy"], "E-CLOBBER"),
        ("flags across a call", "in rdi = d: &mut [u64; 1] / in rax = x: u64 / clobber flags / stack 8 / give d[0] == x".into(), "test rax, rax / call put / je @a / @a: / ret", &["put"], "E-FLAG"),
        // calls: requirements
        ("one byte more than we have", ds("clobber rax, rcx, rdx, flags / stack 8 / need n < 99 / give 0 == 0"), "add rdx, 1 / call copy / ret", &["copy"], "E-CALL"),
        ("the start moved, the length not", ds("clobber rax, rcx, rsi, flags / stack 8 / give 0 == 0"), "add rsi, 1 / call copy / ret", &["copy"], "E-CALL"),
        ("a fixed size we may not have", "in rdi = d: &mut [u8; n] / in rsi = n: u64 / in rdx = v: u64 / clobber none / stack 8 / give 0 == 0".into(), "call fill4 / ret", &["fill4"], "E-CALL"),
        ("a word at the last seven bytes", "in rdi = d: &mut [u8; 8] / in rax = v: u64 / clobber rdi, flags / stack 8 / give 0 == 0".into(), "add rdi, 1 / call put / ret", &["put"], "E-CALL"),
        ("a region written and read at once", "in rdi = d: &mut [u8; n] / in rdx = n: u64 / clobber rax, rcx, rsi, flags / stack 8 / give 0 == 0".into(), "mov rsi, rdi / call copy / ret", &["copy"], "E-CALL"),
        ("parts that share one byte", format!("{D8} / clobber rax, rcx, rdx, rsi, rdi, flags / stack 8 / give 0 == 0"), "mov rsi, rdi / add rdi, 3 / mov edx, 4 / call copy / ret", &["copy"], "E-CALL"),
        ("a need that can fail", "in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x <= 100 / give r == x + 1".into(), "call inc / ret", &["inc"], "E-CALL"),
        ("a need about memory that can fail", format!("{D8} / out rax = r: u64 / clobber rsi / stack 8 / give r == 0"), "mov esi, 8 / call zero_first / ret", &["zero_first"], "E-CALL"),
        // calls: what is known afterwards
        ("memory the callee wrote is not what it was", format!("{D8} / clobber rax / stack 8 / give forall i in 0..8: d[i] == old d[i]"), "mov eax, 0 / call put / ret", &["put"], "E-GIVE"),
        ("bytes beside the written part are not written", format!("{D8} / in dl = v: u8 / clobber none / stack 8 / give forall i in 0..8: d[i] == v"), "call fill4 / ret", &["fill4"], "E-GIVE"),
        ("old means before the call", "in rdi = d: &mut [u64; 1] / clobber rax / stack 8 / give d[0] == old d[0]".into(), "mov eax, 1 / call put / ret", &["put"], "E-GIVE"),
        ("old in a callee is not the value after the call", "in rdi = d: &mut [u64; 1] / clobber flags / stack 8 / give d[0] == old d[0]".into(), "call bump / ret", &["bump"], "E-GIVE"),
        ("a store after a call counts", format!("{D8} / in dl = v: u8 / clobber none / stack 8 / give forall i in 0..4: d[i] == v / give forall i in 4..8: d[i] == old d[i]"), "call fill4 / mov byte [rdi], 7 / ret", &["fill4"], "E-GIVE"),
        ("a loop forgets what its call writes", "in rdi = d: &mut [u64; 1] / in rcx = n: u64 / clobber rax, rcx, flags / stack 8 / need n > 0 / give d[0] == old d[0]".into(), "loop @l / inv rcx > 0 / dec rcx / mov eax, 0 / call put / sub rcx, 1 / jne @l / ret", &["put"], "E-GIVE"),
        ("a loop left before its call runs again", "in rdi = d: &mut [u64; 1] / in rcx = n: u64 / clobber rax, rcx, flags / stack 8 / give d[0] == old d[0]".into(), "loop @l / inv 0 == 0 / dec rcx / test rcx, rcx / je @done / mov eax, 0 / call put / sub rcx, 1 / jmp @l / @done: / ret", &["put"], "E-GIVE"),
        ("safety from memory that a callee wrote", "in rdi = d: &mut [u64; 1] / in rsi = p: &[u8; 1] / clobber rax / stack 8 / give d[0] == 0".into(), "mov eax, 0 / call put / mov rax, qword [rdi] / mov al, byte [rsi + rax] / ret", &["put"], "E-BOUNDS"),
        // flags
        ("zf after imul", fl.into(), "imul rax, rax / je @a / @a: / ret", &[], "E-FLAG"),
        ("of after a shift", fl.into(), "add rax, 1 / shl rax, 1 / jl @a / @a: / ret", &[], "E-FLAG"),
        ("zf after a rotate alone", fl.into(), "rol rax, 1 / je @a / @a: / ret", &[], "E-FLAG"),
        ("carry never set", fl.into(), "adc rax, 0 / ret", &[], "E-FLAG"),
        ("cmov on unknown flags", "in rax = x: u64 / clobber none / stack 0 / give 0 == 0".into(), "cmove rax, rax / ret", &[], "E-FLAG"),
        // forms
        ("shift by 0", fl.into(), "shl rax, 0 / ret", &[], "E-INSTR"),
        ("shift by the width", fl.into(), "shl eax, 32 / ret", &[], "E-INSTR"),
        ("shift by a register", fl.into(), "shl rax, cl / ret", &[], "E-INSTR"),
        ("lea to 32 bits", fl.into(), "lea eax, [rax] / ret", &[], "E-INSTR"),
        ("cmov from memory", ds("clobber rax, flags / stack 0 / give 0 == 0"), "cmove rax, qword [rsi] / ret", &[], "E-INSTR"),
        ("adc to memory", ds("clobber flags / stack 0 / give 0 == 0"), "adc byte [rdi], 0 / ret", &[], "E-INSTR"),
        ("imul of 32 bits", fl.into(), "imul eax, eax / ret", &[], "E-INSTR"),
        ("push of 32 bits", none.into(), "push eax / ret", &[], "E-INSTR"),
        ("pop to rsp", none.into(), "pop rsp / ret", &[], "E-INSTR"),
        ("rsp in lea", "clobber rax / stack 0 / give 0 == 0".into(), "lea rax, [rsp] / ret", &[], "E-PTR"),
        // pointers and results
        ("a pointer from two pointers", ds("clobber rsi, flags / stack 0 / give 0 == 0"), "sub rsi, rdi / ret", &[], "E-PTR"),
        ("a pointer as an index in lea", ds("clobber rax / stack 0 / give 0 == 0"), "lea rax, [rdx + rsi] / ret", &[], "E-PTR"),
        ("a pointer negated", ds("clobber rsi, flags / stack 0 / give 0 == 0"), "neg rsi / ret", &[], "E-PTR"),
        ("lea moves past the end", ds("clobber rax, rsi / stack 0 / give 0 == 0"), "lea rsi, [rsi + rdx] / mov al, byte [rsi] / ret", &[], "E-BOUNDS"),
        ("mul changes rdx", "in rax = x: u64 / out rax = r: u64 / clobber flags / stack 0 / need x < 9 / give r == x * x".into(), "mul rax / ret", &[], "E-CLOBBER"),
        ("jmp over the rest", "clobber rax / stack 0 / give 0 == 0".into(), "jmp @a / mov eax, 1 / @a: / ret", &[], "E-FLOW"),
        ("signed test for an unsigned bound", ds("clobber rax, flags / stack 0 / give 0 == 0 / need n > 4").replace(" / give 0 == 0 / need n > 4", " / need n > 4 / give 0 == 0").replace("in rdx = n: u64", "in rdx = n: u64 / in rcx = k: u64"), "cmp rcx, rdx / jge @a / mov al, byte [rsi + rcx] / @a: / ret", &[], "E-BOUNDS"),
    ];
    let done = tenon::check::in_parallel(cases.len(), |i| {
        let (why, head, body, rest, code) = &cases[i];
        let c = check(&program((head, body), rest));
        let j = c.json.to_string();
        let has = c.reports.first().is_some_and(|r| r.problems.iter().any(|p| p.d.code == *code)) || (c.reports.is_empty() && j.contains(code));
        let safe_code = ["E-GIVE", "E-INSTR"].contains(code) || why.contains("need about memory");
        let level = c.reports.first().map_or(Level::None, |r| r.level);
        let bad = !has || j.contains("E-INTERNAL") || c.ok || (!safe_code && level != Level::None);
        bad.then(|| format!("{why}: wanted {code}, got {j}"))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
    println!("{} rejected", cases.len());
}

// ---- levels ----

const USES_SMALL: &str = "in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 8 / need n > 0 / give r == d[0]";

#[test]
fn a_caller_is_no_better_than_what_it_calls() {
    let get = |c: &Checked, id: &str| {
        let r = c.reports.iter().find(|r| r.id == id).unwrap();
        (r.level, r.held_back_by.clone())
    };
    let small = vec!["small_wrong".to_string()];

    // The callee's promise is false. The caller only passes the result on, so it stays safe.
    let c = check(&program((USES_SMALL, "call small_wrong / ret"), &["small_wrong"]));
    assert!(!c.ok);
    assert_eq!(get(&c, "small_wrong"), (Level::Safe, vec![]), "{}", c.json);
    assert_eq!(get(&c, "t"), (Level::Safe, small.clone()), "{}", c.json);

    // Now the caller's own access is in bounds only if the promise holds.
    let head = USES_SMALL.replace("give r == d[0]", "give 0 == 0");
    let c = check(&program((&head, "call small_wrong / movzx eax, byte [rdi + rax] / ret"), &["small_wrong"]));
    assert_eq!(get(&c, "t"), (Level::None, small), "{}", c.json);

    // A callee that is not safe makes every caller unsafe, at any distance.
    let far = block("far", &USES_SMALL.replace("stack 8", "stack 16").replace("d[0]", "0"), "call t / ret");
    let src = program((&USES_SMALL.replace("d[0]", "0"), "call small_unsafe / ret"), &["small_unsafe"]) + "\n" + &far;
    let c = check(&src);
    assert_eq!(get(&c, "small_unsafe").0, Level::None);
    assert_eq!(get(&c, "t"), (Level::None, vec!["small_unsafe".into()]), "{}", c.json);
    assert_eq!(get(&c, "far"), (Level::None, vec!["t".into()]), "{}", c.json);

    // Two blocks that call each other.
    let ring = |a: &str, b: &str| block(a, "clobber none / stack 8 / give 0 == 0", &format!("call {b} / ret"));
    let c = check(&[ring("a", "b"), ring("b", "a"), ring("c", "a")].join("\n"));
    assert!(c.reports.iter().all(|r| r.level == Level::None), "{}", c.json);
    assert!(["a", "b"].iter().all(|n| c.reports.iter().any(|r| r.id == *n && r.problems[0].d.code == "E-CALL")));
}

/// A false promise that contradicts the caller's other facts must not make the caller look proven.
#[test]
fn impossible_promises_prove_nothing() {
    let liar = block("liar", "in rdi = x: u64 / clobber none / stack 0 / give x < x", "ret");
    let t = block("t", "in rdi = x: u64 / in rsi = d: &[u8; 1] / clobber rax / stack 8 / give 0 == 1", "call liar / mov al, byte [rsi + rdi] / ret");
    let c = check(&(t + "\n" + &liar));
    assert!(!c.ok);
    assert!(c.reports.iter().all(|r| r.level == Level::None || r.id == "liar" && r.level == Level::Safe), "{}", c.json);
}

/// `zero_first` returns 0 only if its `need` about memory holds, and L0 does not check such lines.
/// So nothing about safety may follow from what it gives.
#[test]
fn a_need_about_memory_carries_no_safety() {
    let body = "call zero_first / movzx eax, byte [rdi + rax] / ret";
    let head = "in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 8 / need n > 0 / give r == d[0]";
    for need in ["need n > 0", "need n > 0 / need d[0] == 0"] {
        let c = check(&program((&head.replace("need n > 0", need), body), &["zero_first"]));
        assert_eq!(c.reports[0].level, Level::None, "{}", c.json);
        assert!(c.reports[0].problems.iter().any(|p| p.d.code == "E-BOUNDS"), "{}", c.json);
    }
}

/// Callers can be written while a callee's body is still wrong, even if it cannot run at all.
#[test]
fn a_broken_callee_body_does_not_spoil_the_caller() {
    let head = |stack: u8| format!("out rax = r: u64 / clobber flags / stack {stack} / give r == 0");
    let t = block("t", &head(8), "call h / ret");
    for body in ["mov rax, rbx / ret", "xor eax, eax / loop @l / inv 0 == 0 / dec 0 / jmp @l", "add rax, 1 / pop rcx / ret"] {
        let src = format!("{t}\n{}", block("h", &head(0), body));
        let scope = Scope { only: Some(&["t"]), ..Default::default() };
        let c = check_part(&src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
        assert!(c.ok && c.json.to_string().contains(r#""assumes":["h"]"#), "{body}: {}", c.json);
        let c = check(&src);
        assert!(!c.ok && !c.json.to_string().contains("E-INTERNAL"), "{body}: {}", c.json);
        assert_eq!(c.reports[0].held_back_by, ["h"], "{body}: {}", c.json);
    }
}

#[test]
fn a_partial_check_says_so() {
    let src = program(("in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x < 9 / give r == x + 1", "call inc / ret"), &["inc", "put"]);
    let only = |names: &[&str]| {
        let scope = Scope { only: Some(names), ..Default::default() };
        check_part(&src, &scope, None, &Opts::default(), &mut Solver::new().unwrap())
    };
    let c = only(&["t"]);
    let j = c.json.to_string();
    assert_eq!((c.reports.len(), c.reports[0].level), (1, Level::Proven));
    assert!(j.contains(r#""assumes":["inc"]"#) && j.contains(r#""unchecked":["inc","put"]"#), "{j}");
    let j = only(&["inc", "t"]).json.to_string();
    assert!(!j.contains("assumes") && j.contains(r#""unchecked":["put"]"#), "{j}");
    assert!(!check(&src).json.to_string().contains("unchecked"));
}

/// Same report, in file order, however the threads are scheduled.
#[test]
fn parallel_checks_repeat() {
    let names = ["copy", "fill", "fill4", "inc", "inc2", "put", "small", "small_wrong", "zero_first"];
    let src = names.map(helper).join("\n");
    let first = check(&src);
    assert_eq!(first.reports.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), names);
    for _ in 0..3 {
        assert_eq!(check(&src).json, first.json);
    }
    for (n, r) in names.iter().zip(&first.reports) {
        if *n != "inc2" {
            assert_eq!((check(&helper(n)).reports[0].level, *n), (r.level, *n));
        }
    }
}

/// Proofs that need a lucky solver choice would break when an unrelated line changes.
#[test]
fn proofs_do_not_depend_on_the_solver_seed() {
    let mut src: Vec<String> = ["copy", "fill", "inc", "inc2", "put", "small"].map(helper).to_vec();
    for n in ["find_byte", "swap_words", "copy_into_strong"] {
        src.push(std::fs::read_to_string(format!("{}/samples/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap());
    }
    for seed in [1, 7, 12345] {
        let mut sv = Solver::new().unwrap();
        sv.seed = Some(seed);
        let c = check_source(&src.join("\n"), &mut sv);
        assert!(c.ok, "seed {seed}: {}", c.json);
    }
    let mut sv = Solver::new().unwrap();
    sv.seed = Some(3);
    let x = tenon::term::var(64);
    assert!(matches!(sv.sat(&[tenon::term::ult(x, tenon::term::b64(5))], &[x]), Verdict::Refuted(v) if v[0] < 5), "the option is understood");
}

/// Make `clobber` and `stack` say what the body does, so that only the rules about
/// memory, calls and results are left to fail. None if it breaks a rule that needs no solver.
fn fit_header(text: &str, callees: &[Block]) -> Option<Block> {
    let mut b = parse(text).ok()?.remove(0);
    b.clobber = LISTED.into_iter().filter(|r| *r < 16 && !b.outs.iter().any(|o| o.reg.0 == *r)).collect();
    b.clobber_flags = true;
    loop {
        let found = match flow_of(&b, callees) {
            Err(e) => e,
            Ok(f) => match tenon::symex::run(&b, &f, &tenon::symex::entry(&b)) {
                Ok(_) => return parse(&print_block(&b)).ok().map(|mut v| v.remove(0)),
                Err(d) => vec![d],
            },
        };
        for d in found {
            let word = |after: &str| d.msg.split(after).nth(1).map(|t| t.trim_end_matches('`').to_string());
            match d.code {
                "E-STACK" => b.stack = word("must say `stack ")?.parse().ok()?,
                "E-CLOBBER" if d.msg.contains("never changes the flags") => b.clobber_flags = false,
                "E-CLOBBER" => {
                    let r = reg(d.msg.strip_suffix(" always keeps its entry value; do not list it")?)?;
                    b.clobber.retain(|c| *c != r.0);
                }
                _ => return None,
            }
        }
    }
}

/// Break good callers at random. Whatever is still called safe must run without fault on this CPU.
#[test]
fn accepted_mutants_never_misbehave() {
    let read_msg = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/evidence/samples/read_msg.tn")).unwrap();
    let saved = block(
        "t",
        "in rdi = d: &mut [u8; n] / in rsi = n: u64 / in dl = v: u8 / clobber rcx, flags / stack 24 / need n > 3 / give forall i in 0..4: d[i] == v / give forall i in 4..n: d[i] == old d[i]",
        "push rdi / push rsi / mov esi, 2 / call fill / lea rdi, [rdi + 2] / call fill / pop rsi / pop rdi / ret",
    );
    let programs = [(read_msg, "copy"), (saved, "fill")];
    let swaps = [
        ("jae ", "ja "), ("ja ", "jae "), ("je ", "jne "), ("jae ", "jge "), (", 1", ", 2"), (", 2", ", 1"), ("+ 2", "+ 3"), ("rdx", "rcx"),
        ("rcx", "rdx"), ("rdi", "rsi"), ("rsi", "rdi"), ("push", "pop"), ("pop", "push"), ("add", "sub"), ("mov", "cmovb"), ("byte", "word"),
    ];
    let jobs = tenon::check::in_parallel(4, |job| {
        let (first, callee) = &programs[job % 2];
        let (mut accepted, mut rejected) = (0, 0);
        let good: Vec<String> = first.lines().map(String::from).collect();
        let start = good.iter().position(|l| l == "{").unwrap() + 1;
        let callees = parse(&helper(callee)).unwrap();
        let mut sv = Solver::new().unwrap();
        let mut r = Rng(77 + job as u64);
        for _ in 0..60 {
            let mut m = good.clone();
            for _ in 0..1 + r.next() % 2 {
                let i = start + (r.next() as usize) % (m.len() - start - 1);
                match r.next() % 4 {
                    0 => drop(m.remove(i)),
                    1 => m.swap(i, (i + 1).min(good.len() - 3)),
                    _ => {
                        let fit: Vec<_> = swaps.iter().filter(|x| m[i].contains(x.0)).collect();
                        if !fit.is_empty() {
                            let (a, b) = fit[r.next() as usize % fit.len()];
                            m[i] = m[i].replacen(a, b, 1);
                        }
                    }
                }
            }
            let Some(b) = fit_header(&(m.join("\n") + "\n"), &callees) else {
                rejected += 1;
                continue;
            };
            let text = print_block(&b);
            let c = check_source(&format!("{text}\n{}", print(&callees)), &mut sv);
            assert!(!c.json.to_string().contains("E-INTERNAL"), "{text}\n{}", c.json);
            if c.reports[0].level == Level::None {
                rejected += 1;
                continue;
            }
            accepted += 1;
            let f = flow_of(&b, &c.blocks).ok().unwrap();
            for i in interp::small_inputs(&b).iter().step_by(9).take(20) {
                let out = native::run(&b, &f.callees, i, true);
                let Outcome::Ret { mem, .. } = out else { panic!("{out:?}\n{text}") };
                if let Some(Ok(d)) = interp::run(&b, &f, i) {
                    assert_eq!(d.mem, mem, "{text}");
                }
            }
        }
        (accepted, rejected)
    });
    println!("accepted and rejected: {jobs:?}");
    assert!(jobs.iter().all(|j| j.0 > 0 && j.1 > 0), "{jobs:?}");
}

// ---- commands ----

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str, src: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-calls-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("p.tn"), src).unwrap();
        Dir(d)
    }
    fn tenon(&self, args: &[&str], input: &str) -> (i32, J) {
        let mut a = args.to_vec();
        a.insert(1, "p.tn");
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon"));
        let mut c = c.args(a).current_dir(&self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
        let o = c.wait_with_output().unwrap();
        let t = String::from_utf8(o.stdout).unwrap();
        (o.status.code().unwrap(), json::parse(t.trim_end()).unwrap_or_else(|| panic!("not our JSON: {t}")))
    }
    fn block(&self, id: &str) -> (Block, String, String) {
        let b = parse(&std::fs::read_to_string(self.0.join("p.tn")).unwrap()).unwrap().into_iter().find(|b| b.name == id).unwrap();
        let (r, c) = (tenon::edit::rev(&b), tenon::edit::crev(&b));
        (b, r, c)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn has(j: &J, t: &str) -> bool {
    j.to_string().contains(t)
}
fn three() -> String {
    program(("in rax = x: u64 / out rax = r: u64 / clobber flags / stack 8 / need x < 99 / give r == x + 1", "call inc / ret"), &["inc", "put"])
}

#[test]
fn read_shows_callers_and_callees() {
    let d = Dir::new("read", &three());
    let (code, j) = d.tenon(&["read"], "");
    assert_eq!(code, 0);
    assert!(has(&j, r#""calls":["inc"]"#) && has(&j, r#""called_by":["t"]"#), "{j}");
    let (_, j) = d.tenon(&["read", "t"], "");
    let (inc, _, crev) = d.block("inc");
    assert!(has(&j, &crev) && has(&j, &json::s(print_header(&inc)).to_string()), "{j}");
}

#[test]
fn edits_look_at_calls() {
    let d = Dir::new("edit", &three());
    // A body edit checks that block alone.
    let (_, rev, crev) = d.block("inc");
    let body = helper("inc").replace("add rax, 1", "sub rax, -1");
    let (code, j) = d.tenon(&["edit", "inc", "--as", "ann", "--base", &rev], &body);
    assert!(code == 0 && !has(&j, "\"callers\""), "{j}");

    // A new header is tried on the callers before anyone approves it.
    let (_, rev, _) = d.block("inc");
    let narrow = body.replace("need x < 100", "need x < 50");
    let (code, j) = d.tenon(&["edit", "inc", "--as", "ann", "--base", &rev, "--why", "smaller"], &narrow);
    let J::Arr(callers) = j.get("callers").unwrap() else { panic!("{j}") };
    assert_eq!(callers.len(), 1);
    assert!(code == 1 && has(&callers[0], r#""id":"t""#) && has(&callers[0], "E-CALL"), "{j}");

    // Text written against another header of the callee is refused.
    let (t, rev, _) = d.block("t");
    let text = print_block(&t).replace("  call inc\n", "  push rbx\n  pop rbx\n  call inc\n");
    let (code, j) = d.tenon(&["edit", "t", "--as", "bob", "--base", &rev, "--uses", "inc=0123456789abcdef"], &text);
    assert!(code == 1 && has(&j, "E-STALE-DEP") && has(&j, &crev), "{j}");
    assert_eq!(d.block("t").1, rev, "nothing changed");
    let (code, j) = d.tenon(&["edit", "t", "--as", "bob", "--base", &rev, "--uses", &format!("inc={crev}")], &text);
    assert!(code == 0 && has(&j, r#""assumes":["inc"]"#), "{j}");

    // A block in use cannot be removed.
    let (_, rev, _) = d.block("inc");
    let (code, j) = d.tenon(&["remove", "inc", "--as", "ann", "--base", &rev, "--why", "unused"], "");
    assert!(code == 1 && has(&j, "still called by t"), "{j}");
}

#[test]
fn run_list_and_trace_follow_calls() {
    let d = Dir::new("run", &three());
    let (code, j) = d.tenon(&["run", "t", "x=41"], "");
    assert!(code == 0 && has(&j, r#""out":{"r":42}"#) && has(&j, r#""model_agrees":true"#), "{j}");
    let (_, j) = d.tenon(&["list", "t"], "");
    assert!(has(&j, r#"{"at":0,"bytes":"e801000000","text":"call inc"}"#) && has(&j, r#""then":[{"id":"inc","at":6}]"#), "{j}");
    let (code, j) = d.tenon(&["run", "inc", "--trace", "x=4"], "");
    assert!(code == 0 && has(&j, r#""text":"add rax, 1","set":{"rax":5,"flags":"cf=0 zf=0 sf=0 of=0"}"#), "{j}");

    // A block that fails its checks can be traced up to the broken rule, but not run.
    let bad = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/samples/copy_over.tn")).unwrap();
    let d = Dir::new("trace", &bad);
    let input = ["n=1", "src=0x07"];
    let (code, j) = d.tenon(&[&["run", "copy_over", "--trace"][..], &input].concat(), "");
    assert!(code == 1 && has(&j, r#""stopped":{"line":16,"code":"E-BOUNDS","region":"src","offset":1,"size":1}"#), "{j}");
    assert!(has(&j, r#""dst byte 0":"07""#), "{j}");
    let (code, j) = d.tenon(&[&["run", "copy_over"][..], &input].concat(), "");
    assert!(code == 1 && !has(&j, "\"out\""), "{j}");
}

#[test]
fn known_facts_at_a_line() {
    let d = Dir::new("known", &helper("copy"));
    let line = |t: &str| (1 + helper("copy").lines().position(|l| l.trim() == t).unwrap()).to_string();
    let (code, j) = d.tenon(&["known", &line("movzx eax, byte [rsi + rcx]")], "");
    assert_eq!(code, 0);
    assert!(has(&j, r#""rcx":"rcx@next""#) && has(&j, r#""rsi":"&src""#) && has(&j, "\"rcx@next < n\""), "{j}");
    assert!(!has(&j, "\"rax\""), "rax is junk there: {j}");
    // On the way into the loop and after a pass.
    let (_, j) = d.tenon(&["known", &line("loop @next")], "");
    let J::Arr(ways) = j.get("ways").unwrap() else { panic!("{j}") };
    assert_eq!(ways.len(), 2, "{j}");
    assert!(has(&ways[0], r#""rcx":"0""#) && has(&ways[1], "rcx@next + 1"), "{j}");
    let (code, j) = d.tenon(&["known", "2"], "");
    assert!(code == 1 && has(&j, "header"), "{j}");
}
