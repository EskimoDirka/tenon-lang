//! `programs/bytes.tn` or `programs/bytes_avx2.tn` with one mistake is refused. Apart from `library.rs`, so that the
//! online run puts them on two machines.
use tenon::check::{check_source, Checked};
use tenon::solve::Solver;

const FILES: [&str; 2] = [concat!(env!("CARGO_MANIFEST_DIR"), "/programs/bytes.tn"), concat!(env!("CARGO_MANIFEST_DIR"), "/programs/bytes_avx2.tn")];

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// One block of the libraries.
fn block(name: &str) -> String {
    let src = FILES.map(|f| std::fs::read_to_string(f).unwrap()).join("\n");
    src.split("\n\n").find(|b| b.starts_with(&format!("block {name}\n"))).unwrap().trim_end().to_owned() + "\n"
}

#[test]
fn broken_versions_are_refused() {
    for (name, from, to, code) in [
        // The last 64 or 16 bytes are written first, and the loops rely on that.
        ("copy_bytes", "  movdqu xmmword [rdi + r8 + 48], xmm3\n", "", "E-INV"),
        ("copy_bytes", "  movdqu xmmword [rdi + r8], xmm0\n  je @done\n", "  je @done\n", "E-INV"),
        ("copy_bytes", "  add rcx, 16\n", "  add rcx, 17\n", "E-INV"),
        ("copy_bytes", "  sub r8, 16\n", "  sub r8, 15\n", "E-BOUNDS"),
        ("copy_bytes", "  mov r9, qword [rsi + r8]\n", "  mov r9, rax\n", "E-GIVE"),
        ("fill_bytes", "[rdi + rcx + 16], xmm0", "[rdi + rcx + 8], xmm0", "E-INV"),
        ("fill_bytes", "  punpcklqdq xmm0, xmm0\n", "", "E-INV"),
        ("copy_bytes", "  rep movsb\n", "", "E-GIVE"),
        ("copy_bytes", "  mov rcx, rdx\n", "", "E-JUNK"),
        ("copy_bytes", "  mov rsi, r9\n", "", "E-CLOBBER"),
        ("fill_bytes", "  mov rcx, rsi\n", "", "E-BOUNDS"),
        ("fill_bytes", "  mov rdi, r8\n", "", "E-CLOBBER"),
        ("find_byte", "[rdi + r11]", "[rdi + r11 + 1]", "E-BOUNDS"),
        ("find_byte", "jne @tail", "je @tail", "E-GIVE"),
        ("find_difference", "  jne @byte\n", "", "E-INV"),
        // The steps of 32 bytes.
        ("find_byte", "  sub r8, 32\n", "  sub r8, 31\n", "E-BOUNDS"),
        ("find_byte", "  add rax, 32\n", "  add rax, 33\n", "E-INV"),
        ("find_byte", "  punpcklqdq xmm1, xmm1\n", "", "E-INV"),
        ("find_byte", "  bsf ecx, ecx\n", "", "E-GIVE"),
        ("find_difference", "  mov rax, r8\n", "", "E-BOUNDS"),
        ("find_difference", "  add rax, rcx\n", "", "E-GIVE"),
        ("find_difference", "qword [rsi + rax]\n", "qword [rdi + rax]\n", "E-INV"),
        ("find_crlf", "  sub r8, 17\n", "  sub r8, 16\n", "E-INV"),
        ("find_crlf", "  add rax, 16\n", "  add rax, 17\n", "E-INV"),
        ("find_crlf", "  punpcklqdq xmm3, xmm3\n", "", "E-INV"),
        ("find_crlf", "  mov rax, r8\n", "", "E-INV"),
        // Without the last pass, and with one that never ends.
        ("find_crlf", "  jb @wide\n", "", "E-GIVE"),
        ("find_crlf", "  jb @wide\n", "  jbe @wide\n", "E-DEC"),
        ("find_crlf", "  bsf ecx, ecx\n", "", "E-GIVE"),
        ("find_crlf", "  jbe @done\n", "", "E-INV"),
        ("reverse_bytes", "  bswap rax\n", "", "E-INV"),
        ("reverse_bytes", "  mov qword [rdi + rdx], rax\n", "", "E-INV"),
        ("reverse_bytes", "  sub rdx, 8\n", "  sub rdx, 7\n", "E-INV"),
        ("reverse_bytes", "  cmp rax, 2\n  jb @done\n", "  cmp rax, 3\n  jb @done\n", "E-GIVE"),
        ("insert_byte", "  movdqu xmmword [rdi + rdx + 33], xmm2\n", "  movdqu xmmword [rdi + rdx + 32], xmm2\n", "E-INV"),
        ("insert_byte", "  movdqu xmmword [rdi + rcx + 1], xmm4\n", "", "E-GIVE"),
        ("insert_byte", "  cmp rcx, rdx\n  ja @bad\n", "", "E-INV"),
        // With 32-byte registers. Other mistakes were tried by hand (D112), because refusing them takes minutes.
        ("copy_bytes_avx2", "  vmovdqu ymmword [rdi + r8 + 96], ymm3\n", "", "E-INV"),
        ("copy_bytes_avx2", "  sub r8, 32\n", "  sub r8, 31\n", "E-BOUNDS"),
        ("fill_bytes_avx2", "  vpbroadcastb ymm0, xmm0\n", "", "E-JUNK"),
        ("find_byte_avx2", "  sub r9, 128\n", "  sub r9, 127\n", "E-INV"),
        ("find_byte_avx2", "  cpu avx2\n", "", "E-CPU"),
        ("find_difference_avx2", "@none:\n  vzeroupper\n", "@none:\n", "E-UPPER"),
    ] {
        let good = block(name);
        assert_eq!(good.matches(from).count(), 1, "{name}: {from}");
        let c = check(&good.replace(from, to));
        let codes: Vec<_> = c.reports[0].problems.iter().map(|p| p.d.code).collect();
        assert!(!c.ok && codes.contains(&code), "{name}, {to}: {}", c.json);
    }
}

