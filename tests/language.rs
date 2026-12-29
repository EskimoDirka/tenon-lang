//! What contracts can say beyond sums and comparisons: bit operations, choices, wide
//! numbers, sequences and secrets. The three real routines at the end use all of them.
use std::collections::HashMap;
use tenon::check::{check_source, Checked, Level};
use tenon::contract::{regions, resolve, Cx, Formula, NoValue, Seqs, World};
use tenon::interp::Rng;
use tenon::solve::{Solver, Verdict};
use tenon::syntax::*;
use tenon::term::*;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn program(n: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/programs/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn codes(c: &Checked) -> Vec<(&'static str, usize)> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| (p.d.code, p.d.line))).collect()
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}

// ---- the solver's reading and the test runner's reading of a line agree ----

/// A random number, wide or not, over `n`, `m`, `b` (bytes), `w` (u64) and the sequences `q` and `p`.
fn number(r: &mut Rng, wide: bool, depth: u32) -> String {
    let small = |r: &mut Rng| ["0", "1", "2", "3", "n", "(m & 3)", "(b[1] & 3)"][r.next() as usize % 7].to_string();
    if depth == 0 {
        return match r.next() % 8 {
            _ if wide => ["w[0..2]", "w[1..4]", "w[0..4]", "both"][r.next() as usize % 4].into(),
            0 => format!("{:#x}", r.next()),
            1 => "MAX".into(),
            2 => format!("b[{}]", small(r)),
            3 => format!("w[{}]", small(r)),
            4 => format!("q[{}]", small(r)),
            5 => format!("p[{}]", small(r)),
            6 => "m".into(),
            _ => small(r),
        };
    }
    let d = depth - 1;
    let one = |r: &mut Rng| number(r, false, d);
    if wide {
        let (x, y) = (r.next() % 3 > 0, r.next() % 3 > 0);
        let (a, b) = (number(r, x || !y, d), number(r, y, d));
        return match r.next() % 3 {
            0 => format!("({a} + {b})"),
            1 => format!("({a} - {b})"),
            _ => format!("(if {} then {a} else {b})", truth(r, d)),
        };
    }
    let (a, b) = (one(r), one(r));
    match r.next() % 9 {
        0 => format!("({a} + {b})"),
        1 => format!("({a} - {b})"),
        2 => format!("({a} * {b})"),
        3 => format!("({a} & {b})"),
        4 => format!("({a} | {b})"),
        5 => format!("({a} ^ {b})"),
        6 => format!("({a} >> {b})"),
        7 => format!("({a} >> {})", r.next() % 70),
        _ => format!("(if {} then {a} else {b})", truth(r, d)),
    }
}
fn truth(r: &mut Rng, depth: u32) -> String {
    let d = depth.saturating_sub(1);
    if depth > 0 && r.next() % 3 == 0 {
        let (a, b) = (truth(r, d), truth(r, d));
        return match r.next() % 4 {
            0 => format!("({a} && {b})"),
            1 => format!("({a} || {b})"),
            2 => format!("({a} => {b})"),
            _ => format!("(if {} then {a} else {b})", truth(r, d)),
        };
    }
    let wide = r.next() % 2 == 0;
    let rel = ["==", "!=", "<", "<=", ">", ">="][r.next() as usize % 6];
    let flip = r.next() % 2 == 0;
    let (a, b) = (number(r, wide && flip, d), number(r, wide && !flip, d));
    format!("({a} {rel} {b})")
}

#[test]
fn both_readings_agree() {
    let head = "in rdi = b: &[u8; n] / in rsi = n: u64 / in rdx = m: u64 / in rcx = w: &[u64; 4] / clobber none / stack 0 / def both = w[0..2] + w[2..4] / \
         need n == 4 / seq q[0] = m >> 3, q[k + 1] = (q[k] >> 1) ^ (if (q[k] & 1) == (b[k] & 1) then MAX else k), k < n / \
         seq p[0] = 1, p[k + 1] = if p[k] < 1000 then p[k] * (q[k] & 15) + q[k + 1] % 1 else k, k < 3";
    let head = head.replace(" + q[k + 1] % 1", " + (q[k + 1] >> 40)");
    let mut sv = Solver::new().unwrap();
    let mut r = Rng(11);
    let mut met = [0; 3];
    for _ in 0..600 {
        let line = truth(&mut r, 3);
        let src = block(&format!("{head} / give {line}"), "ret");
        let b = &parse(&src).unwrap_or_else(|d| panic!("{line}: {}", d.msg))[0];
        resolve(b).unwrap_or_else(|d| panic!("{line}: {}", d.msg));
        assert_eq!(parse(&print_block(b)).unwrap()[0].give[0].e, b.give[0].e, "{line}");
        let rs = regions(b);
        let few = |r: &mut Rng| [0, 1, u64::MAX, r.next(), r.next() % 9][r.next() as usize % 5];
        let ints = [("n", 4u64), ("m", few(&mut r))];
        let bytes: Vec<u8> = (0..4).map(|_| r.next() as u8).collect();
        let words: Vec<u8> = (0..4).flat_map(|_| few(&mut r).to_le_bytes()).collect();
        let mem = [bytes, words];
        let w = World {
            b,
            regions: &rs,
            ints: &|n| ints.iter().find(|x| x.0 == n).map(|x| x.1),
            reg: &|_| None,
            now: &mem,
            entry: &mem,
            seqs: &Seqs::default(),
        };
        let says = w.truth(&b.give[0].e);

        let names: HashMap<String, T> = ints.iter().map(|(n, v)| (n.to_string(), b64(*v))).collect();
        let full = |m: &Vec<u8>| m.iter().enumerate().fold(arr_var(), |a, (i, x)| store(a, b64(i as u64), bv(8, *x as u64)));
        let arrs: Vec<T> = mem.iter().map(full).collect();
        let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &arrs, entry: &arrs, view: &[] };
        let (f, def) = cx.formula(&b.give[0].e);
        let mut is = |t: T| sv.prove(&[], false, &Formula::plain(t), &[], &[]) == Verdict::Proved;
        let defined = all(&def.iter().map(|g| g.m).collect::<Vec<T>>());
        match says {
            Ok(v) => assert!(is(defined) && is(if v { f.m } else { not(f.m) }), "{line} is {v} for {ints:?} {mem:?}"),
            Err(NoValue::Undefined) => assert!(is(not(defined)), "{line} is undefined for {ints:?} {mem:?}"),
            Err(NoValue::TooLong) => panic!("{line}"),
        }
        met[says.map_or(2, |v| v as usize)] += 1;
    }
    println!("false, true, undefined: {met:?}");
    assert!(met.iter().all(|n| *n > 60), "{met:?}");
}

