//! What contracts can say beyond sums and comparisons: bit operations, choices, wide
//! numbers, sequences and secrets. The three real routines at the end use all of them.
use std::collections::HashMap;
use tenon::check::{check_source, Checked, Level};
use tenon::contract::{regions, resolve, Cx, Formula, NoValue, Seqs, World};
use tenon::interp::Rng;
use tenon::solve::{Solver, Verdict};
use tenon::symex::Fact;
use tenon::syntax::*;
use tenon::term::*;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn program(n: &str) -> String {
    std::fs::read_to_string(format!("{}/programs/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn codes(c: &Checked) -> Vec<(&'static str, usize)> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| (p.d.code, p.d.line))).collect()
}
fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    // ` / ` ends a line here, so a division is written as `÷`.
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body)).replace('÷', "/")
}

// ---- the solver's reading and the test runner's reading of a line agree ----

/// A random number, wide or not, over `n`, `m`, `b` (bytes), `w` (u64) and the sequences `q` and `p`.
fn number(r: &mut Rng, wide: bool, depth: u32) -> String {
    let small = |r: &mut Rng| ["0", "1", "2", "3", "n", "(m & 3)", "(b[1] & 3)"][r.next() as usize % 7].to_string();
    if depth == 0 {
        return match r.next() % 8 {
            _ if wide => {
                let some = ["w[0..2]", "w[1..4]", "w[0..4]", "both", "w[(m & 1)..(m & 1) + 3]", "t[(m & 15)..(m & 15) + 16]",
                    "0x3fffffffffffffffffffffffffffffffb", "0x8000000000000000000000000000000000000000"];
                some[r.next() as usize % some.len()].into()
            }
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
        if r.next() % 5 == 0 {
            return format!("wed({}, {})", one(r), one(r));
        }
        let (a, b) = (number(r, x || !y, d), number(r, y, d));
        let by = ["pole", "0x7fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffed", "0x100000000000000000000000000000000", "0x1fffffffffffffffd"];
        let mut by = || by[r.next() as usize % 4];
        let (p, p2) = (by(), by());
        return match r.next() % 7 {
            4 => format!("({} % {p})", number(r, y, d)),
            // All parts of a remainder, side by side, but not at the lowest place.
            6 => format!("((({b} % {p}) * 0x{:x} - {}) % {p2})", 1u128 << (r.next() % 2 * 64), r.next() % 2),
            5 => format!("({} & {})", number(r, true, d), number(r, true, d)),
            0 => format!("({a} + {b})"),
            1 => format!("({a} - {b})"),
            2 => format!("({a} * {b})"),
            _ => format!("(if {} then {a} else {b})", truth(r, d)),
        };
    }
    let (a, b) = (one(r), one(r));
    match r.next() % 14 {
        12 => format!("({} & {a})", number(r, true, d)),
        13 => {
            let long = r.next() % 2 == 0;
            format!("({} % 0x10000000000000000)", number(r, long, d))
        }
        11 => format!("pick({a}, {b})"),
        9 => format!("({a} ÷ {b})"),
        10 => format!("({a} % {b})"),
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
    if depth > 0 && r.next() % 6 == 0 {
        return format!("fits({})", number(r, false, d));
    }
    let wide = r.next() % 2 == 0;
    let rel = ["==", "!=", "<", "<=", ">", ">="][r.next() as usize % 6];
    let flip = r.next() % 2 == 0;
    let (a, b) = (number(r, wide && flip, d), number(r, wide && !flip, d));
    format!("({a} {rel} {b})")
}

#[test]
fn both_readings_agree() {
    let head = "in rdi = b: &[u8; n] / in rsi = n: u64 / in rdx = m: u64 / in rcx = w: &[u64; 4] / in r8 = t: &[u8; 32] / clobber none / stack 0 / def both = w[0..2] + w[2..4] / \
         def fits(x) = !(x > 3 || b[x] < 100) / def pick(x, y) = if fits(y) then b[y] + x else y - x / def wed(x, y) = if x > 9 then w[1..3] * pick(y, x & 3) else both + y / \
         def pole = 0x3fffffffffffffffffffffffffffffffb / need n == 4 / seq q[0] = m >> 3, q[k + 1] = (q[k] >> 1) ^ (if (q[k] & 1) == (b[k] & 1) then MAX else k), k < n / \
         seq p[0] = 1, p[k + 1] = if p[k] < 1000 then p[k] * (q[k] & 15) + q[k + 1] % 1 else k, k < 3";
    let head = head.replace(" + q[k + 1] % 1", " + (q[k + 1] >> 40)");
    let mut sv = Solver::new().unwrap();
    sv.rests = 100;
    let mut r = Rng(11);
    let mut met = [0; 3];
    let mut some = [0; 3];
    for k in 0..1000 {
        // Every third line speaks of several elements.
        let word = ["", "forall", "exists"][if k % 3 > 0 { 0 } else { 1 + k / 3 % 2 }];
        let line = match word {
            "" => truth(&mut r, 3),
            _ => format!("{}{word} i in {}..{}: {}", ["", "m > 9 => "][k % 2], k % 2, ["n", "3", "n - 1"][k % 5 % 3], truth(&mut r, 1 + k as u32 % 2).replace('m', "i")),
        };
        let src = block(&format!("{head} / give {line}"), "ret");
        let b = &parse(&src).unwrap_or_else(|d| panic!("{line}: {}", d.msg))[0];
        resolve(b).unwrap_or_else(|d| panic!("{line}: {}", d.msg));
        assert_eq!(parse(&print_block(b)).unwrap()[0].give[0].e, b.give[0].e, "{line}");
        let rs = regions(b);
        let few = |r: &mut Rng| [0, 1, u64::MAX, r.next(), r.next() % 9][r.next() as usize % 5];
        let ints = [("n", 4u64), ("m", few(&mut r))];
        let bytes: Vec<u8> = (0..4).map(|_| r.next() as u8).collect();
        let words: Vec<u8> = (0..4).flat_map(|_| few(&mut r).to_le_bytes()).collect();
        let text: Vec<u8> = (0..32).map(|_| r.next() as u8).collect();
        let mem = [bytes, words, text];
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
        if !word.is_empty() {
            // The body need not make sense past the element that settles it, but only a line that
            // makes sense everywhere is ever used.
            let at: Vec<T> = (0..5).map(b64).collect();
            let mut shows = |facts: &[Fact], g: &Formula| sv.prove(facts, false, g, &at, &[]) == Verdict::Proved;
            let bad = shows(&def.iter().cloned().map(Fact::new).collect::<Vec<_>>(), &Formula::plain(bool(false)));
            let good = def.iter().all(|g| shows(&[], g));
            assert!(good != bad, "{line} for {ints:?} {mem:?}");
            if good {
                let claim = cx.claim(&b.give[0].e);
                let denied: Vec<Fact> = claim.denied.into_iter().map(Fact::new).collect();
                // As a goal, and as a fact that is false.
                let (yes, no) = (shows(&denied, &claim.goal), shows(&[Fact::new(f)], &Formula::plain(bool(false))));
                let says = says.unwrap_or_else(|_| panic!("{line} for {ints:?} {mem:?}"));
                assert_eq!((yes, no), (says, !says), "{line} for {ints:?} {mem:?}");
            }
            some[if bad { 2 } else { says.unwrap() as usize }] += 1;
            continue;
        }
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
    println!("the same with forall and exists: {some:?}");
    assert!(met.iter().all(|n| *n > 60) && some.iter().all(|n| *n > 30), "{met:?} {some:?}");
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
        ("quotient and remainder", "in rdi = a: u64 / in rsi = b: u64 / out rax = q: u64 / out rdx = m: u64 / clobber flags / stack 0 / need b > 0 / give q == a ÷ b / give m == a % b".into(), "mov rax, rdi / xor edx, edx / div rsi / ret"),
        ("a digit", format!("{X} / clobber rdx, rdi, flags / stack 0 / give r == 48 + x ÷ 10 % 10"), "mov rax, rdi / xor edx, edx / mov edi, 10 / div rdi / xor edx, edx / div rdi / mov rax, rdx / add rax, 48 / ret"),
        ("a wide copy", format!("{W} / clobber rax / stack 0 / give d[0..2] == a[0..2]"), "mov rax, qword [rsi] / mov qword [rdi], rax / mov rax, qword [rsi + 8] / mov qword [rdi + 8], rax / ret"),
    ] {
        let src = print_block(&parse(&block(&head, body)).unwrap()[0]);
        let c = check(&src);
        assert!(c.ok, "{why}: {}", c.json);
    }
}

/// Reading a line takes no longer than its length says. A sum of 190 signs once took twice as long for each of them.
#[test]
fn long_sums_are_read_at_once() {
    let c = check(&block(&format!("{X} / clobber none / stack 0 / give r == x{}", " + 0".repeat(190)), "mov rax, rdi / ret"));
    assert!(c.ok, "{}", c.json);
    let c = check(&block(&format!("{X} / clobber none / stack 0 / give r == x{} + (x == 0)", " + 0".repeat(180)), "ret"));
    assert!(c.json.to_string().contains("`x == 0` must be a number"), "{}", c.json);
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
        ("division by any number", x("give r == 5 ÷ x"), "C-UNDEF"),
        ("remainder by any number", x("give r == 5 % x"), "C-UNDEF"),
        ("a wide quotient", w("give d[0] == a[0..2] ÷ 2"), "E-PARSE"),
        ("a comment", x("give r == x ÷÷ the same"), "E-PARSE"),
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
        ("wide product past the end", w("give d[0..2] == a[0..3] * 2"), "C-UNDEF"),
        ("wide product of truth", w("give d[0..2] == a[0..2] * (a[0] == 1)"), "E-PARSE"),
        ("wide product as a number", w("give d[0] == a[0..2] * 2 | 1"), "E-PARSE"),
        ("exists beside something", s("give n == 0 || exists i in 0..n: s[i] == 0"), "E-PARSE"),
        ("exists before =>", s("give (exists i in 0..n: s[i] == 0) => n > 0"), "E-PARSE"),
        ("not exists", s("give !(exists i in 0..n: s[i] == 0)"), "E-PARSE"),
        ("exists for each", s("give forall k in 0..n: exists i in 0..n: s[i] == s[k]"), "E-PARSE"),
        ("each of some", s("give exists k in 0..n: forall i in 0..n: s[i] <= s[k]"), "E-PARSE"),
        ("exists in a sequence", s("seq q[0] = 0, q[k + 1] = (exists i in 0..n: s[i] == 0), k < n"), "E-PARSE"),
        ("exists of a number", s("give exists i in 0..n: s[i]"), "E-PARSE"),
        ("exists past the end", s("give exists i in 0..n + 1: s[i] == 0"), "C-UNDEF"),
        ("exists in nothing", s("need exists i in n..n: s[i] == 0"), "C-VACUOUS"),
        ("wide bits", w("give d[0..2] == a[0..2] | 1"), "E-PARSE"),
        ("wide as an index", w("give d[a[0..2]] == 0"), "E-PARSE"),
        ("wide against truth", w("give a[0..2] == (d[0] == 1)"), "E-PARSE"),
        ("wide of what cannot change", w("give d[0..2] == old a[0..2]"), "E-PARSE"),
        ("sequence past its end", s("seq q[0] = 0, q[k + 1] = q[k] ^ s[k], k < n / give q[n + 1] == 0"), "C-UNDEF"),
        ("step past the region", s("seq q[0] = 0, q[k + 1] = q[k] ^ s[k + 1], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("step that can overflow", s("seq q[0] = 0, q[k + 1] = q[k] + s[k], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("start that can overflow", s("seq q[0] = 0 - n, q[k + 1] = q[k], k < n / give q[n] <= MAX"), "C-UNDEF"),
        ("step from two before", s("seq q[0] = 0, q[k + 1] = q[k - 1], k < n"), "C-UNDEF"),
        ("step from itself", s("seq q[0] = 0, q[k + 1] = q[k + 1], k < n"), "C-UNDEF"),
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

/// What a loop has written so far can also be counted from where it started: `buf[p + i]`.
#[test]
fn elements_counted_from_elsewhere() {
    let clear = "block clear_part\n  in rdi = buf: &mut [u8; len]\n  in rsi = len: u64\n  in rdx = p: u64\n  in rcx = n: u64\n  clobber rax, r8, flags\n  stack 0\n  need p <= len && n <= len - p\n  give forall i in 0..len: buf[i] == (if i >= p && i < p + n then 0 else old buf[i])\n{\n  xor eax, eax\nloop @next\n  inv rax <= n\n  inv forall i in 0..rax: buf[p + i] == 0\n  inv forall i in 0..len: i < p || i >= p + rax => buf[i] == old buf[i]\n  dec n - rax\n  cmp rax, rcx\n  jae @done\n  lea r8, [rdx + rax]\n  mov byte [rdi + r8], 0\n  add rax, 1\n  jmp @next\n@done:\n  ret\n}\n";
    for inv in ["forall i in 0..rax: buf[p + i] == 0", "forall i in p..p + rax: buf[i] == 0"] {
        let c = check(&clear.replacen("forall i in 0..rax: buf[p + i] == 0", inv, 1));
        assert!(c.ok && c.reports[0].level == Level::Proven, "{inv}: {}", c.json);
    }
    // Wrong only for lengths that no run tries, so the solver has to refuse these. It names an
    // example, and says that it can be wrong.
    let late = |what: &str| format!("@done:\n  cmp rcx, 3000000\n  jb @end\n{what}@end:\n  ret\n");
    for what in ["  mov byte [rdi + rdx], 1\n", "  mov byte [rdi + rdx + 9], 1\n"] {
        let c = check(&clear.replacen("@done:\n  ret\n", &late(what), 1));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == "E-GIVE"), "{what}: {}", c.json);
        assert!(c.json.to_string().contains("was used for few elements only"), "{what}: {}", c.json);
    }
    let weak = clear.replacen("  inv forall i in 0..rax: buf[p + i] == 0\n", "  inv forall i in 0..rax: buf[p + i] == 0 || i > 3000000\n", 1);
    let c = check(&weak);
    assert!(!c.ok && codes(&c).iter().any(|x| x.0 == "E-GIVE"), "{}", c.json);
}

/// `exists` in every place where it may stand, as something to show and as something to rely on.
#[test]
fn exists_is_shown_and_used() {
    let same = "block same_bytes\n  in rdi = a: &[u8; n]\n  in rsi = b: &[u8; n]\n  in rdx = n: u64\n  out rax = r: u64\n  clobber rcx, r8, flags\n  stack 0\n  give r <= 1\n  give r == 1 => forall i in 0..n: a[i] == b[i]\n  give r == 0 => exists i in 0..n: a[i] != b[i]\n{\n  xor ecx, ecx\n  test rdx, rdx\n  je @yes\nloop @next\n  inv rcx < n\n  inv forall i in 0..rcx: a[i] == b[i]\n  dec n - rcx\n  mov r8b, byte [rdi + rcx]\n  cmp r8b, byte [rsi + rcx]\n  jne @no\n  add rcx, 1\n  cmp rcx, rdx\n  jb @next\n@yes:\n  mov eax, 1\n  ret\n@no:\n  mov eax, 0\n  ret\n}\n";
    let c = check(same);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    for (a, b, code) in [
        ("  je @yes", "  jne @yes", "E-INV"),
        ("  jb @next\n@yes:\n  mov eax, 1", "  jb @next\n@yes:\n  mov eax, 0", "E-GIVE"),
        ("  jne @no", "  jb @no", "E-INV"),
        ("  inv forall i in 0..rcx: a[i] == b[i]\n", "", "E-GIVE"),
        // Without the way back from 0, both answers fit when the bytes differ.
        ("  give r == 0 => exists i in 0..n: a[i] != b[i]\n", "", "C-WEAK"),
        ("exists i in 0..n: a[i] != b[i]", "exists i in 0..n: a[i] <= b[i]", "E-GIVE"),
        ("exists i in 0..n: a[i] != b[i]", "exists i in 1..n: a[i] != b[i]", "E-GIVE"),
    ] {
        let c = check(&same.replacen(a, b, 1));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{b}: {}", c.json);
    }

    // A search for a byte that is there: `exists` as a fact, in a `need` and in an `inv`. Its
    // caller has to show it. Safety still needs the compare with n, since it never rests on
    // what memory holds.
    let find = "block find_zero\n  in rdi = s: &[u8; n]\n  in rsi = n: u64\n  out rax = r: u64\n  clobber flags\n  stack 0\n  need n > 0\n  need exists i in 0..n: s[i] == 0\n  give r < n\n  give s[r] == 0\n  give forall i in 0..r: s[i] != 0\n{\n  xor eax, eax\nloop @next\n  inv rax < n\n  inv exists i in rax..n: s[i] == 0\n  inv forall i in 0..rax: s[i] != 0\n  dec n - rax\n  cmp byte [rdi + rax], 0\n  je @done\n  add rax, 1\n  cmp rax, rsi\n  jb @next\n@done:\n  ret\n}\n";
    let c = check(find);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    for (a, b) in [
        ("  need exists i in 0..n: s[i] == 0\n", "  need n > 1\n"),
        ("  need exists i in 0..n: s[i] == 0\n", "  need exists i in 0..n: s[i] == 1\n"),
        ("inv exists i in rax..n: s[i] == 0", "inv exists i in rax..n - 1: s[i] == 0"),
        ("inv exists i in rax..n: s[i] == 0", "inv exists i in 0..rax: s[i] == 0"),
        ("  add rax, 1\n", "  add rax, 2\n"),
        ("  cmp rax, rsi\n  jb @next\n", "  jmp @next\n"),
    ] {
        let c = check(&find.replacen(a, b, 1));
        assert!(!c.ok && codes(&c).iter().any(|x| ["E-INV", "E-GIVE"].contains(&x.0)), "{b}: {}", c.json);
    }
    let caller = |zero: &str| format!("block f\n  in rdi = t: &mut [u8; 9]\n  out rax = r: u64\n  clobber rsi, flags\n  stack 8\n  give r < 9\n  give t[r] == 0\n  give forall i in 0..r: t[i] != 0\n  loose t\n  loose r\n{{\n{zero}  mov esi, 9\n  call find_zero\n  ret\n}}\n\n{find}");
    let ok = |c: &Checked| codes(c).iter().all(|x| x.0 == "E-APPROVAL");
    let c = check(&caller("  mov byte [rdi + 8], 0\n"));
    assert!(ok(&c), "{}", c.json);
    for zero in ["", "  mov byte [rdi + 8], 1\n"] {
        let c = check(&caller(zero));
        assert!(codes(&c).iter().any(|x| x.0 == "E-CALL"), "{zero}: {}", c.json);
    }

    // True, but no line names an element, so the solver has none to show. The message must not call it false.
    let c = check(&block("in rdi = a: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber none / stack 0 / need n > 0 / give r == n / give exists i in 0..n: a[i] >= 0", "mov rax, rsi / ret"));
    let p = &c.reports[0].problems[0].d;
    assert!(p.code == "E-GIVE" && p.msg.contains("were tried for `exists`"), "{}", c.json);
}

/// Multiplication of numbers of several registers: rows of one element each, then the rows together.
#[test]
fn wide_products_are_proven() {
    let mut row = String::new();
    let mut calls = String::new();
    for k in 0..4 {
        let at = |r: &str| if k == 0 { format!("[{r}]") } else { format!("[{r} + {}]", 8 * k) };
        row += &format!("  mov rax, qword {}\n  mul rcx\n", at("rsi"));
        row += if k > 0 { "  add rax, r8\n  adc rdx, 0\n" } else { "" };
        row += &format!("  add qword {}, rax\n  adc rdx, 0\n  mov r8, rdx\n", at("rdi"));
        calls += &format!("  mov rcx, qword {}\n  call mul_row\n  add rdi, 8\n", at("r9"));
    }
    let good = format!("block mul_256\n  in rdi = d: &mut [u64; 8]\n  in rsi = a: &[u64; 4]\n  in rdx = b: &[u64; 4]\n  clobber rax, rcx, rdx, rdi, r8, r9, flags\n  stack 8\n  give d[0..8] == a[0..4] * b[0..4]\n{{\n  mov r9, rdx\n  mov qword [rdi], 0\n  mov qword [rdi + 8], 0\n  mov qword [rdi + 16], 0\n  mov qword [rdi + 24], 0\n{calls}  ret\n}}\n\nblock mul_row\n  in rdi = d: &mut [u64; 5]\n  in rsi = a: &[u64; 4]\n  in rcx = x: u64\n  clobber rax, rdx, r8, flags\n  stack 0\n  give d[0..5] == old d[0..4] + a[0..4] * x\n{{\n{row}  mov qword [rdi + 32], r8\n  ret\n}}\n");
    let c = check(&good);
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
    let last = good.rfind("  adc rdx, 0\n").unwrap();
    let lost = good[..last].to_string() + &good[last + 13..];
    for bad in [
        lost,
        good.replacen("  adc rdx, 0\n", "", 1),
        good.replacen("  mov rcx, qword [r9 + 16]\n", "  mov rcx, qword [r9 + 8]\n", 1),
        good.replacen("  mov qword [rdi + 24], 0\n", "", 1),
        good.replacen("a[0..4] * x", "a[0..4] * x + 1", 1),
        good.replacen("a[0..4] * b[0..4]", "a[0..4] * b[0..3]", 1),
    ] {
        let c = check(&bad);
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == "E-GIVE"), "{bad}: {}", c.json);
    }
}

/// Writes a number as decimal digits, the last one at the end of the buffer.
const WRITE_U64: &str = "\
block write_u64
  in rdi = d: &mut [u8; n]
  in rsi = n: u64
  in rcx = x: u64
  out rax = r: u64
  clobber rcx, rdx, rsi, r8, flags
  stack 0
  need n > 0
  seq q[0] = x, q[k + 1] = q[k] / 10, k < n
  give r == MAX => forall k in 1..n + 1: q[k] > 0
  give r == MAX => forall i in 0..n: d[i] == 48 + q[n - 1 - i] % 10
  give r != MAX => r < n
  give r != MAX => q[n - r] == 0
  give r != MAX => forall k in 1..n - r: q[k] > 0
  give r != MAX => forall i in r..n: d[i] == 48 + q[n - 1 - i] % 10
  give r != MAX => forall i in 0..r: d[i] == old d[i]
{
  mov r8d, 10
loop @next
  inv 0 < rsi
  inv rsi <= n
  inv r8 == 10
  inv rcx == q[n - rsi]
  inv forall k in 1..n - rsi + 1: q[k] > 0
  inv forall i in rsi..n: d[i] == 48 + q[n - 1 - i] % 10
  inv forall i in 0..rsi: d[i] == old d[i]
  dec rsi
  mov rax, rcx
  xor edx, edx
  div r8
  mov rcx, rax
  add dl, 48
  sub rsi, 1
  mov byte [rdi + rsi], dl
  test rcx, rcx
  je @done
  test rsi, rsi
  jne @next
  mov rax, -1
  ret
@done:
  mov rax, rsi
  ret
}
";

/// `div` with everything that can go wrong with it, and a routine that needs it.
#[test]
fn division_is_checked() {
    let safe = |need: &str, body: &str| {
        let c = check(&block(&format!("in rdi = a: u64 / in rsi = b: u64 / in rcx = p: &[u8; 1] / out rax = q: u64 / clobber rdx, flags / stack 0 / need a <= 99{need} / give q == q / loose q"), body));
        if let Some(x) = ["E-INSTR", "E-PARSE"].into_iter().find(|x| c.json.to_string().contains(x)) {
            return vec![x];
        }
        codes(&c).iter().filter(|x| !["E-APPROVAL", "C-WEAK"].contains(&x.0)).map(|x| x.0).collect::<Vec<_>>()
    };
    let none: [&str; 0] = [];
    assert_eq!(safe(" / need b > 0", "mov rax, rdi / xor edx, edx / div rsi / ret"), none);
    // An own check will do as well.
    assert_eq!(safe("", "mov rax, rdi / test rsi, rsi / je @no / xor edx, edx / div rsi / @no: / ret"), none);
    for (need, body, code) in [
        ("", "mov rax, rdi / xor edx, edx / div rsi / ret", "E-DIV"),
        ("", "mov rax, rdi / xor edx, edx / div rdx / ret", "E-DIV"),
        (" / need b > 0", "mov rax, rdi / mov edx, 1 / div rsi / ret", "E-DIV"),
        (" / need b > 0", "mov rax, rdi / mov rdx, rdi / div rsi / ret", "E-DIV"),
        // The remainder of the first is in the way of the second.
        (" / need b > 1", "mov rax, rdi / xor edx, edx / div rsi / div rsi / ret", "E-DIV"),
        (" / need b > 0", "mov rax, rdi / div rsi / ret", "E-JUNK"),
        (" / need b > 0", "xor edx, edx / div rsi / ret", "E-JUNK"),
        ("", "mov rax, rdi / xor edx, edx / div rcx / ret", "E-PTR"),
        (" / need b > 0", "mov rax, rdi / xor edx, edx / div rsi / jb @a / @a: / ret", "E-FLAG"),
        (" / need b > 0", "mov eax, edi / xor edx, edx / div esi / ret", "E-INSTR"),
        (" / need b > 0", "mov rax, rdi / xor edx, edx / div qword [rcx] / ret", "E-PARSE"),
        (" / need b > 0", "mov rax, rdi / xor edx, edx / div 10 / ret", "E-PARSE"),
    ] {
        let got = safe(need, body);
        assert!(got.contains(&code), "{body}: {got:?}");
    }

    // What the walk asks, without the runs, which find most of these first. The solver finds each of them false.
    let e_div = |src: &str| -> Vec<(String, bool)> {
        let b = parse(src).unwrap().remove(0);
        let obs = tenon::symex::run(&b, &tenon::calls::flow_of(&b, &[]).ok().unwrap(), &tenon::symex::entry(&b)).unwrap();
        let mut sv = Solver::new().unwrap();
        let of = obs.into_iter().filter(|o| o.d.code == "E-DIV");
        of.map(|o| (o.d.msg.clone(), sv.prove(&o.facts, true, &o.goal, &o.cands, &[]) == tenon::solve::Verdict::Proved)).collect()
    };
    let head = "in rdi = a: u64 / in rsi = b: u64 / in rdx = h: u64 / out rax = q: u64 / clobber rdx, flags / stack 0 / give q == q";
    let (high, zero) = ("rdx must be 0 at a `div`".to_string(), "rsi can be 0 here, and a `div` by 0 stops the program".to_string());
    assert_eq!(e_div(&block(head, "mov rax, rdi / div rsi / ret")), [(high.clone(), false), (zero.clone(), false)]);
    assert_eq!(e_div(&block(head, "mov rax, rdi / xor edx, edx / div rsi / ret")), [(high.clone(), true), (zero.clone(), false)]);
    // The runs give the same reason.
    for (set, why) in [("mov edx, 1", &high), ("xor edx, edx", &zero)] {
        let c = check(&block(head, &format!("mov rax, rdi / {set} / div rsi / ret")));
        let d = &c.reports[0].problems[0].d;
        assert_eq!((d.code, &d.msg), ("E-DIV", why), "{}", c.json);
    }

    // A run says so too.
    let b = parse(&block("in rdi = a: u64 / in rsi = b: u64 / in rdx = h: u64 / out rax = q: u64 / clobber rdx, flags / stack 0 / give q == q", "mov rax, rdi / div rsi / ret")).unwrap().remove(0);
    let flow = tenon::calls::flow_of(&b, &[]).ok().unwrap();
    for (a, d, h, want) in [(7, 2, 0, Ok(3)), (7, 0, 0, Err("E-DIV")), (7, 2, 1, Err("E-DIV")), (u64::MAX, 1, 0, Ok(u64::MAX))] {
        let ints = vec![("a".to_string(), a), ("b".to_string(), d), ("h".to_string(), h)];
        let got = tenon::interp::run(&b, &flow, &tenon::interp::Input { ints, mem: vec![] }).unwrap();
        assert_eq!(got.map(|o| o.outs[0].1).map_err(|f| f.code), want, "{a} / {d}");
    }

    // Cleared once before the loop is not enough: the remainder comes back.
    let once = WRITE_U64.replace("  xor edx, edx\n", "").replace("loop @next", "  xor edx, edx\nloop @next");
    assert_eq!(codes(&check(&once))[0].0, "E-DIV");
    assert!(e_div(&once).iter().any(|x| !x.1));

    // Here nothing else in the loop writes to rdx.
    let head = "in rdi = a: u64 / in rsi = n: u64 / out rax = q: u64 / clobber rcx, rdx, r8, flags / stack 0 / need n > 0 / give q == q";
    let twice = "mov rax, rdi / mov r8d, 10 / xor ecx, ecx / xor edx, edx / loop @next / inv rcx < n / inv r8 == 10 / dec n - rcx / div r8 / add rcx, 1 / cmp rcx, rsi / jb @next / ret";
    assert!(e_div(&block(head, twice)).iter().any(|x| !x.1));
    let right = twice.replace("xor edx, edx / loop @next", "loop @next").replace("div r8", "xor edx, edx / div r8");
    assert!(e_div(&block(head, &right)).iter().all(|x| x.1));

    let c = check(WRITE_U64);
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    let wrong = [
        ("  xor edx, edx\n", "", "E-JUNK"),
        ("  xor edx, edx\n", "  mov edx, 1\n", "E-DIV"),
        ("  jne @next\n", "  jae @next\n", "E-INV"),
        ("  mov r8d, 10\n", "  mov r8d, 16\n", "E-INV"),
        ("  add dl, 48\n", "  add dl, 49\n", "E-INV"),
        ("  mov rcx, rax\n", "  mov rcx, rdx\n", "E-INV"),
        ("  mov rax, rsi\n  ret", "  mov rax, rsi\n  sub rax, 1\n  ret", "E-GIVE"),
        ("  give r != MAX => forall k in 1..n - r: q[k] > 0\n", "", "C-WEAK"),
    ];
    // Side by side, since each takes the solver some seconds.
    std::thread::scope(|s| {
        for (a, b, code) in wrong {
            s.spawn(move || {
                assert_eq!(WRITE_U64.matches(a).count(), 1, "{a}");
                let c = check(&WRITE_U64.replacen(a, b, 1));
                assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{b}: {}", c.json);
            });
        }
    });
}

// ---- secrets ----

/// An `inv` is part of L0, so facts about memory do not help it. The message says so, but only where they would.
#[test]
fn refused_lines_say_when_memory_is_the_reason() {
    let t = |need: &str, more: &str| {
        let head = format!("in rdi = b: &[u8; 4] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 0 / {need}give r == n");
        let body = format!("xor eax, eax / loop @next / inv rax < n / {more}dec n - rax / add rax, 1 / cmp rax, rsi / jb @next / ret");
        check(&block(&head, &body)).reports.remove(0)
    };
    let hint = |need: &str| {
        let r = t(need, "");
        assert_eq!((r.level, r.problems[0].d.code), (Level::None, "E-INV"), "{:?}", r.problems);
        r.problems[0].d.msg.contains("follows only from a fact about memory contents")
    };
    assert!(hint("need b[0] == 0 && n > 0 / "));
    assert!(!hint("need b[0] == 0 / "));
    assert!(!hint(""));
    // False only after a very long run, so the solver finds it, and no fact would help.
    let r = t("need b[0] == 0 / need n > 0 / ", "inv rax < 0x100000000000 / ");
    assert!(r.problems[0].d.code == "E-INV" && !r.problems[0].d.msg.contains("follows only"), "{:?}", r.problems);
    assert_eq!(t("need n > 0 / ", "").level, Level::Proven);
}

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
        ("rdx, r8, flags", "0", "mov rax, rcx / mov r8, rdx / or r8, 1 / xor edx, edx / div r8 / ret"),
        ("rdx, r8, flags", "0", "mov rax, rdx / mov r8d, 10 / xor edx, edx / div r8 / ret"),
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

/// After `wipe`, nothing secret stays in changed registers, flags or used stack space.
#[test]
fn wipe_leaves_nothing_behind() {
    let head = "in rdi = d: &mut [u64; 2] / in rsi = key: &[u64; 2] / in rdx = x: u64 / in rcx = pub: u64 / out rax = r: u64 / clobber CLOB / stack ST / give 0 == 0 / loose d / loose r / secret key / secret x / wipe";
    let run = |clob: &str, st: &str, body: &str| {
        let c = check(&block(&head.replace("CLOB", clob).replace("ST", st), body));
        assert!(codes(&c).iter().all(|x| ["E-SECRET", "E-APPROVAL"].contains(&x.0)), "{body}: {}", c.json);
        codes(&c).iter().filter(|x| x.0 == "E-SECRET").count()
    };
    let good = [
        // The result may be secret, and so may a register that the caller gets back as it was.
        ("flags", "0", "mov rax, rdx / add rax, qword [rsi] / test rcx, rcx / ret"),
        ("rdx, r8, flags", "0", "mov r8, qword [rsi] / mov rax, r8 / mov r8d, 0 / xor edx, edx / ret"),
        ("rdx", "8", "mov rax, rdx / push rdx / pop rdx / mov edx, 0 / push rdx / pop rdx / ret"),
        // rbx goes back to the caller, and the zero lies on top of what was saved.
        ("r8, flags", "8", "push rbx / mov rbx, rdx / mov rax, rbx / pop rbx / xor r8d, r8d / push r8 / pop r8 / ret"),
        ("rdx, xmm0, flags", "0", "movdqu xmm0, xmmword [rsi] / pmovmskb eax, xmm0 / xor edx, edx / movq xmm0, rdx / ret"),
    ];
    for (clob, st, body) in good {
        assert_eq!(run(clob, st, body), 0, "{body}");
    }
    for (clob, st, body) in [
        ("flags", "0", "mov rax, rdx / add rax, qword [rsi] / ret"),
        ("r8", "0", "mov r8, qword [rsi] / mov rax, r8 / ret"),
        ("r8", "0", "mov r8, qword [rsi] / mov rax, r8 / mov r8b, 0 / ret"),
        ("rdx", "8", "mov rax, rdx / push rdx / pop rdx / mov edx, 0 / ret"),
        // Nobody here knows what rbx holds. The caller may have a secret there.
        ("none", "8", "mov rax, rdx / push rbx / pop rbx / ret"),
        ("rbx", "16", "mov rax, rdx / push rbx / pop rax / push rax / push rcx / pop rcx / pop rbx / mov rax, rcx / mov ebx, 0 / ret"),
        ("r8, xmm0", "0", "movdqu xmm0, xmmword [rsi] / mov r8d, 0 / mov rax, rcx / ret"),
        // The deeper slot is still full.
        ("r8, flags", "16", "mov rax, rdx / push rdx / push rdx / pop r8 / pop r8 / xor r8d, r8d / push r8 / pop r8 / ret"),
        // Only the lowest byte of rbx is overwritten.
        ("rbx", "8", "mov rax, rdx / mov bl, 0 / push rbx / pop rbx / mov ebx, 0 / ret"),
        // On one of two ways.
        ("r8, flags", "8", "mov rax, rdx / test rcx, rcx / je @a / push rdx / pop r8 / jmp @b / @a: / push rcx / pop r8 / @b: / xor r8d, r8d / ret"),
        ("r8, flags", "8", "mov rax, rdx / test rcx, rcx / je @a / push rcx / pop r8 / jmp @b / @a: / push rdx / pop r8 / @b: / xor r8d, r8d / ret"),
        ("r8, flags", "0", "mov r8, rdx / mov rax, r8 / test rcx, rcx / je @a / mov r8d, 0 / @a: / ret"),
    ] {
        assert!(run(clob, st, body) > 0, "{body}");
    }

    // The same said by runs: with other secrets, everything but the results ends up alike.
    for (clob, st, body) in good {
        let b = parse(&block(&head.replace("CLOB", clob).replace("ST", st), body)).unwrap().remove(0);
        let flow = tenon::calls::flow_of(&b, &[]).ok().unwrap();
        let end = |x: u64, key: u8| {
            let ints = vec![("x".to_string(), x), ("pub".to_string(), 7)];
            let i = tenon::interp::Input { ints, mem: vec![vec![1; 16], vec![key; 16]] };
            let mut steps = vec![];
            tenon::interp::run_traced(&b, &flow, &i, true, Some(&mut steps));
            // A step only names the registers whose value changes.
            let mut regs: std::collections::BTreeMap<u8, String> = b.clobber.iter().filter(|r| **r == 2).map(|r| (*r, format!("Int({x})"))).collect();
            let (mut slots, mut flags, mut depth) = ([None, None], None, 0);
            for s in &steps {
                // What a slot gets is what the register holds.
                if let Some(r) = s.text.strip_prefix("push ") {
                    let of = regs.iter().find(|(k, _): &(&u8, &String)| reg_name((**k, 64)) == r).map(|x| x.1.clone());
                    slots[depth] = of.or(Some(if r == "rdx" { format!("{x}") } else { r.into() }));
                    depth += 1;
                }
                depth -= s.text.starts_with("pop ") as usize;
                s.regs.iter().filter(|r| b.clobber.contains(&r.0)).for_each(|(r, v)| drop(regs.insert(*r, format!("{v:?}"))));
                flags = s.flags.map(|f| format!("{f:?}")).or(flags);
            }
            (regs, slots, flags)
        };
        assert_eq!(end(0, 0), end(u64::MAX, 0xa5), "{body}");
    }
}

/// `wipe` in a callee, and results that a callee `reveal`s.
#[test]
fn callees_may_wipe_and_reveal() {
    let callee = |rest: &str, body: &str| format!("block same\n  in rdi = x: u64\n  in rsi = y: u64\n  out rax = r: u64\n  clobber rcx, flags\n  stack 8\n  give r == (if x == y then 1 else 0)\n  secret x\n{rest}{{\n  push rbx\n  pop rbx\n  xor ecx, ecx\n  xor eax, eax\n  cmp rdi, rsi\n  mov ecx, 1\n  cmove rax, rcx\n{body}  ret\n}}\n");
    let clean = "  xor ecx, ecx\n  push rcx\n  pop rcx\n";
    let caller = |rest: &str, body: &str| format!("block f\n  in rdi = k: u64\n  in rsi = y: u64\n  out rax = r: u64\n  clobber rcx, flags\n  stack 16\n  give r == (if k == y then 1 else 0)\n  secret k\n{rest}{{\n  call same\n{body}  ret\n}}\n\n");
    let jump = "  test rax, rax\n  je @a\n@a:\n";
    for (why, text, good) in [
        ("a wiping caller of a wiping callee", caller("  wipe\n", "") + &callee("  wipe\n", clean), true),
        ("the callee leaves its stack", caller("  wipe\n", "  mov ecx, 0\n  test rcx, rcx\n") + &callee("", clean), false),
        ("the callee leaves its flags", caller("  wipe\n", "  mov ecx, 0\n  push rcx\n  push rcx\n  pop rcx\n  pop rcx\n") + &callee("", clean), false),
        ("the same, with all of it cleared", caller("  wipe\n", "  xor ecx, ecx\n  push rcx\n  push rcx\n  pop rcx\n  pop rcx\n") + &callee("", clean), true),
        ("a callee that does not wipe", callee("  wipe\n", ""), false),
        ("a jump on what is not revealed", caller("", jump) + &callee("", ""), false),
        ("a jump on what is revealed", caller("", jump) + &callee("  reveal r\n", ""), true),
        ("the revealing block itself may not jump", callee("  reveal r\n", jump), false),
    ] {
        let c = check(&text);
        let leaks = codes(&c).iter().any(|x| x.0 == "E-SECRET");
        assert!(codes(&c).iter().all(|x| ["E-SECRET", "E-APPROVAL"].contains(&x.0)), "{why}: {}", c.json);
        assert_eq!(leaks, !good, "{why}: {}", c.json);
        assert_eq!(codes(&c).iter().any(|x| x.0 == "E-APPROVAL"), text.contains("reveal"), "{why}: {}", c.json);
    }

    // Ways around `wipe` that a reviewer found: what a callee leaves alone, or moves.
    let two = |body: &str, callee: &str| {
        let t = block("in rdi = x: u64 / in rsi = y: u64 / clobber rcx, rdx, r8, flags / stack 16 / give 0 == 0 / secret x / wipe", &format!("{body} / ret"));
        let c = check(&format!("{t}\n{}", callee.replace("block t", "block m")));
        assert!(codes(&c).iter().all(|x| x.0 == "E-SECRET"), "{body} | {callee}: {}", c.json);
        c.ok
    };
    let plain = |clob: &str, st: &str, body: &str| block(&format!("in r8 = k: u64 / clobber {clob} / stack {st} / give 0 == 0"), body);
    let wipes = |clob: &str, st: &str, body: &str| block(&format!("in r8 = k: u64 / in rsi = z: u64 / clobber {clob} / stack {st} / give 0 == 0 / secret z / wipe"), body);
    let set = "mov ecx, 0 / mov edx, 0 / mov r8d, 0";
    let stack = "push r8 / push r8 / pop r8 / pop r8";
    let one_way = "test r8, r8 / je @a / mov ecx, 0 / @a: / test r8, r8 / ret";
    for (good, body, callee) in [
        // Flags that the callee does not touch.
        (false, format!("{set} / {stack} / cmp rdi, rsi / call m / {stack}"), plain("none", "0", "ret")),
        (false, format!("{set} / {stack} / cmp rdi, rsi / call m / {stack}"), wipes("none", "0", "ret")),
        (true, format!("cmp rdi, rsi / {set} / call m / {stack} / xor r8d, r8d"), wipes("none", "0", "ret")),
        // Flags of which it changes only some: a rotate leaves zf and sf.
        (false, format!("{set} / {stack} / cmp rdi, rsi / call m / {stack}"), wipes("rcx, flags", "0", "mov ecx, 0 / rol ecx, 1 / ret")),
        // A register that it sets on one way only. With `wipe` the callee itself is refused.
        (false, format!("{set} / mov rcx, rdi / call m / {stack} / xor r8d, r8d"), plain("rcx, flags", "0", one_way)),
        (false, format!("{set} / mov rcx, rdi / call m / {stack} / xor r8d, r8d"), wipes("rcx, flags", "0", one_way)),
        (true, format!("{set} / mov rcx, rdi / call m / {stack} / xor ecx, ecx"), plain("rcx, flags", "0", one_way)),
        (true, format!("{set} / mov rcx, rdi / call m / {stack}"), wipes("rcx, flags", "0", "xor ecx, ecx / ret")),
        // A register that it was not given, moved to another.
        (false, format!("{set} / mov rdx, rdi / call m / {stack} / xor edx, edx"), plain("rcx", "8", "push rdx / pop rcx / ret")),
        (true, format!("{set} / mov rdx, rdi / call m / {stack} / xor edx, edx / xor ecx, ecx"), plain("rcx", "8", "push rdx / pop rcx / ret")),
        // The same in one block, where the register is the caller's.
        (false, format!("{set} / push rbx / pop rcx / {stack} / xor edx, edx / call m"), wipes("none", "0", "ret")),
        // Stack space that it uses on one way only: the secret lies two slots deep, below the return address.
        (false, format!("{set} / push r8 / push rdi / pop rcx / pop rcx / call m / xor ecx, ecx"), wipes("flags", "8", "test r8, r8 / je @a / push r8 / pop r8 / @a: / test r8, r8 / ret")),
        (true, format!("{set} / {stack} / call m / xor ecx, ecx"), wipes("flags", "8", "test r8, r8 / je @a / push r8 / pop r8 / @a: / test r8, r8 / ret")),
    ] {
        assert_eq!(two(&body, &callee), good, "{body} | {callee}");
    }
    // The rest of a register beside a narrow input, and beside a narrow result.
    for (head, body, code) in [
        ("in rdi = x: u64 / in dl = k: u8 / clobber rdx / stack 0 / give 0 == 0 / secret x / wipe", "mov dl, 0 / ret", Some("E-SECRET")),
        ("in rdi = x: u64 / in dl = k: u8 / clobber rdx / stack 0 / give 0 == 0 / secret x / wipe", "mov edx, 0 / ret", None),
        ("in rdi = x: u64 / out eax = r: u32 / clobber none / stack 0 / give r == x & 0xffffffff / secret x / wipe", "mov rax, rdi / ret", Some("E-PARSE")),
        ("in rdi = x: u64 / out rax = r: u64 / clobber none / stack 0 / give r == x & 0xffffffff / secret x / wipe", "mov eax, edi / ret", None),
    ] {
        let c = check(&block(head, body));
        assert_eq!(c.ok, code.is_none(), "{head}: {}", c.json);
        assert!(code.is_none_or(|x| c.json.to_string().contains(x)), "{head}: {}", c.json);
    }

    // A region: encrypted bytes are public, though a key went into them.
    let seal = |rest: &str| format!("block mix\n  in rdi = d: &mut [u8; 1]\n  in rsi = k: &[u8; 1]\n  clobber rcx, flags\n  stack 0\n  give d[0] == old d[0] ^ k[0]\n  secret k\n{rest}{{\n  mov cl, byte [rsi]\n  xor byte [rdi], cl\n  ret\n}}\n");
    let user = "block g\n  in rdi = d: &mut [u8; 1]\n  in rsi = k: &[u8; 1]\n  clobber rcx, flags\n  stack 8\n  give d[0] == old d[0] ^ k[0]\n  secret k\n{\n  call mix\n  cmp byte [rdi], 0\n  je @a\n@a:\n  ret\n}\n\n";
    for (rest, good) in [("", false), ("  reveal d\n", true)] {
        let c = check(&(user.to_string() + &seal(rest)));
        assert_eq!(codes(&c).iter().any(|x| x.0 == "E-SECRET"), !good, "{}", c.json);
    }
    // Of a longer region, the callee may have got and revealed only a part.
    for (from, to) in [("in rdi = d: &mut [u8; 1]", "in rdi = d: &mut [u8; 2]"), ("in rdi = d: &mut [u8; 1]", "in rdi = d: &mut [u16; 1]"), ("in rdi = d: &mut [u8; 1]", "in rdx = n: u64\n  in rdi = d: &mut [u8; n]\n  need n > 0")] {
        let longer = user.replacen("  in rsi = k: &[u8; 1]\n", "", 1).replacen(from, &format!("in rsi = k: &[u8; 1]\n  {to}"), 1);
        let longer = longer.replace("  secret k\n", "  give forall i in 1..LEN: d[i] == old d[i]\n  secret d\n  secret k\n").replace("LEN", if to.contains("; n]") { "n" } else { "2" });
        let c = check(&(longer + &seal("  reveal d\n").replace("  secret k\n", "  secret d\n  secret k\n")));
        assert!(codes(&c).iter().any(|x| x.0 == "E-SECRET"), "{}", c.json);
    }

    for (why, from, to) in [
        ("reveal of an input", "  reveal r\n", "  reveal x\n"),
        ("reveal twice", "  reveal r\n", "  reveal r\n  reveal r\n"),
        ("reveal without a secret", "  secret x\n  reveal r\n", "  reveal r\n"),
        ("wipe without a secret", "  secret x\n  reveal r\n", "  wipe\n"),
        ("wipe twice", "  reveal r\n", "  wipe\n  wipe\n"),
        ("wipe with a name", "  reveal r\n", "  wipe r\n"),
        ("wipe before reveal", "  reveal r\n", "  wipe\n  reveal r\n"),
    ] {
        let text = callee("  reveal r\n", "").replace(from, to);
        let c = check(&text);
        assert!(!c.ok && c.json.to_string().contains(if why == "wipe before reveal" { "E-CANON" } else { "E-PARSE" }), "{why}: {}", c.json);
    }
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

/// A run shows the first claim to be false. The second is false for one number that no run draws, and the few questions
/// that it still gets find that.
#[test]
fn a_shown_mistake_does_not_hide_others() {
    let head = "in rdi = n: u64 / out rax = r: u64 / clobber flags / stack 0 / give n < 5 => r == 1 / give n ^ 0x123456789abcd == 0xfedcba987654 => r == 2 / give r < 3";
    let c = check(&block(head, "xor eax, eax / ret"));
    let found: Vec<_> = c.reports[0].problems.iter().filter(|p| p.d.code == "E-GIVE").map(|p| (p.d.code, p.d.line)).collect();
    assert!(!c.ok && found.len() == 2 && found[0].1 + 1 == found[1].1, "{}", c.json);
    assert!(c.reports[0].undecided.is_empty(), "{}", c.json);
}
