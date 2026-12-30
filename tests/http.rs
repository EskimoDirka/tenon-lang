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
fn mistakes_are_refused() {
    let src = std::fs::read_to_string(FILE).unwrap();
    for (name, from, to, code) in [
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
    ] {
        let mut blocks: Vec<String> = src.trim_end().split("\n\n").map(|b| b.to_owned()).collect();
        let b = blocks.iter_mut().find(|b| b.starts_with(&format!("block {name}\n"))).unwrap();
        assert!(b.contains(from), "{name}: {from}");
        *b = b.replacen(from, to, 1);
        let c = check_only(&(blocks.join("\n\n") + "\n"), name);
        assert!(c.contains(&code), "{name}: {from} -> {to}: {c:?}");
    }
}
fn check_only(src: &str, name: &str) -> Vec<&'static str> {
    let scope = Scope { rest: &[], only: Some(&[name]) };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect()
}