// ---- small programs ----

const X: &str = "in rdi = x: u64 / out rax = r: u64";
const W: &str = "in rdi = d: &mut [u64; 2] / in rsi = a: &[u64; 2]";

#[test]
fn accepted_lines() {
    for (why, head, body) in [
        ("bit operations", format!("{X} / clobber flags / stack 0 / give r == (((x >> 8) & 255) | 1) ^ 2"), "mov rax, rdi / shr rax, 8 / and eax, 255 / or eax, 1 / xor eax, 2 / ret"),
        ("a shift by a checked amount", "in rdi = x: u64 / in rsi = k: u64 / clobber none / stack 0 / need k < 64 / give x >> k <= x".into(), "ret"),
        ("a choice", format!("{X} / clobber rdi, flags / stack 0 / give r == (if x < 9 then x else 9)"), "mov rax, rdi / mov edi, 9 / cmp rax, rdi / cmovae rax, rdi / ret"),
        ("a choice between claims", format!("{X} / clobber none / stack 0 / give if x == 0 then r == 0 else r == x"), "mov rax, rdi / ret"),
        ("a wide copy", format!("{W} / clobber rax / stack 0 / give d[0..2] == a[0..2]"), "mov rax, qword [rsi] / mov qword [rdi], rax / mov rax, qword [rsi + 8] / mov qword [rdi + 8], rax / ret"),
    ] {
        let src = print_block(&parse(&block(&head, body)).unwrap()[0]);
        let c = check(&src);
        assert!(c.ok, "{why}: {}", c.json);
    }
}

