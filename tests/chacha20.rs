//! `programs/chacha20.tn`, the cipher ChaCha20 of RFC 8439, the authenticator Poly1305, and both together: called from C,
//! and broken on purpose.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, Opts, Scope};
use tenon::solve::Solver;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/chacha20.tn");

/// `build` proves the file with both solvers. C then runs the examples of the standard, and random messages beside
/// a plain version.
#[test]
fn c_calls_the_blocks() {
    let d = std::env::temp_dir().join(format!("tenon-chacha20-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("chacha20")));
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    for (main, define) in [("chacha20.c", ""), ("chacha20.c", "-DAVX2"), ("poly1305.c", ""), ("seal.c", ""), ("seal.c", "-DAVX2")] {
        for extra in [&[][..], &["-DTENON_CHECK"]] {
            let extra = extra.iter().chain([&define].into_iter().filter(|d| !d.is_empty()));
            let exe = d.join("main");
            run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(tests.join(main)).arg(d.join("chacha20.s")).args(extra));
            let said = run(&mut Command::new(&exe));
            let skipped = !define.is_empty() && !std::is_x86_feature_detected!("avx2") && said == b"no AVX2\n";
            assert!(said == b"all right\n" || skipped, "{main} {define}");
        }
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Mistakes in the cipher, secrets that decide a jump or stay behind, and contracts that say too little.
#[test]
fn mistakes_in_the_cipher_are_refused() {
    refused(&[
        // One rotation, one word, one round, the number of the block, the words added at the end.
        ("chacha20_block", "  rol r8d, 12\n", "  rol r8d, 13\n", "E-GIVE"),
        ("chacha20_block", "  add dword [rdi + 40], r15d\n", "  add dword [rdi + 40], r14d\n", "E-GIVE"),
        ("chacha20_block", "  cmp rbp, 10\n", "  cmp rbp, 9\n", "E-GIVE"),
        ("chacha20_block", "  add ecx, r8d\n", "  add ecx, 1\n", "E-GIVE"),
        ("chacha20_block", "  add r8d, dword [rsi]\n", "", "E-GIVE"),
        ("xor_words", "  xor qword [rdx + 56], rax\n", "", "E-GIVE"),
        ("xor_words", "  cmp r8, rcx\n  jb @bytes\n", "  cmp r8, 64\n  jb @bytes\n", "E-INV"),
        // The same key stream for every block, and a buffer or stack that keeps some of it.
        ("chacha20_xor", "  shr r8, 6\n", "  shr r8, 7\n", "E-INV"),
        ("chacha20_xor", "  mov qword [rdi + 56], rax\n", "", "E-GIVE"),
        ("chacha20_xor", "  push rax\n  push rax\n  pop rax\n  pop rax\n", "  push rax\n  pop rax\n", "E-SECRET"),
        ("chacha20_xor", "  need ctr + (n + 63 >> 6) <= 0x100000000\n", "", "C-UNDEF"),
        ("chacha20_xor", "  give forall i in 0..16: ks[i] == 0\n", "", "C-WEAK"),
        // A jump that depends on the key.
        ("chacha20_block", "  mov r8d, dword [rsi]\n", "  mov r8d, dword [rsi]\n  test r8d, r8d\n  je @rounds\n", "E-SECRET"),
    ]);
}

/// Lost carries, wrong places and constants, and secrets that decide a jump or stay behind.
#[test]
fn mistakes_in_the_authenticator_are_refused() {
    refused(&[
        // Which bytes are read, and the 1 after the last one.
        ("poly1305_word", "  test r11, 2\n", "  test r11, 1\n", "E-BOUNDS"),
        ("poly1305_word", "  cmp r11, 8\n", "  cmp r11, 7\n", "E-BOUNDS"),
        ("poly1305_word", "  mov rax, rbp\n", "  mov eax, 0\n", "E-GIVE"),
        ("poly1305", "  mov ebp, 1\n", "  mov ebp, 0\n", "E-GIVE"),
        ("poly1305_add", "  adc r10, 1\n", "  adc r10, 0\n", "E-INV"),
        ("poly1305_add", "  sub r10, rcx\n", "", "E-INV"),
        ("poly1305_add", "  lea rax, [rbx + 8]\n", "  lea rax, [rbx + 7]\n", "E-INV"),
        // Carries, the fold at 2^130, the bits that the standard clears, and the end.
        ("poly1305_add", "  adc rbx, r8\n", "  add rbx, r8\n", "E-INV"),
        ("poly1305_add", "  and r10, 3\n", "  and r10, 7\n", "E-INV"),
        ("poly1305", "  mov rax, 0xffffffc0ffffffc\n", "  mov rax, 0xffffffc0fffffff\n", "E-CALL"),
        ("poly1305_add", "  add r11, 5\n", "  add r11, 4\n", "E-GIVE"),
        // Wrong only for numbers next to 2^130, so no run shows it.
        ("poly1305_add", "  cmovne r9, rbx\n", "", "E-UNKNOWN"),
        ("poly1305", "  adc r9, qword [rcx + 24]\n", "  add r9, qword [rcx + 24]\n", "E-GIVE"),
        // A key that stays behind, and a jump that depends on the sum.
        ("poly1305", "  xor r8d, r8d\n  xor r9d, r9d\n  xor r10d, r10d\n  xor r11d, r11d\n", "  xor r9d, r9d\n  xor r10d, r10d\n  xor r11d, r11d\n", "E-SECRET"),
        ("poly1305", "  push rax\n  push rax\n  pop rax\n  pop rax\n", "  push rax\n  pop rax\n", "E-SECRET"),
        ("poly1305_add", "  test rax, rax\n", "  test rax, rax\n  je @out\n@out:\n  test rax, rax\n", "E-SECRET"),
    ]);
}

/// Mistakes in how the parts are put together, which is where programs that seal go wrong.
#[test]
fn mistakes_in_seal_and_open_are_refused() {
    refused(&[
        // The lengths, the order of the two inputs, and a last piece that gets a 1 as in Poly1305 alone.
        ("aead_tag", "  mov qword [rcx], rdx\n  mov qword [rcx + 8], r12\n", "  mov qword [rcx], r12\n  mov qword [rcx + 8], rdx\n", "E-GIVE"),
        ("aead_tag", "  xor ebp, ebp\n  mov rsi, rdi\n", "  mov ebp, 1\n  mov rsi, rdi\n", "E-GIVE"),
        ("aead_tag", "  mov edx, 16\n", "  mov edx, 8\n", "E-GIVE"),
        // The message begins with block 1, the key of the tag is block 0, and the tag is over what was sealed.
        ("chacha20_poly1305_seal", "  xor ecx, ecx\n  xor r8d, r8d\n  call chacha20_block\n", "  mov ecx, 1\n  xor r8d, r8d\n  call chacha20_block\n", "E-GIVE"),
        ("chacha20_poly1305_seal", "  mov qword [rbx + r12 + 8], rax\n", "", "E-GIVE"),
        ("chacha20_poly1305_seal", "  mov qword [r15 + 8], rax\n", "", "E-GIVE"),
        // Half of a tag, a wrong tag that is called right, and a key that stays in the buffer.
        ("same_tag", "  or rax, rdx\n", "", "E-GIVE"),
        ("chacha20_poly1305_open", "  mov rax, r13\n", "  mov eax, 1\n", "E-GIVE"),
        ("chacha20_poly1305_open", "  mov qword [r15 + 8], rax\n", "", "E-GIVE"),
    ]);
}

/// Once a run has shown a claim to be false, the others get a few questions only. Those that are then open are listed,
/// and the block is refused. Without the limit each is settled here, in three times the time.
#[test]
fn claims_beside_a_shown_mistake_are_left_open() {
    let src = std::fs::read_to_string(FILE).unwrap();
    let (from, to) = ("  mov qword [r15 + 8], rax\n  ", "  ");
    let at = src.find("block chacha20_poly1305_seal\n").unwrap();
    let wrong = src[..at].to_owned() + &src[at..].replacen(from, to, 1);
    let scope = Scope { only: Some(&["chacha20_poly1305_seal"]), ..Default::default() };
    let c = check_part(&wrong, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    let r = &c.reports[0];
    assert!(!c.ok && r.level < tenon::check::Level::Proven, "{}", c.json);
    assert_eq!(r.problems.iter().map(|p| p.d.code).collect::<Vec<_>>(), ["E-GIVE"]);
    assert!(!r.undecided.is_empty() && !r.undecided.contains(&r.problems[0].d.line), "{}", c.json);
    let listed: Vec<String> = r.undecided.iter().map(|l| l.to_string()).collect();
    assert!(c.json.to_string().replace(' ', "").contains(&format!("\"undecided\":[{}]", listed.join(","))), "{}", c.json);
}

/// The same kinds of mistakes in the versions for AVX2.
#[test]
fn mistakes_in_the_avx2_versions_are_refused() {
    refused(&[
        // One rotation, a shuffle that turns by the wrong number of bytes, the wrong lanes, and a sum left out.
        ("chacha20_rounds_avx2", "  vpsrld ymm1, ymm1, 20\n", "  vpsrld ymm1, ymm1, 21\n", "E-GIVE"),
        ("chacha20_rounds_avx2", "  vpshufb ymm3, ymm3, ymm9\n", "  vpshufb ymm3, ymm3, ymm10\n", "E-GIVE"),
        ("chacha20_rounds_avx2", "  vpshufd ymm1, ymm1, 0x39\n", "  vpshufd ymm1, ymm1, 0x93\n", "E-GIVE"),
        ("chacha20_rounds_avx2", "  vpaddd ymm2, ymm2, ymm3\n", "", "E-GIVE"),
        // Two blocks with the same number, one that is not the caller's, and two that change places.
        ("chacha20_rounds_avx2", "  add ecx, 1\n", "", "E-GIVE"),
        ("chacha20_four_near", "  add ecx, r8d\n", "", "E-GIVE"),
        ("chacha20_rounds_avx2", "  vperm2i128 ymm14, ymm0, ymm1, 0x20\n", "  vperm2i128 ymm14, ymm1, ymm0, 0x20\n", "E-GIVE"),
        // 32 bytes where fewer are left.
        ("xor_four", "  cmp rcx, 32\n", "  cmp rcx, 31\n", "E-INV"),
        ("xor_four", "  vpxor ymm0, ymm0, ymm1\n", "  vpor ymm0, ymm0, ymm1\n", "E-INV"),
        // All 256 bytes at once where fewer are left, and 32 of them not at all.
        ("xor_four", "  mov eax, 256\n", "  mov eax, 255\n", "E-BOUNDS"),
        ("xor_four", "  vmovdqu ymmword [rdx + 224], ymm0\n", "", "E-GIVE"),
        // One block where four are needed, and key stream that stays in a register, its upper half, or the buffer.
        ("chacha20_xor_avx2", "  lea rax, [r14 + 64]\n", "  lea rax, [r14 + 65]\n", "E-CALL"),
        ("chacha20_xor_avx2", "  vpxor ymm7, ymm7, ymm7\n", "", "E-SECRET"),
        ("chacha20_xor_avx2", "  vpxor ymm15, ymm15, ymm15\n  vzeroupper\n", "  vpxor ymm15, ymm15, ymm15\n", "E-UPPER"),
        ("chacha20_xor_avx2", "  mov ecx, 256\n", "  mov ecx, 255\n", "E-GIVE"),
        ("chacha20_poly1305_open_avx2", "  mov ecx, 256\n", "  mov ecx, 64\n", "E-GIVE"),
        ("chacha20_poly1305_seal_avx2", "  mov ecx, 1\n", "  mov ecx, 0\n", "E-GIVE"),
    ]);
}

/// Checks each block with one change, and wants this code.
fn refused(mistakes: &[(&str, &str, &str, &str)]) {
    let src = std::fs::read_to_string(FILE).unwrap();
    let mut passed = vec![];
    for (name, from, to, code) in mistakes.iter().copied() {
        let mut blocks: Vec<String> = src.trim_end().split("\n\n").map(|b| b.to_owned()).collect();
        let b = blocks.iter_mut().find(|b| b.starts_with(&format!("block {name}\n"))).unwrap();
        assert!(b.contains(from), "{name}: {from}");
        *b = b.replacen(from, to, 1);
        let scope = Scope { only: Some(&[name]), ..Default::default() };
        let c = check_part(&(blocks.join("\n\n") + "\n"), &scope, None, &Opts::default(), &mut Solver::new().unwrap());
        let codes: Vec<&str> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect();
        if !codes.contains(&code) {
            passed.push(format!("{name}: {from} -> {to}: {codes:?}"));
        }
    }
    assert!(passed.is_empty(), "{passed:#?}");
}
