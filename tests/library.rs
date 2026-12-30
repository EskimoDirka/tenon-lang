//! `programs/bytes.tn` and `programs/bytes_avx2.tn`, the libraries of fast routines: proven,
//! called from C and from other blocks. `broken_library.rs` breaks it.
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
/// functions, for lengths up to 300, around 512, 1024 and 1536 and near 4096, and each offset up to 8, against pages that may not be touched.
#[test]
fn c_calls_the_library() {
    from_c("bytes", &[]);
}
#[test]
fn c_calls_the_avx2_library() {
    from_c("bytes_avx2", &["-DAVX2"]);
}
fn from_c(name: &str, define: &[&str]) {
    // Each build already runs solvers in parallel. On four CPUs, running both
    // builds at once can exhaust the time limit for reverse_bytes (PR #16).
    static BUILD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let programs = Path::new(FILE).parent().unwrap();
    let d = std::env::temp_dir().join(format!("tenon-library-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    {
        let _guard = BUILD.lock().unwrap_or_else(|e| e.into_inner());
        run(Command::new(env!("CARGO_BIN_EXE_tenon")).arg("build").arg(programs.join(name).with_extension("tn")).arg(d.join(name)));
    }
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/library.c");
    let exe = d.join("main");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join(name).with_extension("s")).args(define).args(extra));
        let said = run(&mut Command::new(&exe));
        let skipped = !define.is_empty() && !std::is_x86_feature_detected!("avx2") && said == b"no AVX2\n";
        assert!(skipped || said == b"all right\n");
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
