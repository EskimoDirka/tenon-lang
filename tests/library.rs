//! `programs/bytes.tn`, the library of fast routines: proven, called from C and from
//! other blocks, and refused when broken.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_source, Checked};
use tenon::solve::Solver;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/bytes.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// One block of the library.
fn block(name: &str) -> String {
    let src = std::fs::read_to_string(FILE).unwrap();
    src.split("\n\n").find(|b| b.starts_with(&format!("block {name}\n"))).unwrap().trim_end().to_owned() + "\n"
}

/// `build` proves the file with both solvers. C then compares every routine with its own
/// functions, for lengths up to 300, around 512 and 1024 and near 4096, and each offset up to 8, against pages that may not be touched.
#[test]
fn c_calls_the_library() {
    let d = std::env::temp_dir().join(format!("tenon-library-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("bytes")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library.c");
    let exe = d.join("main");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("bytes.s")).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Copies a text into a longer field and fills the rest with zeros.
const PAD: &str = "block pad
  in rdi = dst: &mut [u8; cap]
  in rsi = src: &[u8; n]
  in rdx = n: u64
  in rcx = cap: u64
  clobber rax, rcx, rdx, rsi, rdi, r8, r9, xmm0, xmm1, xmm2, xmm3, flags
  stack 16
  need n <= cap
  give forall i in 0..n: dst[i] == src[i]
  give forall i in n..cap: dst[i] == 0
{
  push rcx
  call copy_bytes
  pop rsi
  sub rsi, rdx
  add rdi, rdx
  xor edx, edx
  call fill_bytes
  ret
}
";
#[test]
fn other_blocks_call_the_library() {
    let all = |pad: &str| format!("{pad}\n{}\n{}", block("copy_bytes"), block("fill_bytes"));
    let c = check(&all(PAD));
    assert!(c.ok, "{}", c.json);
    for (from, to) in [("  add rdi, rdx\n", ""), ("  need n <= cap\n", ""), ("xor edx, edx", "mov edx, 1")] {
        assert_eq!(PAD.matches(from).count(), 1);
        let c = check(&all(&PAD.replace(from, to)));
        assert!(!c.ok && !c.reports[0].problems.is_empty(), "{from}: {}", c.json);
    }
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
    ] {
        let good = block(name);
        assert_eq!(good.matches(from).count(), 1, "{name}: {from}");
        let c = check(&good.replace(from, to));
        let codes: Vec<_> = c.reports[0].problems.iter().map(|p| p.d.code).collect();
        assert!(!c.ok && codes.contains(&code), "{name}, {to}: {}", c.json);
    }
}
