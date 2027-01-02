//! `programs/sha256.tn`, the hash SHA-256 of FIPS 180-4: called from C, and broken on purpose.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, Opts, Scope};
use tenon::solve::Solver;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/sha256.tn");

/// `build` proves the file with both solvers. C then runs the examples of the standard, and random messages beside
/// a plain version.
#[test]
fn c_calls_the_hash() {
    let d = std::env::temp_dir().join(format!("tenon-sha256-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("sha256")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sha256.c");
    for define in [&[][..], &["-DSHA"]] {
        if !define.is_empty() && !std::is_x86_feature_detected!("sha") {
            continue;
        }
        for extra in [&[][..], &["-DTENON_CHECK"]] {
            let exe = d.join("main");
            run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("sha256.s")).args(define).args(extra));
            assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
        }
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// What goes into the blocks: the constants, the message and its padding.
#[test]
fn mistakes_in_the_padding_are_refused() {
    refused(&[
        ("sha256_table", "0x71374491428a2f98", "0x71374491428a2f99", "E-GIVE"),
        ("sha256_entry", "  ja @short\n", "  jae @short\n", "E-GIVE"),
        ("sha256_entry", "  cmp r9, rdx\n  ja @short\n", "  cmp r8, rdx\n  ja @short\n", "E-BOUNDS"),
        ("sha256_entry", "  or eax, 32768\n", "  or eax, 128\n", "E-GIVE"),
        ("sha256_entry", "  add r10, 14\n", "  add r10, 15\n", "E-GIVE"),
        // Right for messages below 512 MB.
        ("sha256_entry", "  shr r10, 29\n  mov eax, r10d\n", "  xor eax, eax\n", "E-GIVE"),
        ("sha256_words", "  add r8, 64\n", "  add r8, 63\n", "E-BOUNDS"),
        ("sha256_words", "  shl rcx, 4\n", "  shl rcx, 5\n", "E-INV"),
        ("sha256_words", "  need j < size\n", "", "C-UNDEF"),
    ]);
}
/// The schedule, the rounds, and how the blocks follow each other.
#[test]
fn mistakes_in_the_hash_are_refused() {
    refused(&[
        ("sha256_schedule", "  ror r8d, 19\n", "  ror r8d, 18\n", "E-INV"),
        ("sha256_schedule", "  add rcx, 2\n", "  add rcx, 1\n", "E-INV"),
        ("sha256_block", "  ror r12d, 14\n", "  ror r12d, 13\n", "E-INV"),
        ("sha256_next", "  call sha256_schedule\n", "", "E-GIVE"),
        ("sha256_digest", "  bswap eax\n", "", "E-GIVE"),
        ("sha256", "  lea r13, [rsi + 8]\n", "  lea r13, [rsi + 9]\n", "E-CALL"),
        ("sha256", "  mov dword [rdi + 256], 0x6a09e667\n", "  mov dword [rdi + 256], 0x6a09e668\n", "E-INV"),
        ("sha256", "  call sha256_table\n", "", "E-INV"),
        // Of a secret message only the length may show in the running time, and nothing of it may stay behind.
        ("sha256_digest", "{\n", "{\n  cmp dword [rdi + 256], 0\n  je @next\n@next:\n", "E-SECRET"),
        ("sha256", "  xor r8d, r8d\n", "", "E-SECRET"),
        ("sha256", "  push rax\n  push rax\n", "  push rax\n  pop rax\n  push rax\n", "E-SECRET"),
    ]);
}

/// The version for CPUs with the SHA instructions: bytes in order, words of the schedule, words of the state, secrets.
#[test]
fn mistakes_with_the_sha_instructions_are_refused() {
    refused(&[
        ("sha256_words_sha", "  mov rax, 0x405060700010203\n", "  mov rax, 0x405060700010302\n", "E-INV"),
        ("sha256_words_sha", "  add r8, 16\n", "  add r8, 15\n", "E-BOUNDS"),
        ("sha256_words_sha", "  add r10, 14\n", "  add r10, 15\n", "E-INV"),
        // The sum is right, but the table that later blocks read is not.
        ("sha256_first_sha", "  movdqu xmmword [r8 + 48], xmm0\n", "  movdqu xmmword [r8 + 32], xmm0\n", "E-GIVE"),
        ("sha256_first_sha", "  mov rax, 0x766a0abb650a7354\n", "  mov rax, 0x766a0abb650a7355\n", "E-GIVE"),
        ("sha256_open_sha", "  lea r8, [rdi + 288]\n", "  lea r8, [rdi + 284]\n", "E-CALL"),
        ("sha256_digest_sha", "  movdqu xmmword [rdi + 64], xmm0\n", "  movdqu xmmword [rdi + 65], xmm0\n", "E-GIVE"),
        ("sha256_turn_sha", "  palignr xmm7, xmm5, 4\n", "  palignr xmm7, xmm5, 8\n", "E-GIVE"),
        // Long questions about the other claims must not hold up the answer (D164).
        ("sha256_turn_sha", "  paddd xmm1, xmm5\n", "  paddd xmm1, xmm6\n", "E-GIVE"),
        ("sha256_sha", "  lea r13, [rsi + 8]\n", "  lea r13, [rsi + 9]\n", "E-CALL"),
        ("sha256_sha", "  mov rax, 0x510e527f9b05688c\n", "  mov rax, 0x510e527f9b05688d\n", "E-INV"),
        ("sha256_sha", "  call sha256_begin_sha\n", "", "E-INV"),
        ("sha256_sha", "  mov r14d, 1\n", "  xor r14d, r14d\n", "E-INV"),
        ("sha256_sha", "  movq xmm2, rax\n", "", "E-SECRET"),
        ("sha256_sha", "  cpu sha\n", "", "E-CPU"),
    ]);
}

/// These take a minute or more each.
#[test]
fn a_wrong_length_or_order_with_the_sha_instructions_is_refused() {
    refused(&[
        // Right for messages below 512 MB.
        ("sha256_words_sha", "  shr rax, 29\n", "  xor eax, eax\n", "E-GIVE"),
        ("sha256_step_sha", "  call sha256_words_sha\n  call sha256_turn_sha\n", "  call sha256_turn_sha\n  call sha256_words_sha\n", "E-GIVE"),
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