/// The message names the `ret` after the broken loop, not one where the claim is right but took too many questions.
#[test]
fn a_right_claim_does_not_borrow_an_example() {
    let b = block("fill_bytes");
    let (before, after) = b.split_once("  add rcx, 64\n").unwrap();
    let c = check(&format!("{before}  add rcx, 65\n{after}"));
    let p = &c.reports[0].problems;
    assert_eq!(p.iter().map(|p| p.d.code).collect::<Vec<_>>(), ["E-INV", "E-GIVE"], "{}", c.json);
    let ret = before.lines().count() + 4;
    assert!(p[1].d.msg.ends_with(&format!("the `ret` on line {ret}")), "{ret}: {}", c.json);
    let errors: Vec<usize> = p.iter().map(|p| p.d.line).collect();
    assert!(c.reports[0].undecided.iter().all(|l| !errors.contains(l)), "{}", c.json);
}

/// One wrong jump, whose repair takes the solver more steps than a hard block may spend on comparing
/// repairs. The wrong claims here are cheap to refute, so the search has the whole budget and finds it.
#[test]
fn an_easy_block_gets_a_costly_repair() {
    let good = block("find_difference");
    assert_eq!(good.matches("  jne @done\n").count(), 1);
    let c = check(&good.replace("  jne @done\n", "  je @done\n"));
    let fixes: Vec<_> = c.reports[0].problems.iter().flat_map(|p| &p.repairs).collect();
    let [fix] = fixes.as_slice() else { panic!("{}", c.json) };
    assert!(!c.ok && fix.len() == 1 && (fix[0].1.as_str(), fix[0].2.as_str()) == ("je @done", "jne @done"), "{}", c.json);
}

