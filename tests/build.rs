//! `tenon build`: two solvers, and code that C can call.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tenon::cabi::prototype;
use tenon::syntax::parse;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

struct Dir(PathBuf);
impl Dir {
    fn new(n: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-build-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn put(&self, n: &str, text: &str) -> PathBuf {
        std::fs::write(self.0.join(n), text).unwrap();
        self.0.join(n)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn build(file: &Path, out: &Path, second: Option<&Path>) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tenon"));
    c.arg("build").arg(file).arg(out);
    if let Some(p) = second {
        c.env("TENON_BITWUZLA", p);
    }
    c.output().unwrap()
}
fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into()
}
fn run(c: &mut Command) -> String {
    let o = c.output().unwrap();
    assert!(o.status.success(), "{}{}", text(&o.stdout), text(&o.stderr));
    text(&o.stdout)
}

/// Every good program, built together and called from one C program.
#[test]
fn c_calls_proven_code() {
    let d = Dir::new("c");
    let mut parts = vec![];
    for (name, file) in [
        ("msg", "samples/read_msg.tn"),
        ("find", "samples/find_byte.tn"),
        ("ring", "tests/programs/ring_read.tn"),
        ("end", "tests/programs/find_or_max.tn"),
    ] {
        let o = build(&Path::new(ROOT).join(file), &d.0.join(name), None);
        assert_eq!(o.status.code(), Some(0), "{file}: {}", text(&o.stdout));
        assert!(text(&o.stdout).contains(r#""solvers":["z3 5.5.0","bitwuzla 0.11.1"]"#));
        parts.push(d.0.join(format!("{name}.s")));
    }
    let main = d.put(
        "main.c",
        r#"#include <stdio.h>
#include <string.h>
#include "msg.h"
#include "find.h"
#include "ring.h"
#include "end.h"
#define CHECK(x) do { if (!(x)) { printf("line %d: %s\n", __LINE__, #x); return 1; } } while (0)
int main(void) {
  uint8_t dst[8] = {9, 9, 9, 9, 9, 9, 9, 9};
  const uint8_t msg[] = {3, 'a', 'b', 'c', 'd'};
  CHECK(read_msg(dst, msg, sizeof msg, 8) == 3 && !memcmp(dst, "abc\t", 4));
  CHECK(read_msg(dst, msg, 3, 8) == UINT64_MAX && !memcmp(dst, "abc\t", 4));
  copy(dst, (const uint8_t *)"tenon", 5);
  CHECK(!memcmp(dst, "tenon\t\t\t", 8));
  CHECK(find_byte(msg, 5, 'c') == 3 && find_byte(msg, 5, 'x') == 5);
  CHECK(find(msg, 5, 'd') == 4 && find(msg, 5, 'x') == UINT64_MAX && find(msg, 0, 3) == UINT64_MAX);
  uint64_t q[2] = {3, 4};
  CHECK(ring_read(dst, 3, msg, 5, q) == 3 && !memcmp(dst, "cd\3on\t", 6) && q[0] == 1 && q[1] == 1);
  CHECK(ring_read(dst, 3, msg, 5, q) == 1 && dst[0] == 'a' && dst[1] == 'd' && q[0] == 2 && q[1] == 0);
  puts("all right");
  return 0;
}
"#,
    );
    let exe = d.0.join("main");
    run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(&exe).arg(&main).args(&parts));
    assert_eq!(run(&mut Command::new(&exe)), "all right\n");
    // The headers are also C++.
    let cpp = d.put("main.cpp", "#include \"msg.h\"\n#include \"ring.h\"\nint main() { copy(nullptr, nullptr, 0); }\n");
    run(Command::new("c++").args(["-Wall", "-Werror", "-c", "-o"]).arg(d.0.join("cpp.o")).arg(cpp));

    // The object holds the bytes that `list` shows, block after block.
    let obj = d.0.join("msg.o");
    run(Command::new("cc").arg("-c").arg("-o").arg(&obj).arg(&parts[0]));
    let raw = d.0.join("msg.bin");
    run(Command::new("objcopy").args(["-O", "binary", "-j", ".text"]).arg(&obj).arg(&raw));
    let src = std::fs::read_to_string(Path::new(ROOT).join("samples/read_msg.tn")).unwrap();
    let blocks = parse(&src).unwrap();
    let want: Vec<u8> = tenon::encode::place(&blocks.iter().collect::<Vec<_>>()).iter().flat_map(|p| p.items.concat()).collect();
    assert_eq!(std::fs::read(raw).unwrap(), want);
}

#[test]
fn nothing_is_written_without_proof() {
    let d = Dir::new("bad");
    let out = d.0.join("x");
    for n in ["copy_over", "copy_into_weak", "read_msg_trusting"] {
        let o = build(&Path::new(ROOT).join(format!("samples/{n}.tn")), &out, None);
        assert_eq!(o.status.code(), Some(1), "{n}");
        assert!(!d.0.join("x.s").exists() && !d.0.join("x.h").exists(), "{n}");
    }
    // Nor does an earlier build stay.
    let copy = std::fs::read_to_string(Path::new(ROOT).join("samples/copy.tn")).unwrap();
    let exists = || ["x.s", "x.h"].map(|n| d.0.join(n).exists());
    for bad in [copy.replace("add rcx, 1", "add rcx, 2"), "garbage".into()] {
        assert!(bad != copy);
        assert_eq!(build(&d.put("p.tn", &copy), &out, None).status.code(), Some(0));
        assert_eq!(exists(), [true; 2]);
        assert_eq!(build(&d.put("p.tn", &bad), &out, None).status.code(), Some(1));
        assert_eq!(exists(), [false; 2]);
    }
    let o = build(&Path::new(ROOT).join("samples/copy.tn"), &d.0.join("no/such/x"), None);
    assert_eq!(o.status.code(), Some(2));
}

/// A second solver that is absent, another version, silent, or of another opinion gives no proof.
#[test]
fn both_solvers_must_agree() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("second");
    let out = d.0.join("x");
    let copy = Path::new(ROOT).join("samples/copy.tn");
    let fake = |version: &str, answer: &str| {
        let p = d.put("fake", &format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo {version}; exit; fi\ncat >/dev/null\n{answer}\n"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        build(&copy, &out, Some(&p))
    };
    let missing = build(&copy, &out, Some(&d.0.join("missing")));
    assert_eq!(missing.status.code(), Some(2), "{}", text(&missing.stdout));
    assert_eq!(fake("0.11.0", "echo unsat").status.code(), Some(2));
    for answer in ["echo sat", "echo unknown", "true", "exit 1", "echo unsat; echo sat"] {
        let o = fake("0.11.1", answer);
        assert_eq!(o.status.code(), Some(1), "{answer}: {}", text(&o.stdout));
        let j = text(&o.stdout);
        assert!(j.contains("E-UNKNOWN") && j.contains("the solvers do not agree") && !j.contains(r#""level":"L2""#), "{answer}: {j}");
    }
    assert!(!d.0.join("x.s").exists() && !d.0.join("x.h").exists());
}

/// Which blocks C can call, by header.
#[test]
fn what_c_can_call() {
    let one = |name: &str, head: &str| {
        let head: String = head.split(" / ").map(|l| format!("  {l}\n")).collect();
        prototype(&parse(&format!("block {name}\n{head}{{\n  ret\n}}\n")).unwrap()[0])
    };
    let end = "stack 0 / give 0 == 0";
    for (name, head, want) in [
        ("f", format!("clobber none / {end}"), "void f(void);"),
        ("f", format!("in rdi = a: &mut [u16; 2] / in rsi = int: &[u8; n] / in edx = n: u32 / out al = r: u8 / clobber none / {end}"), "uint8_t f(uint16_t *restrict a, const uint8_t *int_, uint32_t n);"),
        // The order of the lines does not matter.
        ("f", format!("in rsi = b: u64 / in rdi = a: u64 / clobber r11, flags / {end}"), "void f(uint64_t a, uint64_t b);"),
    ] {
        assert_eq!(one(name, &head).as_deref(), Ok(want));
    }
    for (name, head, why) in [
        ("f", format!("in rsi = b: u64 / clobber none / {end}"), "without gaps"),
        ("f", format!("in rax = b: u64 / clobber none / {end}"), "without gaps"),
        ("f", format!("out rdx = r: u64 / clobber none / {end}"), "one result"),
        ("f", format!("out rax = r: u64 / out rdx = q: u64 / clobber none / {end}"), "one result"),
        ("f", format!("clobber rbx / {end}"), "rbx back"),
        ("f", format!("clobber r15 / {end}"), "r15 back"),
        ("while", format!("clobber none / {end}"), "a word of C"),
        ("memcpy", format!("clobber none / {end}"), "on their own"),
    ] {
        let got = one(name, &head).unwrap_err();
        assert!(got.contains(why), "{head}: {got}");
    }
}

/// The three routines of milestone 5, called from C and compared with other ways to the same result.
#[test]
fn c_calls_the_real_routines() {
    let d = Dir::new("real");
    let mut parts = vec![];
    for name in ["crc32", "mod_add256", "parse_u64"] {
        let o = build(&Path::new(ROOT).join(format!("tests/programs/{name}.tn")), &d.0.join(name), None);
        assert_eq!(o.status.code(), Some(0), "{name}: {}", text(&o.stdout));
        parts.push(d.0.join(format!("{name}.s")));
    }
    let main = d.put("main.c", include_str!("routines.c"));
    let exe = d.0.join("main");
    run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(&exe).arg(&main).args(&parts));
    assert_eq!(run(&mut Command::new(&exe)), "all right\n");
}
