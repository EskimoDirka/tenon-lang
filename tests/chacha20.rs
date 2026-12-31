//! `programs/chacha20.tn`, the cipher ChaCha20 of RFC 8439: called from C, and broken on purpose.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, Opts, Scope};
use tenon::solve::Solver;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/chacha20.tn");

/// `build` proves the file with both solvers. C then runs the examples of the standard, and random messages beside
/// a plain version.
#[test]
fn c_calls_the_cipher() {
    let d = std::env::temp_dir().join(format!("tenon-chacha20-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("chacha20")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chacha20.c");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        let exe = d.join("main");
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("chacha20.s")).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Mistakes in the cipher, secrets that decide a jump or stay behind, and contracts that say too little.
#[test]
fn mistakes_in_the_cipher_are_refused() {
    let src = std::fs::read_to_string(FILE).unwrap();
    let mut passed = vec![];
    for (name, from, to, code) in [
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
    ] {
        let mut blocks: Vec<String> = src.trim_end().split("\n\n").map(|b| b.to_owned()).collect();
        let b = blocks.iter_mut().find(|b| b.starts_with(&format!("block {name}\n"))).unwrap();
        assert!(b.contains(from), "{name}: {from}");
        *b = b.replacen(from, to, 1);
        let scope = Scope { rest: &[], only: Some(&[name]) };
        let c = check_part(&(blocks.join("\n\n") + "\n"), &scope, None, &Opts::default(), &mut Solver::new().unwrap());
        let codes: Vec<&str> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect();
        if !codes.contains(&code) {
            passed.push(format!("{name}: {from} -> {to}: {codes:?}"));
        }
    }
    assert!(passed.is_empty(), "{passed:#?}");
}