/// A hit in the second half of a wide search needs the extra 64 bytes.
/// Keep this slow case available for local timing without extending every CI run.
#[test]
#[ignore = "slow AVX2 rejection benchmark"]
fn missing_avx2_hit_offset() {
    let good = block("find_byte_avx2");
    let offset = "  add rax, 64\n";
    assert_eq!(good.matches(offset).count(), 1);
    let c = check(&good.replace(offset, ""));
    let r = &c.reports[0];
    assert!(!c.ok && r.problems.len() == 1, "{}", c.json);
    let problem = &r.problems[0];
    assert_eq!((problem.d.code, problem.d.line), ("E-GIVE", 11));
    assert!(problem.repairs.is_empty());
    let (line, input) = r.tests.as_ref().unwrap().failed.as_ref().unwrap();
    assert_eq!(*line, problem.d.line);
    let want = input.ints.iter().find(|(name, _)| name == "want").unwrap().1 as u8;
    let hit = input.mem[0].iter().position(|b| *b == want).unwrap();
    assert!(hit % 128 >= 64, "first hit at {hit}");
}

/// Short runs already fail at return. Taking the loop twice exposes the
/// broken invariant, and a jump that hides it on short runs alone cannot fix it.
#[test]
#[ignore = "slow AVX2 rejection benchmark"]
fn wide_store_counterexamples() {
    for (name, from, to) in [
        ("copy_bytes_avx2", "vmovdqu ymmword [rdi + rcx + 64], ymm2", "vmovdqu ymmword [rdi + rcx + 64], ymm1"),
        ("fill_bytes_avx2", "vmovdqu ymmword [rdi + rcx + 64], ymm0", "vmovdqu ymmword [rdi + rcx + 32], ymm0"),
    ] {
        let good = block(name);
        assert_eq!(good.matches(from).count(), 1);
        let bad = good.replace(from, to);
        let c = check(&bad);
        let problems = &c.reports[0].problems;
        assert!(!c.ok && problems.len() == 2, "{}", c.json);
        assert_eq!((problems[0].d.code, problems[1].d.code), ("E-INV", "E-GIVE"));
        assert!(c.json.to_string().contains("\"kind\":\"run\",\"in\":{\"n\":257"));
        let [fix] = problems[0].repairs.as_slice() else { panic!("{}", c.json) };
        assert_eq!(fix.len(), 2);
        let mut lines: Vec<_> = bad.lines().map(String::from).collect();
        for (line, old, new) in fix {
            assert_eq!(lines[line - 1].trim(), old);
            lines[line - 1] = format!("  {new}");
        }
        assert!(check(&(lines.join("\n") + "\n")).ok);
    }
}

/// Each missing operand can hide a mismatch anywhere in one 32-byte vector.
#[test]
#[ignore = "slow AVX2 rejection benchmark"]
fn missing_avx2_comparison_operand() {
    let good = block("find_difference_avx2");
    for (k, (dst, left, right, keep)) in [(1, 0, 2, 2), (1, 0, 2, 0), (3, 4, 6, 6), (3, 4, 6, 4)].into_iter().enumerate() {
        let from = format!("vpand ymm{dst}, ymm{left}, ymm{right}");
        let to = format!("vpand ymm{dst}, ymm{keep}, ymm{keep}");
        assert_eq!(good.matches(&from).count(), 1);
        let c = check(&good.replace(&from, &to));
        let r = &c.reports[0];
        assert!(!c.ok && !r.tested && !r.holds, "{}", c.json);
        let mut errors: Vec<_> = r.problems.iter().map(|p| (p.d.code, p.d.line)).collect();
        errors.sort();
        assert_eq!(errors, [("E-GIVE", 10), ("E-INV", 24)]);
        assert!(r.problems.iter().all(|p| p.repairs.is_empty()));
        let (line, input) = r.tests.as_ref().unwrap().failed.as_ref().unwrap();
        assert_eq!(*line, 10);
        assert_eq!(input.mem[0].len(), 128);
        let first = input.mem[0].iter().zip(&input.mem[1]).position(|(a, b)| a != b);
        assert_eq!(first, Some(32 * (k + 1) - 1));
        assert!(c.json.to_string().contains("\"kind\":\"run\",\"in\":{\"n\":256}"));
    }
}

