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
        ("http_length", "  cmp r8, 5\n  ja @bad\n", "", "E-INV"),
        ("http_length", "  cmp rdx, rcx\n  jae @bad\n", "", "E-INV"),
        ("http_length", "  give r != MAX => i < e\n", "", "C-WEAK"),
        ("http_name_is", "  sub r10, 97\n  cmp r10, 25\n  ja @done\n", "", "E-INV"),
        ("http_name_is", "  give r == 1 => m == e - i\n", "", "C-UNDEF"),
    ]);
}
#[test]
fn mistakes_in_the_kind_of_body_are_refused() {
    refused(&[
        // LF LF starts a line, a line right after the last one is passed over, or the first line is.
        ("http_next_line", "  cmp byte [rdi + rax], 13\n", "  cmp byte [rdi + rax], 10\n", "E-GIVE"),
        ("http_next_line", "  mov rax, rsi\n  ret\n", "  mov rax, rsi\n  sub rax, 1\n  ret\n", "E-GIVE"),
        ("http_next_name", "  cmp rax, 3\n  jne @here\n", "  cmp rax, 2\n  je @here\n", "E-INV"),
        ("http_next_name", "  cmp rax, 3\n  je @skip\n", "  cmp rax, 2\n  jae @skip\n", "E-INV"),
        // Another letter, `Transfer\rEncoding:` counts, or one byte past the end is read as the name.
        ("http_name_kind", "0x2d746e65746e6f63", "0x2d746e65746e6f62", "E-GIVE"),
        ("http_name_kind", "  mov r8, 0x2020202020202000\n", "  mov r8, 0x2020202020202020\n", "E-GIVE"),
        ("http_name_kind", "  cmp r9, 15\n", "  cmp r9, 14\n", "E-BOUNDS"),
        // Both lengths, or a bad number.
        ("http_body_rule", "  test rdx, rdx\n  jne @done\n", "", "E-GIVE"),
        ("http_body_rule", "  cmp r8, -1\n  je @done\n", "", "E-GIVE"),
        ("http_body_rule", "  give once && (minor == 0 || h == 1) && t == 0 && c == 0 => k == 0\n", "", "C-WEAK"),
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
    let scope = Scope { rest: &[], only: Some(&[name]) };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect()
}