#[test]
fn rejected_lines() {
    let x = |g: &str| format!("{X} / clobber none / stack 0 / {g}");
    let w = |g: &str| format!("{W} / clobber none / stack 0 / {g}");
    let s = |g: &str| format!("in rdi = s: &[u8; n] / in rsi = n: u64 / clobber none / stack 0 / {g} / give n == n");
    let mut wrong = vec![];
    for (why, head, code) in [
        ("shift by 64", x("give r == x >> 64"), "C-UNDEF"),
        ("shift by any number", x("give r == 1 >> x"), "C-UNDEF"),
        ("two kinds of bit operation", x("give r == x & 1 | 2"), "E-PARSE"),
        ("bit operation on truth", x("give r == (x == 1) & 1"), "E-PARSE"),
        ("if without brackets", x("give r == if x == 0 then 1 else x"), "E-PARSE"),
        ("if without else", x("give r == (if x == 0 then 1)"), "E-PARSE"),
        ("if on a number", x("give r == (if x then 1 else 2)"), "E-PARSE"),
        ("a number and a truth", x("give r == (if x == 0 then 1 else x == 2)"), "E-PARSE"),
        ("forall in a branch", s("give if n == 0 then n == 0 else forall i in 0..n: s[i] == 0"), "E-PARSE"),
        ("branch that overflows", x("give r == (if x > 0 then x + 1 else 0)"), "C-UNDEF"),
        ("wide difference below zero", w("give d[0..2] == a[0..2] - 1"), "C-UNDEF"),
        ("wide past the end", w("give d[0..3] == a[0..2]"), "C-UNDEF"),
        ("wide of one", w("give d[0..1] == a[0..2]"), "E-PARSE"),
        ("wide backwards", w("give d[1..0] == a[0..2]"), "E-PARSE"),
        ("wide of nothing, at the top", w("give d[0xffffffffffffffff..0xffffffffffffffff] == 0"), "E-PARSE"),
        ("wide of two at the top", w("give d[0xfffffffffffffffd..0xffffffffffffffff] == 0"), "C-UNDEF"),
        ("wide of bytes", s("give s[0..4] == 0"), "E-PARSE"),
        ("wide up to a name", s("give s[0..n] == 0"), "E-PARSE"),
        ("wide product", w("give d[0..2] == a[0..2] * 2"), "E-PARSE"),
        ("wide bits", w("give d[0..2] == a[0..2] & 1"), "E-PARSE"),
        ("wide as an index", w("give d[a[0..2]] == 0"), "E-PARSE"),
        ("wide against truth", w("give a[0..2] == (d[0] == 1)"), "E-PARSE"),
        ("wide of what cannot change", w("give d[0..2] == old a[0..2]"), "E-PARSE"),
        ("sequence past its end", s("seq q[0] = 0, q[k + 1] = q[k] ^ s[k], k < n / give q[n + 1] == 0"), "C-UNDEF"),
        ("step past the region", s("seq q[0] = 0, q[k + 1] = q[k] ^ s[k + 1], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("step that can overflow", s("seq q[0] = 0, q[k + 1] = q[k] + s[k], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("start that can overflow", s("seq q[0] = 0 - n, q[k + 1] = q[k], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("step from two before", s("seq q[0] = 0, q[k + 1] = q[k - 1], k < n"), "E-PARSE"),
        ("step from itself", s("seq q[0] = 0, q[k + 1] = q[k + 1], k < n"), "E-PARSE"),
        ("start from itself", s("seq q[0] = q[0], q[k + 1] = q[k], k < n"), "E-PARSE"),
        ("sequence that comes later", s("seq p[0] = 0, p[k + 1] = q[k], k < n / seq q[0] = 0, q[k + 1] = q[k], k < n"), "E-PARSE"),
        ("sequence in a need", s("need q[0] == 0 / seq q[0] = 0, q[k + 1] = q[k], k < n"), "E-PARSE"),
        ("sequence named twice", s("seq q[0] = 0, q[k + 1] = q[k], k < n / seq q[0] = 0, q[k + 1] = q[k], k < n"), "E-PARSE"),
        ("sequence named as a region", s("seq s[0] = 0, s[k + 1] = s[k], k < n"), "E-PARSE"),
        ("variable named as an input", s("seq q[0] = 0, q[n + 1] = q[n], n < n"), "E-PARSE"),
        ("two names in one sequence", s("seq q[0] = 0, p[k + 1] = q[k], k < n"), "E-PARSE"),
        ("another variable at the end", s("seq q[0] = 0, q[k + 1] = q[k], j < n"), "E-PARSE"),
        ("sequence that starts at 1", s("seq q[1] = 0, q[k + 1] = q[k], k < n"), "E-PARSE"),
        ("old sequence", s("seq q[0] = 0, q[k + 1] = q[k], k < n / give old q[0] == 0"), "E-PARSE"),
        ("sequence over an output", x("seq q[0] = r, q[k + 1] = q[k], k < 9 / give r == x"), "E-PARSE"),
        ("true where a number belongs", s("seq q[0] = 0, q[k + 1] = (q[k] == 0), k < n"), "E-PARSE"),
        ("secret output", x("give r == x / secret r"), "E-PARSE"),
        ("secret twice", x("give r == x / secret x / secret x"), "E-PARSE"),
    ] {
        let c = check(&block(&head, "ret"));
        let j = c.json.to_string();
        if c.ok || !j.contains(&format!("\"code\":\"{code}\"")) || j.contains("E-INTERNAL") {
            wrong.push(format!("{why}: wanted {code}, got {j}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The contract says a sum of bytes modulo 2^32. Wrong code, wrong loop facts and a wrong start are refused.
#[test]
fn sequences_describe_loops() {
    let good = "block sum\n  in rdi = s: &[u8; n]\n  in rsi = n: u64\n  out rax = r: u64\n  clobber rcx, rdx, flags\n  stack 0\n  seq q[0] = 7, q[k + 1] = q[k] + s[k] & 0xffffffff, k < n\n  give r == q[n]\n{\n  mov eax, 7\n  xor ecx, ecx\n  test rsi, rsi\n  je @done\nloop @next\n  inv rcx < n\n  inv rax == q[rcx]\n  dec n - rcx\n  movzx edx, byte [rdi + rcx]\n  add eax, edx\n  add rcx, 1\n  cmp rcx, rsi\n  jb @next\n@done:\n  ret\n}\n";
    // `q[k]` may be any number as far as the definition knows, so the plain sum can overflow.
    assert_eq!(codes(&check(good))[0].0, "C-UNDEF");
    let good = &good.replace("q[k] + s[k] &", "(q[k] & 0xffffffff) + s[k] &");
    let c = check(good);
    assert!(c.ok, "{}", c.json);
    for (a, b, code) in [
        ("mov eax, 7", "mov eax, 6", "E-INV"),
        ("add eax, edx", "sub eax, edx", "E-INV"),
        ("add eax, edx", "add rax, rdx", "E-INV"),
        ("inv rax == q[rcx]", "inv rax <= 0xffffffff", "E-GIVE"),
        ("give r == q[n]", "give r <= q[n] || r > q[n]", "C-WEAK"),
        ("jb @next\n@done:", "jb @next\n  add rax, 1\n@done:", "E-GIVE"),
    ] {
        let c = check(&good.replacen(a, b, 1));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{b}: {}", c.json);
    }
    // Another start makes another sequence, with the same step.
    let q = good.lines().find(|l| l.starts_with("  seq")).unwrap();
    let two = good.replace(q, &format!("{q}\n{}", q.replace("q[", "p[").replace("= 7", "= 8")));
    assert!(check(&two).ok);
    let c = check(&two.replace("give r == q[n]", "give r == p[n]"));
    assert_eq!(codes(&c), [("E-GIVE", 9)], "{}", c.json);
}

/// A caller sees the callee's sequences through the callee's header, over the bytes it passes.
#[test]
fn sequences_cross_calls() {
    let callee = "block parity\n  in rdi = s: &[u8; n]\n  in rsi = n: u64\n  out rax = r: u64\n  clobber rcx, rdx, flags\n  stack 0\n  seq q[0] = 0, q[k + 1] = q[k] ^ s[k], k < n\n  give r == q[n]\n{\n  xor eax, eax\n  xor ecx, ecx\n  test rsi, rsi\n  je @done\nloop @next\n  inv rcx < n\n  inv rax == q[rcx]\n  dec n - rcx\n  movzx edx, byte [rdi + rcx]\n  xor rax, rdx\n  add rcx, 1\n  cmp rcx, rsi\n  jb @next\n@done:\n  ret\n}\n";
    let caller = |give: &str, len: u32| format!("block two\n  in rdi = t: &[u8; 4]\n  out rax = r: u64\n  clobber rcx, rdx, rsi, rdi, flags\n  stack 8\n  give {give}\n{{\n  add rdi, 1\n  mov esi, {len}\n  call parity\n  ret\n}}\n\n{callee}");
    let c = check(&caller("r == t[1] ^ t[2]", 2));
    assert!(c.ok, "{}", c.json);
    for (give, len) in [("r == t[0] ^ t[1]", 2), ("r == t[1] ^ t[2]", 3), ("r == t[1] ^ t[2]", 1)] {
        let c = check(&caller(give, len));
        assert!(codes(&c).iter().any(|x| x.0 == "E-GIVE"), "{give}: {}", c.json);
    }
}

// ---- secrets ----

#[test]
fn secrets_stay_out_of_jumps_and_addresses() {
    let head = "in rdi = d: &mut [u64; 2] / in rsi = key: &[u64; 2] / in rdx = x: u64 / in rcx = pub: u64 / out rax = r: u64 / clobber CLOB / stack ST / give 0 == 0 / loose d / loose r / secret key / secret x";
    let run = |clob: &str, st: &str, body: &str| {
        let c = check(&block(&head.replace("CLOB", clob).replace("ST", st), body));
        let leaks = codes(&c).iter().filter(|x| x.0 == "E-SECRET").count();
        // `loose` without approval is the only other complaint.
        assert!(codes(&c).iter().all(|x| ["E-SECRET", "E-APPROVAL"].contains(&x.0)), "{body}: {}", c.json);
        assert_eq!(leaks > 0, c.reports[0].level == Level::None, "{body}: {}", c.json);
        assert!(c.json.to_string().contains("timing-independent-of-values"));
        leaks
    };
    for (clob, st, body) in [
        ("flags", "0", "mov rax, rdx / add rax, qword [rsi + 8] / cmp rax, rcx / cmovb rax, rcx / mov qword [rdi], rax / ret"),
        ("flags", "0", "mov rax, rdx / test rcx, rcx / je @a / mov rax, qword [rsi] / @a: / ret"),
        // What a secret register held before does not matter once it is overwritten.
        ("rdx, flags", "0", "mov rax, rdx / xor edx, edx / mov rdx, qword [rdi + rdx*8] / ret"),
        ("r8, flags", "0", "mov r8, rdx / xor r8, r8 / mov rax, qword [rdi + r8*8] / test r8, r8 / je @a / @a: / ret"),
        ("rbx, rcx, flags", "8", "push rdx / push rcx / pop rbx / pop rax / and ecx, 1 / test rbx, rbx / je @a / @a: / ret"),
    ] {
        let st = if body.contains("push") { "16" } else { st };
        assert_eq!(run(clob, st, body), 0, "{body}");
    }
    for (clob, st, body) in [
        ("flags", "0", "mov rax, rdx / test rdx, rdx / je @a / @a: / ret"),
        ("flags", "0", "mov rax, rcx / cmp qword [rsi], 0 / je @a / @a: / ret"),
        ("rdx, flags", "0", "mov rax, rcx / and edx, 1 / mov rax, qword [rdi + rdx*8] / ret"),
        ("rdx, flags", "0", "mov rax, rcx / and edx, 1 / mov qword [rdi + rdx*8], rcx / ret"),
        ("rdx, rdi, flags", "0", "mov rax, rcx / and edx, 8 / add rdi, rdx / mov rax, qword [rdi] / ret"),
        ("rdx, r8, flags", "0", "mov rax, rcx / and edx, 1 / lea r8, [rdi + rdx*8] / mov rax, qword [r8] / ret"),
        // Through memory, the stack, flags, the upper part of a register, and the high half of a product.
        ("r8, flags", "0", "mov rax, rcx / mov qword [rdi], rdx / mov r8, qword [rdi + 8] / test r8, r8 / je @a / @a: / ret"),
        ("rbx, flags", "8", "mov rax, rcx / push rdx / pop rbx / test rbx, rbx / je @a / @a: / ret"),
        ("r8, flags", "0", "mov rax, rcx / xor r8d, r8d / cmp rdx, rcx / adc r8, 0 / test r8, r8 / je @a / @a: / ret"),
        ("r8, r9, flags", "0", "mov rax, rcx / mov r9d, 5 / cmp rdx, rcx / cmovb r9, rcx / xor r8d, r8d / test r9, r9 / je @a / @a: / ret"),
        ("rdx, flags", "0", "mov rax, rcx / mov dl, 0 / test rdx, rdx / je @a / @a: / ret"),
        ("rdx, flags", "0", "mov rax, rcx / mul rdx / test rdx, rdx / je @a / @a: / ret"),
        // The rotate leaves zf as the compare set it.
        ("r8, flags", "0", "mov rax, rcx / mov r8, rcx / test rdx, rdx / rol r8, 1 / je @a / @a: / ret"),
        // Only one of the ways to the jump brings a secret.
        ("r8, flags", "0", "mov rax, rcx / mov r8, rcx / test rcx, rcx / je @b / mov r8, rdx / @b: / test r8, r8 / je @a / @a: / ret"),
        // Around a loop: public on the first pass only.
        ("r8, r9, flags", "0", "mov rax, rcx / xor r8d, r8d / xor r9d, r9d / loop @l / inv r9 < 2 / dec 2 - r9 / test r8, r8 / je @a / @a: / mov r8, rdx / add r9, 1 / cmp r9, 2 / jb @l / ret"),
    ] {
        assert!(run(clob, st, body) > 0, "{body}");
    }
}

/// A callee has to promise the same, and what it returns counts as secret.
#[test]
fn secrets_cross_calls_only_where_the_callee_agrees() {
    let callee = |secret: &str| format!("block twice\n  in rdi = x: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n  give r == (x & 255) * 2\n{secret}{{\n  movzx eax, dil\n  lea rax, [rax + rax]\n  ret\n}}\n");
    let caller = |rest: &str| format!("block f\n  in rdi = k: u64\n  out rax = r: u64\n  clobber none\n  stack 8\n  give r == (k & 255) * 2\n  secret k\n{{\n  call twice\n{rest}  ret\n}}\n\n");
    let c = check(&(caller("") + &callee("  secret x\n")));
    assert!(c.ok, "{}", c.json);
    let c = check(&(caller("") + &callee("")));
    assert_eq!(codes(&c), [("E-SECRET", 9)], "{}", c.json);
    let c = check(&(caller("  test rax, rax\n  je @a\n@a:\n") + &callee("  secret x\n")));
    assert_eq!(codes(&c), [("E-CLOBBER", 4), ("E-SECRET", 11)], "{}", c.json);
}

// ---- the three real routines ----

#[test]
fn real_routines_are_proven() {
    for n in ["parse_u64", "mod_add256", "crc32"] {
        let c = check(&program(n));
        assert!(c.ok, "{n}: {}", c.json);
    }
}

/// SPEC.md shows their headers.
#[test]
fn the_spec_shows_real_headers() {
    let spec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/SPEC.md")).unwrap();
    for n in ["mod_add256", "crc32"] {
        assert!(spec.contains(&format!("```text\n{}```", print_header(&parse(&program(n)).unwrap()[0]))), "{n}");
    }
}

#[test]
fn broken_routines_are_refused() {
    for (n, a, b, code) in [
        ("crc32", "0xedb88320\n  shr", "0xedb88321\n  shr", "E-INV"),
        ("crc32", "  not eax\n", "", "E-GIVE"),
        ("mod_add256", "sbb rax, 0", "sbb rax, 1", "E-GIVE"),
        ("mod_add256", "adc r11", "add r11", "E-GIVE"),
        ("mod_add256", "  cmovae r8, rbx\n", "  jb @x\n  mov r8, rbx\n@x:\n", "E-SECRET"),
        ("parse_u64", "cmp r8, 5", "cmp r8, 6", "E-INV"),
        ("parse_u64", "cmp r8, 9", "cmp r8, 10", "E-INV"),
        ("parse_u64", "ja @done\n@add", "jae @done\n@add", "E-GIVE"),
    ] {
        let good = program(n);
        assert!(good.contains(a), "{n}: {a}");
        let c = check(&good.replacen(a, b, 1));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{n}, {b}: {}", c.json);
    }
}
