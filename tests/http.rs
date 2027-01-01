//! `programs/http.tn`, the request line and headers of HTTP/1.1: called from C, and broken on purpose.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, Opts, Scope};
use tenon::solve::Solver;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/http.tn");

/// `build` proves the file with both solvers. C then compares it with a plain parser, on every byte value at
/// every place of a few requests, cut off at every length.
#[test]
fn c_calls_the_parser() {
    let d = std::env::temp_dir().join(format!("tenon-http-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("http")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/http.c");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        let exe = d.join("main");
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("http.s")).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// Mistakes that parsers have made, and contracts that say too little.
#[test]
fn mistakes_in_the_head_are_refused() {
    refused(&[
        ("http_header_line", "  cmp byte [rdi + rax], 58\n  jne @stop\n", "", "E-GIVE"),
        ("http_header_line", "  cmp byte [rdi + rax], 10\n  jne @stop\n", "", "E-GIVE"),
        ("http_header_line", "  cmp rax, rsi\n  jae @stop\n", "", "E-BOUNDS"),
        ("http_header_line", "  mov eax, 3\n", "  mov eax, 1\n", "E-GIVE"),
        ("http_request_line", "  cmp byte [rdi + rax], 32\n  jne @stop\n", "", "E-GIVE"),
        ("http_request_line", "  lea rcx, [r8 + 11]\n", "  lea rcx, [r8 + 10]\n", "E-GIVE"),
        ("http_value_end", "  cmp rcx, 127\n  je @done\n", "", "E-INV"),
        ("http_value_end", "  lea r8, [rax + 16]\n", "  lea r8, [rax + 15]\n", "E-BOUNDS"),
        ("http_version_end", "  cmp byte [rdi + rax], 49\n", "  cmp byte [rdi + rax], 50\n", "E-GIVE"),
        ("http_empty_lines", "  give s + 1 < n && b[s] == 13 => b[s + 1] != 10\n", "", "C-WEAK"),
        ("http_trim_end", "  give t > s => b[t - 1] != 32 && b[t - 1] != 9\n", "", "C-WEAK"),
    ]);
}
#[test]
fn mistakes_in_the_body_are_refused() {
    refused(&[
        ("http_chunk_line", "  cmp rax, rdx\n  je @stop\n", "", "E-GIVE"),
        ("http_chunk_line", "  cmp rax, rdx\n  jne @stop\n  jmp @end\n", "  jmp @end\n", "E-GIVE"),
        ("http_hex_end", "  cmp rax, r10\n  jae @done\n", "", "E-INV"),
        ("http_chunk_size", "  add r11, 9\n", "  add r11, 10\n", "E-INV"),
        ("http_chunk_size", "  need i <= e && e <= n && e <= i + 16\n", "  need i <= e && e <= n\n", "C-UNDEF"),
        ("http_chunk_end", "  cmp byte [rdi + rcx], 10\n  jne @done\n", "", "E-GIVE"),
        // Wrong for numbers of 20 digits only. With which line the solver shows it depends on its luck (seen with five seeds).
        ("http_length", "  cmp r8, 5\n  ja @bad\n", "", "E-GIVE"),
        ("http_length", "  cmp rdx, rcx\n  jae @bad\n", "", "E-INV"),
        ("http_length", "  give r != MAX => i < e\n", "", "C-WEAK"),
        ("http_name_is", "  sub r10, 97\n  cmp r10, 25\n  ja @done\n", "", "E-INV"),
        ("http_name_is", "  give r == 1 => m == e - i\n", "", "C-UNDEF"),
    ]);
}
/// The block for all headers is large, so most mistakes in it take minutes to refuse: `evidence/http/README.md` has some of them.
#[test]
fn mistakes_in_the_headers_are_refused() {
    refused(&[
        ("http_headers", "  cmp rax, rsi\n  jae @done\n  cmp byte [rdi + rax], 10\n", "  cmp byte [rdi + rax], 10\n", "E-BOUNDS"),
        // Another letter, or a name that is one byte longer than the check for it reads.
        ("http_which_name", "0x2d746e65746e6f63", "0x2d746e65746e6f62", "E-GIVE"),
        ("http_which_name", "  cmp r9, 14\n", "  cmp r9, 13\n", "E-BOUNDS"),
        // `a]` as an address, a number that is too large, blanks inside a number, `ccc` for `chunked`.
        ("http_address_step", "  cmp rdx, 5\n  jne @done\n  mov r8d, 6\n", "  mov r8d, 6\n", "E-GIVE"),
        ("http_size_step", "  cmp r11, 5\n  ja @big\n", "", "E-GIVE"),
        ("http_size_step", "  cmp rdx, 2\n", "  cmp rdx, 3\n", "E-GIVE"),
        ("http_coded_step", "  shr r10, 8\n", "", "E-GIVE"),
        // A second line of the same name counts as good, or a length beside `chunked`.
        ("http_host_end", "  test r9, r9\n  jne @done\n", "", "E-GIVE"),
        ("http_size_end", "  cmp r9, -1\n  jne @done\n", "", "E-GIVE"),
        ("http_coded_end", "  test r9, r9\n  jne @done\n", "", "E-GIVE"),
        ("http_body_kind", "  cmp r13, -1\n  jne @done\n", "", "E-GIVE"),
        ("http_body_kind", "  need host <= 2\n", "", "E-GIVE"),
        ("http_coded_step", "  give rest == (if t == 8 then 0 else 0x64656b6e756863 >> 8 * t)\n", "", "C-WEAK"),
    ]);
}
fn refused(cases: &[(&str, &str, &str, &str)]) {
    let src = std::fs::read_to_string(FILE).unwrap();
    let mut passed = vec![];
    for (name, from, to, code) in cases {
        let mut blocks: Vec<String> = src.trim_end().split("\n\n").map(|b| b.to_owned()).collect();
        let b = blocks.iter_mut().find(|b| b.starts_with(&format!("block {name}\n"))).unwrap();
        assert!(b.contains(from), "{name}: {from}");
        *b = b.replacen(from, to, 1);
        let c = check_only(&(blocks.join("\n\n") + "\n"), name);
        if !c.contains(code) {
            passed.push(format!("{name}: {from} -> {to}: {c:?}"));
        }
    }
    assert!(passed.is_empty(), "{passed:#?}");
}
fn check_only(src: &str, name: &str) -> Vec<&'static str> {
    let scope = Scope { only: Some(&[name]), ..Default::default() };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect()
}