/// A unique match at the skipped position must be reported even when
/// other inputs run until the step limit.
#[test]
#[ignore = "slow AVX2 rejection benchmark"]
fn avx2_search_boundary_faults() {
    let good = block("find_byte_avx2");
    for (from, to, n, at) in [
        ("add rax, 128", "add rax, 129", 129, 128),
        ("vmovdqu ymm3, ymmword [rdi + rax + 64]", "vmovdqu ymm3, ymmword [rdi + rax + 32]", 128, 64),
    ] {
        assert_eq!(good.matches(from).count(), 1);
        let c = check(&good.replace(from, to));
        let r = &c.reports[0];
        assert!(!c.ok && !r.tested && !r.holds, "{}", c.json);
        let mut errors: Vec<_> = r.problems.iter().map(|p| (p.d.code, p.d.line)).collect();
        errors.sort();
        let mut expected = vec![("E-GIVE", 10), ("E-INV", 27)];
        if at == 128 {
            expected.insert(0, ("E-DEC", 28));
        }
        assert_eq!(errors, expected);
        assert!(r.problems.iter().all(|p| p.repairs.is_empty()));
        let (line, input) = r.tests.as_ref().unwrap().failed.as_ref().unwrap();
        assert_eq!(*line, 10);
        assert_eq!(input.ints, [("n".into(), n as u64), ("want".into(), 1)]);
        let mut buf = vec![0; n];
        buf[at] = 1;
        assert_eq!(input.mem, [buf]);
        assert!(c.json.to_string().contains(&format!("\"kind\":\"run\",\"in\":{{\"n\":{},", n + 128)));
    }
}

fn check_search_order(branches: &str) -> Checked {
    use tenon::check::{check_logged, Opts};
    let src = format!("block order
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in dl = want: u8
  out rax = r: u64
  clobber flags
  stack 0
  cpu avx2
  need n >= 6
  need n <= 16 || n == 128
  need want == 1
  need buf[0] == 1
  give r == n
{{
{branches}
  xor eax, eax
loop @l
  inv rax < 0x186a0
  dec 0x186a0 - rax
  add rax, 1
  cmp rax, 0x186a0
  jb @l
  mov rax, rsi
@done:
  vzeroupper
  ret
}}
");
    check_logged(&src, None, &Opts { seed: 5, ..Opts::default() }, &mut Solver::new().unwrap())
}

/// Seed 5 gives fewer than ten inputs and triggers solver proposals. Five
/// generated runs hit the step limit before a misplaced boundary test.
#[test]
fn search_before_unfinished_draws() {
    let c = check_search_order("  xor eax, eax
  cmp rsi, 128
  je @done
  mov rax, rsi
  cmp rsi, 8
  je @spin
  cmp rsi, 11
  je @spin
  cmp rsi, 12
  je @spin
  cmp rsi, 15
  jne @done
@spin:");
    let tests = c.reports[0].tests.as_ref().unwrap();
    assert_eq!(tests.unfinished, 0);
    let (line, input) = tests.failed.as_ref().unwrap();
    assert_eq!(*line, 13);
    assert_eq!(input.mem[0].len(), 128);
    assert_eq!(input.mem[0][0], 1);
}

/// A long boundary run can time out on a proven block. Solver proposals
/// count as small cases, but the inserted 128-byte input must not.
#[test]
fn search_probe_can_be_unfinished() {
    let c = check_search_order("  mov rax, rsi
  cmp rsi, 128
  jne @done");
    assert!(c.ok, "{}", c.json);
    assert_eq!(c.reports[0].level, tenon::check::Level::Proven);
    assert!(c.reports[0].tests.as_ref().unwrap().unfinished > 0);
}
