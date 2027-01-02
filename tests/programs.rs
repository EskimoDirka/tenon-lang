//! Programs that must be accepted, and programs that must be rejected.
use tenon::check::{check_source, Checked, Level};
use tenon::interp::{self, Rng};
use tenon::native::{self, Outcome};
use tenon::solve::Solver;
use tenon::syntax::*;
use tenon::{calls, contract};

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn sample(n: &str) -> String {
    std::fs::read_to_string(format!("{}/samples/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn codes(c: &Checked) -> Vec<(&'static str, usize)> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| (p.d.code, p.d.line))).collect()
}

// ---- accepted ----

/// Native runs beside unmapped pages, compared with the interpreter.
fn runs_natively(b: &Block, big: &[u64]) -> usize {
    let f = calls::flow_of(b, &[]).ok().unwrap();
    let rs = contract::regions(b);
    let mut inputs = interp::small_inputs(b);
    let mut rng = Rng(5);
    for n in big {
        let ints: Vec<_> = inputs[0].ints.iter().map(|(k, _)| (k.clone(), if k == "want" || k == "v" { 200 } else { *n })).collect();
        let mem = interp::fill(&rs, &ints, &mut rng, 1).unwrap();
        inputs.push(interp::Input { ints, mem });
    }
    for i in &inputs {
        let want = interp::run(b, &f, i).expect("ends").unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
        for end in [true, false] {
            let Outcome::Ret { before, after, mem } = native::run(b, &f.callees, i, end) else { panic!("crashed on {:?}", i.ints) };
            assert_eq!(mem, want.mem);
            for r in LISTED.into_iter().filter(|r| *r < 16) {
                match b.outs.iter().find(|o| o.reg.0 == r) {
                    Some(o) => assert_eq!(Some(after.r[r as usize] & tenon::term::mask(o.reg.1)), want.outs.iter().find(|x| x.0 == o.name).map(|x| x.1)),
                    None if b.clobber.contains(&r) => {}
                    None => assert_eq!(before.r[r as usize], after.r[r as usize], "register {r} not preserved"),
                }
            }
        }
    }
    inputs.len() * 2
}

#[test]
fn accepted_programs_are_proved_and_run() {
    for n in ["copy", "find_byte", "copy_into_strong", "swap_words", "fill"] {
        let c = check(&sample(n));
        assert!(c.ok, "{n}: {}", c.json);
        assert_eq!(c.reports[0].level, Level::Proven);
        let runs = runs_natively(&c.blocks[0], &[17, 64, 255, 4096, 5000]);
        println!("{n}: {runs} native runs");
    }
}

fn block(head: &str, body: &str) -> String {
    let ind = |t: &str| t.split(" / ").map(|l| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") }).collect::<String>();
    format!("block t\n{}{{\n{}}}\n", ind(head), ind(body))
}

#[test]
fn accepted_small_cases() {
    for (why, head, body) in [
        (
            "bump a pointer by a checked amount",
            "in rdi = p: &[u8; n] / in rsi = n: u64 / out al = r: u8 / clobber rdi, flags / stack 0 / need n > 4 / give r == p[4]",
            "add rdi, 4 / movzx eax, byte [rdi] / ret",
        ),
        (
            "offset goes out of range and comes back",
            "in rdi = p: &[u8; 4] / out al = r: u8 / clobber rdi, flags / stack 0 / give r == p[1]",
            "add rdi, 100 / add rdi, -99 / mov al, byte [rdi] / ret",
        ),
        (
            "a register saved in another and restored",
            "in rdi = x: u64 / out rax = r: u64 / clobber none / stack 0 / give r == x",
            "mov rax, rdi / mov edi, 0 / mov rdi, rax / ret",
        ),
        (
            "a length read from memory, then compared in code",
            "in rdi = p: &[u8; n] / in rsi = n: u64 / out rax = r: u64 / clobber flags / stack 0 / give n > 0 && p[0] < n => r == p[p[0]] / give !(n > 0 && p[0] < n) => r == MAX",
            "xor eax, eax / cmp rax, rsi / je @bad / movzx eax, byte [rdi] / cmp rsi, rax / jbe @bad / movzx eax, byte [rdi + rax] / ret / @bad: / mov rax, -1 / ret",
        ),
        (
            "wide load from a byte region",
            "in rdi = p: &[u8; n] / in rsi = n: u64 / out eax = r: u32 / clobber none / stack 0 / need n >= 4 / give r == p[0] + 256 * p[1] + 0x10000 * p[2] + 0x1000000 * p[3]",
            "mov eax, dword [rdi] / ret",
        ),
        (
            "an inner loop and an outer loop",
            "in rdi = n: u64 / out rax = r: u64 / clobber rcx, flags / stack 0 / need n > 0 / give r == n",
            "xor eax, eax / loop @out / inv rax < n / dec n - rax / xor ecx, ecx / loop @in / inv rcx < 3 / dec 3 - rcx / add rcx, 1 / cmp rcx, 3 / jb @in / add rax, 1 / cmp rax, rdi / jb @out / ret",
        ),
    ] {
        let c = check(&block(head, body));
        assert!(c.ok, "{why}: {}", c.json);
        runs_natively(&c.blocks[0], &[]);
    }
}

// ---- rejected ----

#[test]
fn one_byte_too_far_is_rejected_and_really_crashes() {
    let c = check(&sample("copy_over"));
    assert_eq!(codes(&c), [("E-BOUNDS", 16)]);
    assert_eq!(c.reports[0].level, Level::None);
    let j = c.json.to_string();
    assert!(j.contains(r#""example":{"kind":"run","in":{"n":1},"at":{"rcx":1}}"#), "{j}");
    let fix = [(13, "inv rcx <= n", "inv rcx < n"), (20, "jbe @next", "jb @next")];
    assert_eq!(c.reports[0].problems[0].repairs, [fix.map(|(l, a, b)| (l, a.to_string(), b.to_string()))]);
    let i = interp::small_inputs(&c.blocks[0]).into_iter().find(|i| i.ints[0].1 == 1).unwrap();
    assert_eq!(native::run(&c.blocks[0], &Default::default(), &i, true), Outcome::Signal(11));

    let c = check(&sample("copy_over_inv"));
    assert_eq!(codes(&c), [("E-INV", 13)]);
}

/// Two edits mend the claims that failed, and all test runs pass, but then another claim
/// fails. Such a pair is not a repair.
#[test]
fn a_pair_that_only_mends_what_failed_is_no_repair() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/bench/solutions/tenon/copy_line.tn");
    let mut src = std::fs::read_to_string(file).unwrap();
    for (from, to) in [("  inv rax <= n\n", "  inv rax < n\n"), ("  je @zeros\n", "  jae @zeros\n")] {
        assert_eq!(src.matches(from).count(), 1);
        src = src.replace(from, to);
    }
    let c = check(&src);
    assert!(!c.ok);
    assert!(c.reports[0].problems.iter().all(|p| p.repairs.is_empty()), "{}", c.json);
}

/// 32 bytes written on each pass. The solver alone runs out of its budget here.
#[test]
fn wide_writes_are_proven() {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/bench/speed/tenon/copy_words4.tn");
    let src = std::fs::read_to_string(file).unwrap();
    let c = check(&src);
    assert!(c.ok, "{}", c.json);
    runs_natively(&c.blocks[0], &[31, 32, 33, 64, 95, 5000]);
    // Each changes one of the four writes, or how far a pass goes.
    for (from, to, code) in [
        ("qword [rdi + rcx + 24], r11", "qword [rdi + rcx + 25], r11", "E-BOUNDS"),
        ("qword [rdi + rcx + 24], r11", "qword [rdi + rcx + 23], r11", "E-INV"),
        ("qword [rdi + rcx + 16], r10", "qword [rdi + rcx + 16], r9", "E-INV"),
        ("qword [rdi + rcx + 8], r9", "qword [rdi + rcx], r9", "E-INV"),
        ("qword [rdi + rcx], rax", "dword [rdi + rcx], eax", "E-INV"),
        ("qword [rsi + rcx + 24]", "qword [rsi + rcx + 16]", "E-INV"),
        ("add rcx, 32", "add rcx, 33", "E-INV"),
    ] {
        assert_eq!(src.matches(from).count(), 1, "{from}");
        let c = check(&src.replace(from, to));
        assert!(!c.ok && codes(&c).iter().any(|x| x.0 == code), "{to}: {}", c.json);
        assert!(c.reports[0].level <= Level::Safe, "{to}: {}", c.json);
    }
}

/// `insert` writes `d[i + 1]` or `d[i]`: the same rule, and both fix one result. `gap` leaves an element out.
#[test]
fn shifted_elements_count_as_fixed() {
    let head = "block insert\n  in rdi = d: &mut [u8; 8]\n  in cl = v: u8\n  clobber rax\n  stack 0\n  give d[0] == v\n";
    let body = "{\n  mov rax, qword [rdi]\n  shl rax, 8\n  mov al, cl\n  mov qword [rdi], rax\n  ret\n}\n";
    let head = head.replace("clobber rax", "clobber rax, flags");
    for (rule, want) in [
        ("give forall i in 0..7: d[i + 1] == old d[i]", None),
        ("give forall i in 1..8: d[i] == old d[i - 1]", None),
        ("give forall i in 0..6: d[i + 1] == old d[i]", Some("C-WEAK")),
        ("give forall i in 1..7: d[i + 1] == old d[i]", Some("C-WEAK")),
    ] {
        let c = check(&format!("{head}  {rule}\n{body}"));
        assert_eq!(codes(&c).first().map(|x| x.0), want, "{rule}: {}", c.json);
    }
}

/// Whether `len - k` wraps does not depend on memory, so facts about memory may not use up the budget.
#[test]
fn numbers_are_still_checked_beside_memory() {
    let head = "block f\n  in rdi = d: &mut [u8; n]\n  in rsi = n: u64\n  in rcx = m: u64\n  clobber none\n  stack 0\n  give forall i in 0..n: d[i] == old d[i]\n";
    // `n` counts bytes in memory, so `n + 1` never overflows. `m` is any number.
    for (line, want) in [("m + 1 > m", Some("C-UNDEF")), ("m <= MAX - 1 => m + 1 > m", None), ("n + 1 > n", None)] {
        let c = check(&format!("{head}  give {line}\n{{\n  ret\n}}\n"));
        assert_eq!(codes(&c).last().map(|x| x.0), want, "{line}: {}", c.json);
        // The question is asked without and with memory facts. The answer must still carry its values.
        assert!(want.is_none() || !c.json.to_string().contains(r#""in":{}"#), "{}", c.json);
    }
    // The same for a claim at a loop head. This once stopped the checker.
    let body = "{\n  xor eax, eax\n  test rsi, rsi\n  je @end\nloop @l\n  inv rax < n\n  inv forall i in 0..n: d[i] == old d[i]\n  inv rax + m >= m\n  dec n - rax\n  add rax, 1\n  cmp rax, rsi\n  jb @l\n@end:\n  ret\n}\n";
    let c = check(&(head.replace("clobber none", "clobber rax, flags") + body));
    assert!(codes(&c).iter().any(|x| x.0 == "C-UNDEF" && x.1 == 15), "{}", c.json);
}

#[test]
fn numbers_are_decided_without_memory() {
    let c = check(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/close_gap.tn")).unwrap());
    assert!(c.ok, "{}", c.json);
}

/// One wrong jump or bound. The right one is offered, and nothing that does not pass.
#[test]
fn repairs_are_checked() {
    let parse = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/programs/parse_u64.tn")).unwrap();
    let moved = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/move_down.tn")).unwrap();
    for (src, a, b) in [
        (sample("copy"), "  jb @next", "  jbe @next"),
        (sample("copy"), "  inv rcx < n", "  inv rcx <= n"),
        (sample("find_byte"), "  jb @next", "  jne @next"),
        (parse.clone(), "  ja @done\n  jb @add", "  jae @done\n  jb @add"),
        (parse, "  jb @next", "  jbe @next"),
        // Proving these repairs takes many solver steps.
        (moved.clone(), "  jne @next", "  jae @next"),
        (moved, "  jne @next", "  jbe @next"),
    ] {
        let wrong = src.replacen(a, b, 1);
        let c = check(&wrong);
        let fixes: Vec<_> = c.reports[0].problems.iter().flat_map(|p| p.repairs.clone()).collect();
        assert!(c.ok || !fixes.is_empty(), "{b}: {}", c.json);
        for f in fixes {
            let mut lines: Vec<String> = wrong.lines().map(String::from).collect();
            for (l, from, to) in &f {
                assert!(lines[l - 1].contains(from.as_str()));
                lines[l - 1] = lines[l - 1].replace(from.as_str(), to);
            }
            assert!(check(&(lines.join("\n") + "\n")).ok, "{f:?}");
        }
    }
}

/// The numbers of `--stats` include the search for repairs, which proves one repair in full here.
/// It does not ask again what the check has asked (D79): 195 questions in the last case beside 95, and 223 if it did.
#[test]
fn questions_about_repairs_are_counted() {
    let right = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/programs/parse_u64.tn")).unwrap();
    let asked = |src: &str| {
        let mut sv = Solver::new().unwrap();
        check_source(src, &mut sv);
        sv.queries
    };
    // Claims about results are dropped once safety fails, and how many were asked by then depends on how many are asked
    // at once. So this thread and what it starts get one processor, and the numbers are the same on every machine.
    // SAFETY: a set of processors is plain bits, and both calls stay within the size they are given.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        let size = std::mem::size_of_val(&set);
        assert_eq!(libc::sched_getaffinity(0, size, &mut set), 0);
        let one = (0..libc::CPU_SETSIZE as usize).find(|k| libc::CPU_ISSET(*k, &set)).unwrap();
        libc::CPU_ZERO(&mut set);
        libc::CPU_SET(one, &mut set);
        assert_eq!(libc::sched_setaffinity(0, size, &set), 0);
    }
    assert_eq!(std::thread::available_parallelism().unwrap().get(), 1);
    let all = asked(&right);
    for (from, to) in [("  jb @next", "  jbe @next"), ("  cmp rcx, r9\n  ja @done", "  cmp rcx, r9\n  jae @done")] {
        assert!(right.contains(from));
        let wrong = asked(&right.replacen(from, to, 1));
        println!("{wrong} questions, and {all} for the right program");
        assert!(wrong > all && wrong < all * 9 / 4, "{from}: {wrong} questions, and {all} for the right program");
    }
}

/// Wrong code that copies 64 bytes on each pass: single edits run out of steps already, so pairs are left out.
#[test]
fn hard_blocks_get_no_pairs_of_repairs() {
    let lib = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/programs/bytes.tn")).unwrap();
    let copy = &lib[lib.find("block copy_bytes").unwrap()..lib.find("block fill_bytes").unwrap()];
    let (from, to) = ("  movdqu xmmword [rdi + rcx + 16], xmm1\n", "  movdqu xmmword [rdi + rcx + 16], xmm2\n");
    assert_eq!(copy.matches(from).count(), 1);
    let mut sv = Solver::new().unwrap();
    let c = check_source(&format!("{}\n", copy.replace(from, to).trim_end()), &mut sv);
    assert!(codes(&c).iter().any(|x| x.0 == "E-INV"), "{}", c.json);
    println!("{} questions", sv.queries);
    // With pairs there were 1765.
    assert!(sv.queries < 900, "{} questions", sv.queries);
}

/// Code that is not safe gets no further, in any part of the check. This one asked 167
/// questions and took 38 s before D80, nearly all for claims about its results.
#[test]
fn unsafe_code_is_refused_at_once() {
    let src = include_str!("programs/bsf_of_zero.tn");
    let mut sv = Solver::new().unwrap();
    let c = check_source(src, &mut sv);
    assert_eq!(codes(&c), [("E-JUNK", 39)], "{}", c.json);
    assert!(sv.queries < 60, "{} questions", sv.queries);
    // A question under way is dropped too. The longest ones take 3 s each.
    assert!(sv.time.as_secs() < 4, "{:?}", sv.time);
}

/// Whichever claim about safety fails, it is found, alone, and wrong results are not reported beside it.
#[test]
fn every_claim_about_safety_comes_first() {
    let file = |wrong: usize, give: &str| {
        let read = |k| format!("  movzx eax, byte [rdi + {}]\n", if k == wrong { 40 } else { k + 1 });
        let head = "block t\n  in rdi = a: &[u8; n]\n  in rsi = n: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n  need n == 32\n";
        format!("{head}  give r == {give}\n{{\n{}  ret\n}}\n", (0..18).map(read).collect::<String>())
    };
    let right = check(&file(99, "a[18]"));
    assert!(right.ok, "{}", right.json);
    assert_eq!(codes(&check(&file(99, "a[16]"))), [("E-GIVE", 8)]);
    for k in 0..18 {
        let c = check(&file(k, "a[16]"));
        assert_eq!(codes(&c), [("E-BOUNDS", 10 + k)], "{}", c.json);
    }
}

/// Written by an agent in the full comparison (D45) and refused then: the solver ran out of its budget.
#[test]
fn reading_a_ring_buffer_is_proven() {
    let good = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/ring_read.tn")).unwrap();
    let c = check(&good);
    assert!(c.ok, "{}", c.json);
    // Copies one byte too many when the head is just past the end.
    let c = check(&good.replacen("  cmp r9, rcx\n  jae @bad\n", "  cmp r9, rcx\n  ja @bad\n", 1));
    assert!(c.reports[0].level == Level::None && codes(&c) == [("E-INV", 41), ("E-INV", 42)], "{}", c.json);
    // One store left out. The tests must reach the case where the buffer is usable, or they show nothing.
    let c = check(&good.replacen("  mov byte [rdi + rax], r11b\n", "", 1));
    let r = &c.reports[0];
    assert!(!c.ok && r.tests.as_ref().unwrap().failed.is_some(), "{}", c.json);
    // The message says where a run broke the rule, not only that it did.
    let p = r.problems.iter().find(|p| (p.d.code, p.d.line) == ("E-INV", 45)).unwrap();
    assert!(p.d.msg.ends_with("after a pass through the loop"), "{}", p.d.msg);
}

/// The other direction. Six earlier forms of this contract ran out of the solver's budget.
#[test]
fn writing_a_ring_buffer_is_proven() {
    let good = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/ring_write.tn")).unwrap();
    let c = check(&good);
    assert!(c.ok, "{}", c.json);
    // Goes on past the end of the buffer.
    let c = check(&good.replacen("@wrap:\n  xor eax, eax\n", "@wrap:\n", 1));
    assert!(c.reports[0].level == Level::None && codes(&c)[0].0 == "E-INV", "{}", c.json);
    // Leaves out one of the stores.
    let c = check(&good.replacen("  mov byte [rdi + rax], r10b\n", "", 1));
    assert!(!c.ok && c.reports[0].tests.as_ref().unwrap().failed.is_some(), "{}", c.json);
}

/// Two kinds of contract that ran out of budget in the benchmark (D45): a move within one
/// buffer, and a position returned through memory beside a changed buffer.
#[test]
fn moves_and_results_in_memory_are_proven() {
    let program = |n: &str| std::fs::read_to_string(format!("{}/tests/programs/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let (moved, filled) = (program("move_down"), program("fill_at"));
    for good in [&moved, &filled] {
        let c = check(good);
        assert!(c.ok, "{}", c.json);
    }
    for (src, a, b) in [
        // Every pass also clears the first byte.
        (&moved, "  add rcx, 1\n  add rdx, 1\n", "  mov byte [rdi], 0\n  add rcx, 1\n  add rdx, 1\n"),
        // The place is one too far.
        (&filled, "  mov byte [rdi + rax], cl\n", "  mov byte [rdi + rax], cl\n  add rax, 1\n"),
    ] {
        assert!(src.contains(a));
        let c = check(&src.replacen(a, b, 1));
        assert!(!c.ok && c.reports[0].level < Level::Proven, "{}", c.json);
    }
}

/// No region is longer than 2^56 bytes, so an end index is never `MAX`. A length in the
/// caller's hands is still not trusted: a block cannot claim a region longer than that.
#[test]
fn regions_have_a_real_size() {
    let end = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/find_or_max.tn")).unwrap();
    let c = check(&end);
    assert!(c.ok, "{}", c.json);
    assert!(c.json.to_string().contains("regions-at-most-2^56-bytes"));
    let give = |head: &str, g: &str| codes(&check(&block(&format!("{head} / clobber none / stack 0 / give {g}"), "ret"))).first().map(|x| x.0);
    let bytes = "in rdi = s: &[u8; n] / in rsi = n: u64";
    assert_eq!(give(bytes, "n <= 0x100000000000000"), None);
    assert_eq!(give(bytes, "n < 0x100000000000000"), Some("E-GIVE"));
    // The limit is in bytes, not elements.
    let wide = "in rdi = s: &[u64; n] / in rsi = n: u64";
    assert_eq!(give(wide, "n <= 0x20000000000000"), None);
    assert_eq!(give(wide, "n < 0x20000000000000"), Some("E-GIVE"));
    // A number that is no length has no limit.
    assert_eq!(give("in rsi = n: u64", "n <= 0x100000000000000"), Some("E-GIVE"));
    assert_eq!(give(&format!("{bytes} / need n > 0x100000000000000"), "n > 0"), Some("C-VACUOUS"));
}

/// The caller must show that what it passes on keeps the limit, as its callee relies on it.
#[test]
fn calls_keep_the_limit() {
    let callee = "block g\n  in rdi = s: &[u8; n]\n  in rsi = n: u64\n  clobber none\n  stack 0\n  give n <= 0x100000000000000\n{\n  ret\n}\n";
    let caller = |need: &str| format!("block f\n  in rdi = s: &[u8; 0]\n  in rsi = n: u64\n  clobber none\n  stack 8\n{need}  give n <= 0x100000000000000\n{{\n  call g\n  ret\n}}\n\n{callee}");
    // An empty region of the caller may stand for no other length.
    let c = check(&caller(""));
    assert!(!c.ok && codes(&c).iter().any(|x| x.0 == "E-CALL"), "{}", c.json);
    let c = check(&caller("  need n == 0\n"));
    assert!(c.ok, "{}", c.json);
}

/// A `forall` over more numbers than the tests can walk through is left to the proof.
#[test]
fn long_ranges_are_skipped_not_undefined() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/find_or_max.tn")).unwrap();
    let src = src.replace("give r != MAX => forall i in 0..r: buf[i]", "give forall i in 0..r: i < n => buf[i]");
    let c = check(&src);
    assert!(c.ok, "{}", c.json);
    let t = c.reports[0].tests.as_ref().unwrap();
    assert!(t.skipped > 0 && t.passed >= 10 && t.failed.is_none());
    // A wrong one is still caught where the first numbers show it, and never passes.
    let c = check(&src.replace("i < n => buf[i] != want", "i < n => buf[i] == want"));
    assert!(codes(&c).iter().any(|x| x.0 == "E-GIVE") && !c.json.to_string().contains("E-INTERNAL"), "{}", c.json);
}

/// The claims of a block are shared out over several solvers. None may get lost on the way.
#[test]
fn every_claim_is_checked() {
    let head = "block t\n  in rdi = x: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n";
    let file = |wrong: usize| {
        let give = |k| if k == wrong { "  give r != x\n" } else { "  give r == x\n" };
        format!("{head}{}{{\n  mov rax, rdi\n  ret\n}}\n", (0..18).map(give).collect::<String>())
    };
    assert!(check(&file(99)).ok);
    for k in 0..18 {
        let c = check(&file(k));
        assert_eq!(codes(&c).iter().filter(|x| x.0 == "E-GIVE").collect::<Vec<_>>(), [&("E-GIVE", 6 + k)], "{}", c.json);
    }
}

#[test]
fn weak_copy_contract_is_refused() {
    let c = check(&sample("copy_into_weak"));
    assert_eq!(codes(&c), [("C-WEAK", 9)]);
    assert_eq!((c.reports[0].contract, c.reports[0].level), (Some("weak"), Level::Tested));
    // Changing single bytes of the result finds it too. Changing single instructions does not.
    assert!(c.reports[0].mutants.as_ref().unwrap().missed > 0);
    assert!(c.json.to_string().contains("\"results\""));
}

const RW: &str = "in rdi = d: &mut [u8; n] / in rsi = s: &[u8; n] / in rdx = n: u64";

#[test]
fn rejected_cases() {
    let h = |x: &str| format!("{RW} / {x}");
    // (why, header, body, code)
    let cases: Vec<(&str, String, &str, &str)> = vec![
        ("read of an empty region", h("clobber rax / stack 0 / give 0 == 0"), "mov al, byte [rsi] / ret", "E-BOUNDS"),
        ("read before the start", h("clobber rax, rsi, flags / stack 0 / need n > 0 / give 0 == 0"), "add rsi, -1 / mov al, byte [rsi] / ret", "E-BOUNDS"),
        ("8-byte read at the last 7", h("clobber rax / stack 0 / need n >= 7 / give 0 == 0"), "mov rax, qword [rsi] / ret", "E-BOUNDS"),
        ("index wraps past 2^64", h("clobber rax, rcx / stack 0 / need n > 0 / give 0 == 0"), "mov rcx, 0x2000000000000001 / mov al, byte [rsi + rcx*8] / ret", "E-BOUNDS"),
        ("write to a shared region", h("clobber none / stack 0 / need n > 0 / give 0 == 0"), "mov byte [rsi], 0 / ret", "E-WRITE"),
        ("junk register", h("clobber rax / stack 0 / give 0 == 0"), "mov rax, rcx / ret", "E-JUNK"),
        ("junk index", h("clobber rax / stack 0 / need n > 0 / give 0 == 0"), "mov al, byte [rsi + rcx] / ret", "E-JUNK"),
        ("high bits after a byte load", h("clobber rax, rcx / stack 0 / need n > 0 / give 0 == 0"), "mov al, byte [rsi] / mov rcx, rax / ret", "E-JUNK"),
        ("junk on one of two ways in", h("clobber rax, rcx, flags / stack 0 / give 0 == 0"), "test rdx, rdx / je @a / mov eax, 1 / @a: / mov rcx, rax / ret", "E-JUNK"),
        ("flags never set", h("clobber none / stack 0 / give 0 == 0"), "je @a / @a: / ret", "E-FLAG"),
        ("flags of pointer arithmetic", h("clobber rsi, flags / stack 0 / give 0 == 0"), "add rsi, 1 / je @a / @a: / ret", "E-FLAG"),
        ("pointer compared", h("clobber flags / stack 0 / give 0 == 0"), "cmp rsi, 0 / ret", "E-PTR"),
        ("pointer stored", h("clobber none / stack 0 / need n >= 8 / give 0 == 0"), "mov qword [rdi], rsi / ret", "E-PTR"),
        ("half a pointer read", h("clobber rax / stack 0 / give 0 == 0"), "mov eax, esi / ret", "E-PTR"),
        ("two pointers added", h("clobber rdi, flags / stack 0 / give 0 == 0"), "add rdi, rsi / ret", "E-PTR"),
        ("number used as an address", h("clobber rax / stack 0 / give 0 == 0"), "mov al, byte [rdx] / ret", "E-PTR"),
        ("rsp as an address", h("clobber rax / stack 0 / give 0 == 0"), "mov rax, qword [rsp] / ret", "E-PTR"),
        ("rsp written", h("clobber flags / stack 0 / give 0 == 0"), "add rsp, 8 / ret", "E-PTR"),
        ("pointer returned", h("out rax = r: u64 / clobber none / stack 0 / give r == r"), "mov rax, rsi / ret", "E-PTR"),
        ("output not set", h("out rax = r: u64 / clobber none / stack 0 / give r == 0"), "ret", "E-OUT"),
        ("undeclared register", h("clobber none / stack 0 / give 0 == 0"), "mov ebx, 1 / ret", "E-CLOBBER"),
        ("undeclared on one path only", h("clobber flags / stack 0 / give 0 == 0"), "test rdx, rdx / je @a / mov ebx, 1 / @a: / ret", "E-CLOBBER"),
        ("undeclared flags", h("clobber none / stack 0 / give 0 == 0"), "test rdx, rdx / ret", "E-CLOBBER"),
        ("listed but untouched", h("clobber rbx / stack 0 / give 0 == 0"), "ret", "E-CLOBBER"),
        ("moved pointer not declared", h("clobber flags / stack 0 / give 0 == 0"), "add rsi, 1 / ret", "E-CLOBBER"),
        ("wrong stack", h("clobber none / stack 8 / give 0 == 0"), "ret", "E-STACK"),
        ("backward jump to a label", h("clobber flags / stack 0 / give 0 == 0"), "@a: / test rdx, rdx / je @a / ret", "E-FLOW"),
        ("jump into a loop", h("clobber rax, flags / stack 0 / give 0 == 0"), "xor eax, eax / test rdx, rdx / je @mid / loop @l / inv rax <= n / dec n - rax / add rax, 1 / @mid: / cmp rax, rdx / jb @l / ret", "E-FLOW"),
        ("no ret", h("clobber rax / stack 0 / give 0 == 0"), "mov eax, 1", "E-FLOW"),
        ("unreachable code", h("clobber none / stack 0 / give 0 == 0"), "ret / mov eax, 1 / ret", "E-FLOW"),
        ("loop only it can reach", h("clobber flags / stack 0 / give 0 == 0"), "ret / loop @l / inv 0 == 0 / dec 0 / test rdx, rdx / je @l / ret", "E-FLOW"),
        ("unused label", h("clobber none / stack 0 / give 0 == 0"), "@a: / ret", "E-FLOW"),
        ("missing label", h("clobber flags / stack 0 / give 0 == 0"), "test rdx, rdx / je @a / ret", "E-FLOW"),
        // DECISIONS D6: rcx is 0 on one way in and n on the other.
        (
            "loop entries that disagree on an unchanged register",
            h("clobber rax, rcx, r8, flags / stack 0 / give 0 == 0"),
            "xor ecx, ecx / xor eax, eax / test rdx, rdx / je @l / mov rcx, rdx / loop @l / inv rax <= 1 / dec 1 - rax / movzx r8d, byte [rsi + rcx] / add rax, 1 / cmp rax, 1 / jbe @l / ret",
            "E-BOUNDS",
        ),
        (
            "loop entries that disagree, invariant true on only one",
            "in rdx = n: u64 / clobber rax, rcx, flags / stack 0 / give 0 == 0".into(),
            "xor ecx, ecx / xor eax, eax / test rdx, rdx / je @l / mov rcx, rdx / loop @l / inv rcx == 0 / inv rax <= 1 / dec 2 - rax / add rax, 1 / cmp rax, 1 / jb @l / ret",
            "E-INV",
        ),
        (
            "register changed by the loop is not remembered",
            h("clobber rax, rcx, flags / stack 0 / need n > 0 / give 0 == 0"),
            "xor ecx, ecx / loop @l / inv 0 == 0 / dec n - rcx / mov al, byte [rsi + rcx] / add rcx, 1 / cmp rcx, rdx / jb @l / ret",
            "E-BOUNDS",
        ),
        (
            "memory changed by the loop is not remembered",
            "in rdi = d: &mut [u8; 1] / in rdx = n: u64 / clobber rdx, flags / stack 0 / need n > 0 / give d[0] == old d[0]".into(),
            "loop @l / inv rdx > 0 / dec rdx / add byte [rdi], 1 / add rdx, -1 / cmp rdx, 0 / je @e / test rdx, rdx / jbe @l / cmp rdx, 0 / jb @l / @e: / ret",
            "E-GIVE",
        ),
        (
            "memory after one pass is not memory after three",
            "in rdi = d: &mut [u64; 1] / clobber rcx, flags / stack 0 / need d[0] < 9 / give d[0] == old d[0] + 1".into(),
            "xor ecx, ecx / loop @l / inv rcx < 3 / dec 3 - rcx / add qword [rdi], 1 / add rcx, 1 / cmp rcx, 3 / jb @l / ret",
            "E-GIVE",
        ),
        (
            "bounds that rely on a value stored and loaded again",
            "in rdi = d: &mut [u64; 1] / in rsi = s: &[u8; 1] / clobber rax / stack 0 / give d[0] == 0".into(),
            "mov qword [rdi], 0 / mov rax, qword [rdi] / mov al, byte [rsi + rax] / ret",
            "E-BOUNDS",
        ),
        (
            "flags at a loop head are unknown",
            "in rdx = n: u64 / clobber flags / stack 0 / give 0 == 0".into(),
            "test rdx, rdx / loop @l / inv 0 == 0 / dec 0 / je @l / ret",
            "E-FLAG",
        ),
        (
            "loop that never ends",
            "in rdx = n: u64 / clobber flags / stack 0 / give 0 == 0".into(),
            "loop @l / inv 0 == 0 / dec n / test rdx, rdx / je @l / ret",
            "E-DEC",
        ),
        (
            "bounds that rely on memory contents",
            "in rdi = p: &[u8; n] / in rsi = n: u64 / clobber rax / stack 0 / need n > 0 && p[0] < n / give 0 == 0".into(),
            "movzx eax, byte [rdi] / mov al, byte [rdi + rax] / ret",
            "E-BOUNDS",
        ),
        ("wrong result", "in rdi = x: u64 / out rax = r: u64 / clobber none / stack 0 / give r == x".into(), "mov eax, edi / ret", "E-GIVE"),
        ("missing instruction", h("clobber none / stack 0 / give 0 == 0"), "idiv rcx / ret", "E-INSTR"),
        ("mixed widths", h("clobber rax / stack 0 / give 0 == 0"), "mov rax, edx / ret", "E-INSTR"),
        ("constant too large", h("clobber rdx, flags / stack 0 / give 0 == 0"), "add rdx, 0x80000000 / ret", "E-INSTR"),
        ("two memory operands", h("clobber none / stack 0 / give 0 == 0"), "mov byte [rdi], byte [rsi] / ret", "E-INSTR"),
        ("ah", h("clobber rax / stack 0 / give 0 == 0"), "mov ah, 1 / ret", "E-INSTR"),
        // contracts
        ("contradictory needs", h("clobber none / stack 0 / need n < 3 / need n > 5 / give 0 == 0"), "ret", "C-VACUOUS"),
        ("contradictory memory needs", h("clobber none / stack 0 / need n > 0 / need forall i in 0..n: s[i] == 1 / need s[0] == 2 / give 0 == 0"), "ret", "C-VACUOUS"),
        ("overflow in give", h("in rcx = m: u64 / clobber none / stack 0 / give m + 1 > m / give forall i in 0..n: d[i] == old d[i]"), "ret", "C-UNDEF"),
        ("index out of range in give", h("clobber none / stack 0 / give d[0] == old d[0]"), "ret", "C-UNDEF"),
        ("range one too long", h("clobber none / stack 0 / need n < 9 / give forall i in 0..n + 1: d[i] == old d[i]"), "ret", "C-UNDEF"),
        ("overflow in need", h("in rcx = m: u64 / clobber none / stack 0 / need m * 2 > 4 / give forall i in 0..n: d[i] == old d[i]"), "ret", "C-UNDEF"),
        ("undefined inv", "in rdx = n: u64 / clobber rdx, flags / stack 0 / give 0 == 0".into(), "loop @l / inv rdx + 1 > 0 / dec rdx / test rdx, rdx / jb @l / mov edx, 0 / ret", "C-UNDEF"),
        ("output left open", "in rdi = x: u64 / out rax = r: u64 / clobber none / stack 0 / give r <= x".into(), "mov rax, rdi / ret", "C-WEAK"),
        ("region left open", h("clobber none / stack 0 / give 0 == 0"), "ret", "C-WEAK"),
        ("last byte left open", h("clobber none / stack 0 / need n > 0 / give forall i in 0..n - 1: d[i] == old d[i]"), "ret", "C-WEAK"),
        // text
        ("unknown name", h("clobber none / stack 0 / give m == 0"), "ret", "E-PARSE"),
        ("register in give", h("clobber none / stack 0 / give rax == 0"), "ret", "E-PARSE"),
        ("old on a shared region", h("clobber none / stack 0 / need n > 0 / give old s[0] == 0"), "ret", "E-PARSE"),
        ("forall under a negation", h("clobber none / stack 0 / give !(forall i in 0..n: d[i] == 0)"), "ret", "E-PARSE"),
        ("no size on memory", h("clobber rax / stack 0 / give 0 == 0"), "mov al, [rsi] / ret", "E-PARSE"),
        // loose
        ("loose needs approval", h("clobber none / stack 0 / give 0 == 0 / loose d"), "ret", "E-APPROVAL"),
        ("loose on a shared region", h("clobber none / stack 0 / give 0 == 0 / loose s"), "ret", "E-PARSE"),
        ("loose on an input", h("clobber none / stack 0 / give 0 == 0 / loose n"), "ret", "E-PARSE"),
        ("range on an output", "in rdi = x: u64 / out rax = r: u64 / clobber none / stack 0 / give r == x / loose r[0..1]".into(), "mov rax, rdi / ret", "E-PARSE"),
        ("loose twice", h("clobber none / stack 0 / give 0 == 0 / loose d / loose d[0..n]"), "ret", "E-PARSE"),
        ("loose range reads memory", h("clobber none / stack 0 / need n > 0 / give 0 == 0 / loose d[0..s[0]]"), "ret", "E-PARSE"),
        ("loose range past the end", h("clobber none / stack 0 / need n < 9 / give 0 == 0 / loose d[0..n + 1]"), "ret", "C-UNDEF"),
        ("loose range overflows", h("clobber none / stack 0 / give 0 == 0 / loose d[n - 1..n]"), "ret", "C-UNDEF"),
        ("more freedom than declared", h("clobber none / stack 0 / need n > 1 / give 0 == 0 / loose d[1..n]"), "ret", "C-WEAK"),
        ("loose on what is fixed", h("clobber none / stack 0 / need n == 0 / give 0 == 0 / loose d"), "ret", "C-LOOSE"),
        ("one of two loose lines frees nothing", "in rdi = d: &mut [u8; 4] / out rax = r: u64 / clobber none / stack 0 / give r == 5 / loose r / loose d[0..4]".into(), "mov eax, 5 / ret", "C-LOOSE"),
        ("one of two loose ranges lies in the other", "in rdi = d: &mut [u8; 4] / out rax = r: u64 / clobber none / stack 0 / give r == 5 / loose d[0..4] / loose d[1..2]".into(), "mov eax, 5 / ret", "C-LOOSE"),
        ("one output loose, the other forgotten", "in rdi = x: u64 / out rax = r: u64 / out rcx = q: u64 / clobber none / stack 0 / give r <= x / loose r".into(), "mov rax, rdi / mov rcx, rdi / ret", "C-WEAK"),
    ];
    let mut wrong = vec![];
    for (why, head, body, code) in &cases {
        let c = check(&block(head, body));
        let j = c.json.to_string();
        let found = j.contains(&format!("\"code\":\"{code}\"")) && !j.contains("E-INTERNAL") && !c.ok;
        // Unsafe programs must not reach any level.
        let unsafe_code = ["E-BOUNDS", "E-WRITE", "E-JUNK", "E-PTR", "E-CLOBBER", "E-FLOW", "E-INV"].contains(code);
        if !found || (unsafe_code && c.reports.iter().any(|r| r.level != Level::None)) {
            wrong.push(format!("{why}: wanted {code}, got {j}"));
        }
    }
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
    println!("{} rejected", cases.len());
}

/// Copies written by agents that saw only the reference, and the same copies
/// with the last jump changed so that they go one byte too far.
#[test]
fn agent_written_copies() {
    for n in 1..=3 {
        let path = format!("{}/evidence/milestone1/agent{n}.tn", env!("CARGO_MANIFEST_DIR"));
        let good = std::fs::read_to_string(path).unwrap();
        let c = check(&good);
        assert!(c.ok, "{}", c.json);
        assert!(runs_natively(&c.blocks[0], &[17, 255, 4096, 5000]) > 0);
        // Once with the agent's own invariant, once with one that lets the bug through to the access.
        let over = good.replace("jb @", "jbe @");
        assert_ne!(over, good);
        for (text, code) in [(over.clone(), "E-INV"), (over.replace(" < n\n", " <= n\n"), "E-BOUNDS")] {
            let c = check(&text);
            assert_eq!(codes(&c)[0].0, code);
            assert_eq!(c.reports[0].level, Level::None);
            let i = interp::small_inputs(&c.blocks[0]).into_iter().find(|i| i.ints[0].1 == 1).unwrap();
            assert_eq!(native::run(&c.blocks[0], &Default::default(), &i, true), Outcome::Signal(11), "really crashes");
        }
    }
}

// ---- form and output ----

#[test]
fn one_canonical_form() {
    let good = sample("copy");
    for (from, to) in [
        ("add rcx, 1", "add rcx,1"),
        ("add rcx, 1", "add rcx, 0x1"),
        ("clobber rax, rcx, flags", "clobber rcx, rax, flags"),
        ("rcx < n\n", "(rcx < n)\n"),
        ("  ret\n", "\tret\n"),
        ("  ret\n", "  ret\n\n"),
        ("  stack 0\n  give", "  give"),
    ] {
        let bad = good.replacen(from, to, 1);
        assert_ne!(bad, good);
        let c = check(&bad);
        assert!(!c.ok, "{to:?}");
        let j = c.json.to_string();
        assert!(j.contains("E-CANON") || j.contains("E-PARSE"), "{j}");
    }
    let c = check(&good.replace("add rcx, 1", "add  rcx,1"));
    assert!(c.json.to_string().contains(r#""respelled":[{"line":18,"from":"add  rcx,1","to":"add rcx, 1"}]"#), "{}", c.json);
    // Printing and parsing again changes nothing.
    for n in ["copy", "find_byte", "copy_into_strong", "swap_words", "fill"] {
        assert_eq!(print(&parse(&sample(n)).unwrap()), sample(n));
    }
}

#[test]
fn same_input_same_output() {
    for n in ["copy_over", "copy_into_weak", "find_byte"] {
        assert_eq!(check(&sample(n)).json, check(&sample(n)).json);
    }
    // A block's report does not depend on its neighbours.
    let alone = check(&sample("copy_over")).reports.remove(0);
    let both = check(&format!("{}\n{}", sample("find_byte"), sample("copy_over"))).reports.remove(1);
    assert_eq!((alone.rev, alone.level, alone.problems[0].d.code), (both.rev, both.level, both.problems[0].d.code));
}

// ---- fuzzing the checker ----

/// Break good programs at random. Whatever the checker still calls safe must
/// also run without fault on this CPU, beside unmapped pages.
#[test]
fn accepted_mutants_never_misbehave() {
    let names = ["copy", "find_byte", "fill", "copy_into_strong"];
    let jobs = names.map(|n| {
        std::thread::spawn(move || {
            let (mut accepted, mut rejected) = (0, 0);
            let good: Vec<String> = sample(n).lines().map(String::from).collect();
            let start = good.iter().position(|l| l == "{").unwrap() + 1;
            let mut sv = Solver::new().unwrap();
            let mut r = Rng(31 + n.len() as u64);
            for _ in 0..150 {
                let mut m = good.clone();
                for _ in 0..1 + r.next() % 2 {
                    let i = start + (r.next() as usize) % (m.len() - start - 1);
                    let swaps = [("jb ", "jbe "), ("jbe ", "jb "), ("je ", "jb "), (" < ", " <= "), (", 1", ", 2"), ("rcx", "rdx"), ("rax", "rsi"), ("0..", "1.."), ("byte", "word"), ("test", "cmp"), ("ecx", "eax"), (" + rcx]", "]")];
                    match r.next() % 4 {
                        0 => {
                            m.remove(i);
                        }
                        1 => m.swap(i, (i + 1).min(good.len() - 3)),
                        _ => {
                            let (a, b) = swaps[(r.next() % swaps.len() as u64) as usize];
                            m[i] = m[i].replacen(a, b, 1);
                        }
                    }
                }
                let c = check_source(&(m.join("\n") + "\n"), &mut sv);
                assert!(!c.json.to_string().contains("E-INTERNAL"), "{}\n{}", m.join("\n"), c.json);
                if c.reports.is_empty() || c.reports[0].level == Level::None {
                    rejected += 1;
                    continue;
                }
                accepted += 1;
                let b = &c.blocks[0];
                let f = calls::flow_of(b, &[]).ok().unwrap();
                for i in interp::small_inputs(b).iter().take(12) {
                    let out = native::run(b, &f.callees, i, true);
                    // L0 does not promise an end. One such run per program is enough.
                    let endless = match interp::run(b, &f, i) {
                        None => true,
                        Some(r) => r.is_err_and(|e| e.code == "E-DEC"),
                    };
                    if c.reports[0].level == Level::Safe && endless && out == Outcome::Signal(27) {
                        break;
                    }
                    assert!(matches!(out, Outcome::Ret { .. }), "{out:?}\n{}", m.join("\n"));
                }
            }
            println!("{n}: {accepted} accepted, {rejected} rejected");
            assert!(accepted > 0 && rejected > 0);
        })
    });
    jobs.into_iter().for_each(|j| j.join().unwrap());
}

// ---- the reference itself ----

/// Every program in SPEC.md gets the verdict that SPEC.md claims.
#[test]
fn spec_examples() {
    let spec = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/SPEC.md")).unwrap();
    let programs: Vec<&str> = spec.split("```tenon\n").skip(1).map(|p| p.split("```").next().unwrap()).collect();
    let want = [
        ("copy", None),
        ("add_words", None), // with a set of definitions
        ("same_u64", Some("E-APPROVAL")), // `reveal`, as nobody has approved it here
        ("com1_try", Some("E-TRUSTED")), // nobody has approved it here
        ("find_byte", None),
        ("read_msg", None),
        ("copy_over", Some("E-BOUNDS")),
        ("read_msg_trusting", Some("E-CALL")),
        ("find_byte", None), // with vectors
        ("arena_alloc", None), // and a block that uses it
        ("find_byte_32", None), // with 32-byte registers
        ("list_has", None), // links that are numbers
        ("ghost_mark", None), // with a ghost region
    ];
    assert_eq!(programs.len(), want.len());
    for (p, (name, code)) in programs.iter().zip(want) {
        assert!(format!("\n{p}").replace("\ntrusted block", "\nblock").contains(&format!("\nblock {name}\n")));
        // The readers call `copy`, which the first example defines.
        let c = check(&if name.starts_with("read") { format!("{}\n{p}", programs[0]) } else { p.to_string() });
        assert_eq!(c.ok, code.is_none(), "{name}: {}", c.json);
        if let Some(code) = code {
            assert!(c.json.to_string().contains(code), "{name}: {}", c.json);
        }
    }
    // The error report shown is the real one, apart from the fingerprints and line breaks.
    let shown = spec.split("```json\n").nth(1).unwrap().split("```").next().unwrap();
    let r = &check(programs[6]);
    let real = r.json.to_string().replace(&r.reports[0].crev, "<16 hex>").replace(&r.reports[0].rev, "<16 hex>");
    assert_eq!(shown.lines().map(str::trim).collect::<String>(), real);
}

/// The short reference that agents start with is short, names every instruction, and its program passes.
#[test]
fn short_reference() {
    let short = tenon::help::help("").unwrap();
    assert!(short.len() < 8000, "{} bytes", short.len());
    let programs: Vec<&str> = short.split("```tenon\n").skip(1).map(|p| p.split("```").next().unwrap()).collect();
    assert_eq!(programs, [sample("find_byte")]);
    let table = tenon::help::help("4").unwrap();
    let names: Vec<&str> = table
        .lines()
        .filter(|l| l.starts_with("| `"))
        .flat_map(|l| l.split('|').nth(1).unwrap().split('`').skip(1).step_by(2))
        .collect();
    assert_eq!(names.len(), 44);
    for n in names {
        assert!(short.contains(&format!("`{n}`")), "{n}");
    }
}

#[test]
fn help_explains_every_code() {
    // Every code that the source can report has a row in SPEC.md, or at least a sentence.
    let mut seen = 0;
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let src = std::fs::read_to_string(f.unwrap().path()).unwrap();
        for code in src.split('"').filter(|w| (w.starts_with("E-") || w.starts_with("C-")) && w.len() > 2 && w.bytes().all(|b| b.is_ascii_uppercase() || b == b'-')) {
            assert!(tenon::help::help(code).is_some(), "{code}");
            seen += 1;
        }
    }
    assert!(seen > 30);
    assert!(tenon::help::help("9").unwrap().starts_with("## 9. Editing"));
    for no in ["99", "E-NONE", "rax", "E-"] {
        assert!(tenon::help::help(no).is_none(), "{no}");
    }
}

/// A block turned round in place, 8 bytes from each end per pass, then single bytes. Each pass
/// writes at two places, and the claims read at `n - 1 - i`.
const TURNED: &str = "\
block reverse_bytes
  in rdi = buf: &mut [u8; n]
  in rsi = n: u64
  clobber rax, rcx, rdx, r8, flags
  stack 0
  give forall i in 0..n: buf[i] == old buf[n - 1 - i]
{
  xor ecx, ecx
  mov rdx, rsi
  mov rax, rdx
  sub rax, rcx
  cmp rax, 16
  jb @bytes
loop @word
  inv rcx <= rdx
  inv rdx <= n
  inv rcx == n - rdx
  inv forall i in 0..rcx: buf[i] == old buf[n - 1 - i]
  inv forall i in rcx..rdx: buf[i] == old buf[i]
  inv forall i in rdx..n: buf[i] == old buf[n - 1 - i]
  inv rdx - rcx >= 16
  dec rdx
  sub rdx, 8
  mov rax, qword [rdi + rcx]
  mov r8, qword [rdi + rdx]
  bswap rax
  bswap r8
  mov qword [rdi + rcx], r8
  mov qword [rdi + rdx], rax
  add rcx, 8
  mov rax, rdx
  sub rax, rcx
  cmp rax, 16
  jae @word
@bytes:
  mov rax, rdx
  sub rax, rcx
  cmp rax, 2
  jb @done
loop @byte
  inv rcx <= rdx
  inv rdx <= n
  inv rcx == n - rdx
  inv forall i in 0..rcx: buf[i] == old buf[n - 1 - i]
  inv forall i in rcx..rdx: buf[i] == old buf[i]
  inv forall i in rdx..n: buf[i] == old buf[n - 1 - i]
  inv rdx - rcx >= 2
  dec rdx
  sub rdx, 1
  movzx eax, byte [rdi + rcx]
  movzx r8d, byte [rdi + rdx]
  mov byte [rdi + rcx], r8b
  mov byte [rdi + rdx], al
  add rcx, 1
  mov rax, rdx
  sub rax, rcx
  cmp rax, 2
  jae @byte
@done:
  ret
}
";
#[test]
fn a_block_turned_round_is_proven() {
    let c = check_source(TURNED, &mut Solver::new().unwrap());
    assert!(c.ok && c.reports[0].level == Level::Proven, "{}", c.json);
    for (from, to, code) in [
        ("  bswap r8\n", "", "E-INV"),
        ("qword [rdi + rcx], r8", "qword [rdi + rcx + 1], r8", "E-INV"),
        // Two bytes in the middle stay as they were.
        ("cmp rax, 2\n  jb", "cmp rax, 3\n  jb", "E-GIVE"),
    ] {
        assert_eq!(TURNED.matches(from).count(), 1);
        let c = check_source(&TURNED.replace(from, to), &mut Solver::new().unwrap());
        assert!(!c.ok && c.reports[0].problems.iter().any(|p| p.d.code == code), "{to}: {}", c.json);
    }
}

/// Tables with given contents: no input for them comes up by chance, so the solver names some.
#[test]
fn tables_with_given_contents() {
    let table = |ty: &str, more: &str, need: &str, give: &str, read: &str| {
        let more: String = more.split(" / ").filter(|l| !l.is_empty()).map(|l| format!("  {l}\n")).collect();
        let need: String = need.split(" / ").map(|l| format!("  need {l}\n")).collect();
        format!("block look_up\n  in rdi = t: &[{ty}]\n  in rsi = i: u64\n{more}  out rax = r: u64\n  clobber none\n  stack 0\n{need}  give {give}\n{{\n  {read}\n  ret\n}}\n")
    };
    let byte = "movzx eax, byte [rdi + rsi]";
    let word = "mov rax, qword [rdi + rsi*8]";
    let squares = "forall k in 0..16: t[k] == k * k & 255";
    let named = "forall k in 0..n: t[k] == k * k";
    let rising = "forall i in 0..n: forall j in i + 1..n: t[i] + 7 < t[j]";
    for (src, tests) in [
        (table("u8; 16", "", &format!("i < 16 / {squares}"), "r == i * i & 255", byte), 10),
        (table("u64; n", "in rdx = n: u64", &format!("n <= 256 / i < n / {named}"), "r == i * i", word), 10),
        (table("u64; n", "in rdx = n: u64", &format!("n == 5 / i < n / t[0] == 9 / {}", rising.replace("t[i] + 7", "t[i]").replace("i in", "a in").replace("i + 1", "a + 1").replace("t[i]", "t[a]")), "r == t[i]", word), 5),
    ] {
        let c = check(&src);
        assert!(c.ok && c.reports[0].level == Level::Proven, "{src}{}", c.json);
        assert!(c.json.to_string().contains(&format!("\"passed\":{tests}")), "{}", c.json);
    }
    for (src, code) in [
        (table("u8; 16", "", &format!("i < 16 / {squares}"), "r == i * i + 1 & 255", byte), "E-GIVE"),
        (table("u8; 16", "", &format!("i < 17 / {squares}"), "r == i * i & 255", byte), "E-BOUNDS"),
        (table("u8; 16", "", &format!("i < 16 / {squares} / t[3] == 8"), "r == i * i & 255", byte), "C-VACUOUS"),
        // The solver is not told that such a long table rises, and what it names does not. That is no input.
        (table("u64; 100", "", "i < 100 / t[0] == 9 / forall a in 0..100: forall b in a + 1..100: t[a] < t[b]", "r == t[i]", word), "E-UNKNOWN"),
    ] {
        let c = check(&src);
        assert!(!c.ok && codes(&c)[0].0 == code, "{src}{}", c.json);
    }
}
