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
    /// A program in place of Bitwuzla, which gets the question as its input.
    fn second(&self, version: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let n = format!("fake{}", std::fs::read_dir(&self.0).unwrap().count());
        let p = self.put(&n, &format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo {version}; exit; fi\n{script}\n"));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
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
    // Callers that keep their word notice nothing of the checks.
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(&exe).arg(&main).args(&parts).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), "all right\n");
    }
    // The headers are also C++.
    let cpp = d.put("main.cpp", "#define TENON_CHECK\n#include \"msg.h\"\n#include \"ring.h\"\nint main() { copy(nullptr, nullptr, 0); }\n");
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
    let d = Dir::new("second");
    let out = d.0.join("x");
    let copy = Path::new(ROOT).join("samples/copy.tn");
    let fake = |version: &str, answer: &str| build(&copy, &out, Some(&d.second(version, &format!("cat >/dev/null\n{answer}"))));
    let missing = build(&copy, &out, Some(&d.0.join("missing")));
    assert_eq!(missing.status.code(), Some(2), "{}", text(&missing.stdout));
    assert_eq!(fake("0.11.0", "echo unsat").status.code(), Some(2));
    for (answer, why) in [
        ("echo sat", "the solvers do not agree: Z3 says unsat, Bitwuzla says sat"),
        ("echo unknown", "Z3 says unsat, but Bitwuzla gave no clear answer: it said `unknown`"),
        ("true", "it said ``"),
        ("exit 1", "gave no answer: the solver failed with exit status: 1"),
        ("echo unsat; echo sat", "it said `unsat sat`"),
        ("echo unsat; echo", "it said `unsat `"),
    ] {
        let o = fake("0.11.1", answer);
        assert_eq!(o.status.code(), Some(1), "{answer}: {}", text(&o.stdout));
        let j = text(&o.stdout);
        assert!(j.contains("E-UNKNOWN") && j.contains(why) && !j.contains(r#""level":"L2""#), "{answer}: {j}");
    }
    assert!(!d.0.join("x.s").exists() && !d.0.join("x.h").exists());

    // The reason is named wherever an answer is missing. This one has none for questions about 0x4d2 and some kind of answer.
    let real = std::env::var("TENON_BITWUZLA").unwrap_or(format!("{ROOT}/tools/bitwuzla"));
    let gone = d.second("0.11.1", "");
    std::fs::write(&gone, "#!/bin/sh\necho 0.11.1\nrm \"$0\"\n").unwrap();
    // The right answer counts only if it is all that the solver said, and if it ended well.
    let then = |more: &str| d.second("0.11.1", &format!("'{real}' \"$@\"; {more}"));
    assert_eq!(build(&copy, &out, Some(&then("true"))).status.code(), Some(0));
    assert_eq!((std::fs::remove_file(out.with_extension("s")).is_ok(), std::fs::remove_file(out.with_extension("h")).is_ok()), (true, true));
    for (fake, why) in [
        (gone, "Bitwuzla gave no answer: "),
        (then("echo more"), "sat more`"),
        (then("echo --; echo unsat; echo sat"), "sat -- unsat sat`"),
        (then("printf '\\377\\n'; echo sat; echo unsat"), "gave no answer: the solver's output cannot be read"),
        (then("printf 'error \\377'"), "gave no answer: the solver's output cannot be read"),
        (then("exit 3"), "the solver failed with exit status: 3"),
        (then("kill -9 $$"), "the solver failed with signal: 9"),
        (then("exec >&-; exit 3"), "the solver failed with exit status: 3"),
    ] {
        let j = text(&build(&copy, &out, Some(&fake)).stdout);
        assert!(j.contains("E-UNKNOWN") && j.contains(why) && !j.contains(r#""level":"L2""#), "{why}: {j}");
    }
    let deaf = |to: &str| d.second("0.11.1", &format!("q=$(cat); case $q in {to}) echo unknown;; *) echo \"$q\" | '{real}' \"$@\";; esac"));
    let one = |need: &str| d.put("one.tn", &format!("block one\n  in rdi = a: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n{need}  give r >= 1234\n  loose r\n{{\n  mov eax, 2000\n  ret\n}}\n"));
    for (need, to, why) in [
        ("", "nothing", None),
        ("", "*4d2*", Some("could not decide whether `loose r` is needed: Z3 says sat, but Bitwuzla gave no clear answer")),
        ("  need a > 77\n", "*4d2*4d2*4d2*", None),
        ("  need a > 77\n", "*4d*", Some("could not find an input that satisfies every `need` line: Z3 says sat, but Bitwuzla gave no clear answer")),
    ] {
        let o = build(&one(need), &out, Some(&deaf(to)));
        let j = text(&o.stdout);
        // `loose` needs an approval, so this is never built. Nothing else may be wrong.
        assert_eq!(j.matches(r#""code":""#).count(), 1 + why.is_some() as usize, "{to}: {j}");
        assert!(why.is_none_or(|w| j.contains(w) && j.contains("E-UNKNOWN")), "{to}: {j}");
    }
}

/// What else the machine does decides nothing: a solver is given up by the processor time that it used, not by the clock.
#[test]
fn a_solver_that_has_to_wait_is_not_given_up() {
    use std::time::{Duration, Instant};
    use tenon::solve::Proc;
    let ms = Duration::from_millis;
    let ask = |script: &str, work, hang| {
        let mut p = Proc::start("/bin/sh", &["-c", script]).unwrap();
        p.close();
        let t = Instant::now();
        (p.lines(&None, work, hang), t.elapsed())
    };
    // It waits longer than it may work, and gets its answer.
    assert_eq!(ask("sleep 1; echo unsat", ms(300), ms(20_000)).0, Ok(vec!["unsat".to_string()]));
    // So does one that works for longer than it may be idle.
    let count = "i=0; while [ $i -lt 2500000 ]; do i=$((i+1)); done; echo sat";
    assert_eq!(ask(count, ms(60_000), ms(700)).0, Ok(vec!["sat".to_string()]));
    let (busy, t) = ask("while :; do :; done", ms(1000), ms(20_000));
    assert_eq!(busy, Err("no answer after 1 s of processor time".into()));
    assert!(t >= ms(1000), "{t:?}");
    assert_eq!(ask("exec sleep 30", ms(20_000), ms(500)).0, Err("the solver hung".into()));
    // What it said before is no answer.
    assert_eq!(ask("echo unsat; exec sleep 30", ms(20_000), ms(500)).0, Err("the solver hung".into()));
    assert_eq!(ask("echo unsat; exec sleep 30 >&-", ms(20_000), ms(500)).0, Err("the solver hung".into()));

    // Bitwuzla's own limits in seconds go by the clock. This one is on a machine so busy that any such time is over at once.
    let d = Dir::new("slow");
    let real = std::env::var("TENON_BITWUZLA").unwrap_or(format!("{ROOT}/tools/bitwuzla"));
    let slow = d.second("0.11.1", &format!("case \"$*\" in *time*|*-t*|*-T*) cat >/dev/null; echo unknown;; *) exec '{real}' \"$@\";; esac"));
    let o = build(&Path::new(ROOT).join("samples/copy.tn"), &d.0.join("x"), Some(&slow));
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stdout));
}

/// With `TENON_CHECK`, a call that breaks what the header asks for is stopped, with the line that it breaks.
#[test]
fn c_callers_can_be_checked() {
    let end = "clobber none / stack 0 / give 0 == 0";
    // Header, a call that keeps to it, and calls that do not, each with the line that is named.
    let cases = [
        ("in rdi = a: &mut [u64; n] / in rsi = b: &[u8; m] / in rdx = n: u64 / in rcx = m: u64", vec!["w, b, 2, 9", "w, b + 16, 2, 1", "0, 0, 0, 0", "0, b, 0, 9"], vec![
            ("0, b, 2, 9", "a is a region of this length"),
            ("w, 0, 2, 9", "b is a region of this length"),
            ("w, b, UINT64_C(1) << 61, 9", "a is a region of this length"),
            ("w, (uint8_t *)w, 2, 1", "a and b do not overlap"),
            ("w, (uint8_t *)w + 15, 2, 9", "a and b do not overlap"),
            ("w + 1, (uint8_t *)w, 2, 9", "a and b do not overlap"),
        ]),
        ("in rdi = a: &[u8; 4] / in rsi = b: &[u8; 4] / in rdx = c: &mut [u8; 4]", vec!["b, b + 1, b + 5"], vec![
            ("b, b + 1, b + 4", "c and b do not overlap"),
            ("b, b + 8, b + 3", "c and a do not overlap"),
        ]),
        ("in rdi = a: &mut [u8; 4] / in rsi = b: &mut [u8; 4]", vec!["b, b + 4", "b + 4, b"], vec![
            ("b, b + 3", "a and b do not overlap"),
            ("b + 3, b", "a and b do not overlap"),
            ("b, b", "a and b do not overlap"),
        ]),
        ("in rdi = h: &[u32; n] / in rsi = n: u64 / in rdx = p: ptr h / need p != 2", vec!["d, 4, 0", "d, 4, d", "d, 4, d + 3"], vec![
            ("d, 4, d + 4", "p is NULL or leads to an element of h"),
            ("d, 4, d - 1", "p is NULL or leads to an element of h"),
            ("d, 4, (uint32_t *)((char *)d + 2)", "p is NULL or leads to an element of h"),
            ("d, 4, d + 2", "p != 2"),
        ]),
        // Small numbers do not become `int`, and names of C are no trouble.
        ("in dil = int: u8 / in esi = x: u32 / def s = int + x / need int - 1 < 200 || int == 0 / need s < 0x100000000", vec!["0, 5", "200, 5"], vec![
            ("201, 5", "int - 1 < 200 || int == 0"),
            ("255, 0xffffffff", "int - 1 < 200 || int == 0"),
            ("200, 0xffffffff", "s < 0x100000000"),
        ]),
        ("in rdi = a: &[u8; n] / in rsi = n: u64 / need n > 0 => a[n - 1] == 0 / need forall i in 0..n: a[i] < 5 => a[i] != 3", vec!["b, 0", "z, 3"], vec![
            ("b, 2", "n > 0 => a[n - 1] == 0"),
            ("three, 3", "forall i in 0..n: a[i] < 5 => a[i] != 3"),
        ]),
        ("in rdi = a: &[u8; n] / in rsi = n: u64 / need exists i in 0..n: a[i] == 3 / need n > 1 => forall i in 1..n: forall j in i..n: a[i] >= a[j]", vec!["three, 3", "three, 1"], vec![
            ("z, 3", "exists i in 0..n: a[i] == 3"),
            ("three, 0", "exists i in 0..n: a[i] == 3"),
            ("up, 4", "n > 1 => forall i in 1..n: forall j in i..n: a[i] >= a[j]"),
        ]),
        // Nor are names that the checks use themselves.
        ("in rdi = tenon_end_0: &[u8; n] / in rsi = n: u64 / need exists tenon_met in 0..n: tenon_end_0[tenon_met] == 3 && tenon_met == 0", vec!["three, 3"], vec![
            ("up + 1, 3", "exists tenon_met in 0..n"),
        ]),
        ("in rdi = int: &[u8; uint64_t] / in rsi = uint64_t: u64 / in rdx = int_: u64 / need forall UINT64_MAX in 0..uint64_t: int[UINT64_MAX] != int_", vec!["three, 3, 2"], vec![
            ("three, 3, 1", "forall UINT64_MAX in 0..uint64_t"),
        ]),
        ("in rdi = x: u64 / in rsi = y: u64 / need y != 0 && x ÷ y == 3 && x % y == 1 / need (if y > 2 then x >> 1 else (x & 1) | (6 ^ 1)) == 5 / need !(x * 2 == 22) / need x + 1 <= MAX", vec!["10, 3"], vec![
            ("10, 0", "y != 0 && x / y == 3 && x % y == 1"),
            ("7, 2", "(if y > 2 then x >> 1 else"),
            ("13, 4", "(if y > 2 then x >> 1 else"),
        ]),
        ("in rdi = b: &[u8; n] / in rsi = n: u64 / def digit(int) = int >= 48 && int <= 57 / def at(k, c) = digit(c) || k < n && b[k] == c / need at(n >> 1, n + 6)", vec!["three, 50", "three, 42"], vec![
            ("up, 4", "at(n >> 1, n + 6)"),
        ]),
        // What the default `TENON_FAIL` uses.
        ("in rdi = stderr: &[u8; abort] / in rsi = abort: u64 / in rdx = fprintf: u64 / need fprintf < 2", vec!["b, 2, 1"], vec![
            ("b, 2, 2", "fprintf < 2"),
        ]),
    ];
    let d = Dir::new("checked");
    let (mut blocks, mut stubs, mut calls) = (String::new(), String::from("#include <stdint.h>\nint called;\n"), String::new());
    for (k, (head, good, bad)) in cases.iter().enumerate() {
        let head: String = format!("{head} / {end}").split(" / ").map(|l| format!("  {}\n", l.replace('÷', "/"))).collect();
        // `need` comes after the other lines of the head.
        let (need, first): (Vec<&str>, Vec<&str>) = head.lines().partition(|l| l.starts_with("  need"));
        let at = first.iter().position(|l| l.starts_with("  give")).unwrap();
        let head = [&first[..at], &need, &first[at..]].concat();
        // `def` comes after `stack`.
        let (defs, mut head): (Vec<&str>, Vec<&str>) = head.into_iter().partition(|l| l.starts_with("  def"));
        let at = head.iter().position(|l| l.starts_with("  stack")).unwrap() + 1;
        head.splice(at..at, defs);
        blocks += &format!("block f{k}\n{}\n{{\n  ret\n}}\n\n", head.join("\n"));
        good.iter().for_each(|c| calls += &format!("  OK(f{k}({c}));\n"));
        bad.iter().for_each(|(c, line)| calls += &format!("  BAD(f{k}({c}), \"{line}\");\n"));
    }
    let parsed = parse(blocks.trim_end()).unwrap_or_else(|e| panic!("{e:?}\n{blocks}"));
    for b in &parsed {
        stubs += &format!("{} {{ called++; }}\n", prototype(b).unwrap().trim_end_matches(';'));
    }
    d.put("f.h", &tenon::cabi::header(&parsed));
    let stubs = d.put("stubs.c", &stubs);
    let main = d.put("main.c", &format!(r#"#include <setjmp.h>
#include <stdio.h>
#include <string.h>
static jmp_buf out;
static const char *line;
#define TENON_CHECK
#define TENON_FAIL(block, text) (line = text, longjmp(out, 1))
#include "f.h"
extern int called;
static uint64_t w[4];
static uint32_t d[8];
static uint8_t b[32] = {{1, 2, 3}}, z[4], three[3] = {{3, 1, 0}}, up[4] = {{3, 1, 0, 1}};
#define TRY(call) line = ""; called = 0; if (!setjmp(out)) call
#define OK(call) do {{ TRY(call); if (called != 1 || *line) {{ printf("%s: stopped by %s\n", #call, line); return 1; }} }} while (0)
#define BAD(call, want) do {{ TRY(call); if (called || strncmp(line, want, strlen(want))) {{ printf("%s: %s, not %s\n", #call, line, want); return 1; }} }} while (0)
int main(void) {{
{calls}  puts("all right");
  return 0;
}}
"#));
    let exe = d.0.join("main");
    run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-Wno-unused-parameter", "-O1", "-o"]).arg(&exe).arg(&main).arg(&stubs));
    let o = Command::new(&exe).output().unwrap();
    assert_eq!(text(&o.stdout), "all right\n");
    // By default the program ends, and says why.
    let main = d.put("one.c", "#define TENON_CHECK\n#include \"f.h\"\nint main(void) { f9(10, 0); return 0; }\n");
    run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-Wno-unused-parameter", "-o"]).arg(&exe).arg(&main).arg(&stubs));
    let o = Command::new(&exe).output().unwrap();
    assert!(!o.status.success() && text(&o.stderr) == "f9: the caller breaks `y != 0 && x / y == 3 && x % y == 1`\n", "{}", text(&o.stderr));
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
        let o = build(&Path::new(ROOT).join(format!("programs/{name}.tn")), &d.0.join(name), None);
        assert_eq!(o.status.code(), Some(0), "{name}: {}", text(&o.stdout));
        parts.push(d.0.join(format!("{name}.s")));
    }
    let main = d.put("main.c", include_str!("routines.c"));
    let exe = d.0.join("main");
    // Callers that keep their word notice nothing of the checks.
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-o"]).arg(&exe).arg(&main).args(&parts).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), "all right\n");
    }
}
