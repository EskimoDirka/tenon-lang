//! Ghost regions (SPEC.md section 19): arrays that only contract lines and `ghost` lines can see.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, in_parallel, Checked, Level, Opts, Scope};
use tenon::solve::Solver;
use tenon::syntax::{parse, print, Kind};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(file: &str) -> String {
    std::fs::read_to_string(Path::new(ROOT).join("tests/programs").join(file)).unwrap()
}
fn check(src: &str, block: &str) -> (Level, Checked) {
    let scope = Scope { only: Some(&[block]), ..Default::default() };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    (c.reports.iter().find(|r| r.id == block).map_or(Level::None, |r| r.level), c)
}
/// Each of these blocks, which must be the last of its text, is refused with this code.
fn refused(cases: &[(String, &str)]) {
    let wrong = in_parallel(cases.len(), |i| {
        let (src, code) = &cases[i];
        let name = src[src.rfind("block ").unwrap() + 6..].lines().next().unwrap();
        let (l, c) = check(src, name);
        let text = c.json.to_string();
        (l == Level::Proven || c.ok || !text.contains(&format!("\"code\":\"{code}\""))).then(|| format!("not {code}:\n{src}{text}"))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn ghosts_are_proven() {
    let all: Vec<(String, String)> = ["ghosts.tn", "ghost_list.tn"].iter().flat_map(|f| parse(&read(f)).unwrap().into_iter().map(|b| (read(f), b.name))).collect();
    let bad = in_parallel(all.len(), |i| {
        let (l, c) = check(&all[i].0, &all[i].1);
        (l != Level::Proven).then(|| c.json.to_string())
    });
    assert!(bad.iter().all(Option::is_none), "{bad:?}");
}

#[test]
fn mistakes_in_ghosts_are_refused() {
    // File, block, from, to. None of them changes the code, or the ghosts are right and the code is not.
    let cases = [
        ("ghost_list.tn", "list_push", "then 1 else rank[rdx] + 1", "then 1 else rank[rdx]"),
        ("ghost_list.tn", "list_push", "  ghost rank[rcx] = if rdx == MAX then 1 else rank[rdx] + 1\n", ""),
        ("ghost_list.tn", "list_push", "  mov qword [rdi + rcx*8], rdx\n", "  mov qword [rdi + rcx*8], rcx\n"),
        ("ghost_list.tn", "list_remove_after", "  ghost rank[rax] = 0\n", ""),
        ("ghost_list.tn", "list_remove_after", "  ghost rank[rax] = 0\n", "  ghost rank[rcx] = 0\n"),
        ("ghost_list.tn", "list_insert_after", "rank[i] >= rank[r8]", "rank[i] > rank[r8]"),
        ("ghost_list.tn", "list_insert_after", "  ghost rank[r8] = rank[rcx]\n", ""),
        ("ghost_list.tn", "list_insert_after", "  mov qword [rdi + rcx*8], r8\n", ""),
        ("ghosts.tn", "ghost_empty", "rank[i] = 0", "rank[i] = i"),
        // `old` is the entry, and the value is read before any element changes.
        ("ghosts.tn", "ghost_shift", "rank[i - 1]\n  ret", "rank[i]\n  ret"),
        ("ghosts.tn", "ghost_twice", "  call ghost_shift\n  call ghost_shift\n  ret", "  call ghost_shift\n  push rax\n  pop rax\n  ret"),
        ("ghosts.tn", "ghost_trail", "  ghost seen[rcx] = rax\n", ""),
        // After a pass the loop knows nothing of what a `ghost` line in it changed.
        ("ghosts.tn", "ghost_trail", "  inv forall i in 0..rcx: seen[i] == z[i]\n", ""),
    ];
    let wrong = in_parallel(cases.len(), |i| {
        let (file, id, from, to) = cases[i];
        let src = read(file);
        let at = src.find(&format!("block {id}\n")).unwrap();
        let end = at + src[at..].find("\n}\n").unwrap();
        assert!(src[at..end].contains(from), "{id}: {from}");
        let (l, c) = check(&format!("{}{}", &src[..at], src[at..].replacen(from, to, 1)), id);
        let text = c.json.to_string();
        (l == Level::Proven || c.ok || text.contains("E-PARSE") || text.contains("E-CANON") || text.contains("E-FLOW")).then(|| format!("{id}: {from}: {text}"))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// One block over a region `d` and a ghost `g`, with these lines added to its header and its body.
fn one(ghost: &str, header: &str, body: &str) -> String {
    format!("block one\n  in rdi = d: &mut [u64; n]\n  in rsi = n: u64\n{ghost}  clobber none\n  stack 0\n{header}  give n == n\n{{\n{body}  ret\n}}\n")
}
const G: &str = "  in ghost0 = g: &mut [u64; n]\n";

#[test]
fn code_cannot_see_a_ghost() {
    let names = |line: &str| (one(G, "", &format!("  {line}\n")), "E-PARSE");
    let mut cases: Vec<(String, &str)> = ["mov rax, ghost0", "mov ghost0, rax", "mov rax, qword [ghost0]", "mov qword [ghost0], 1", "lea rax, [ghost0]", "push ghost0", "pop ghost0", "add rdi, ghost0", "mov rax, qword [rdi + ghost0*8]"]
        .map(names)
        .into();
    cases.extend([
        (one(G, "", "").replace("clobber none", "clobber ghost0"), "E-PARSE"),
        (one(G, "", "  ghost g[0] = ghost0\n"), "E-PARSE"),
        (one(G, "  need ghost0 == 0\n", ""), "E-PARSE"),
        // Nor is it reached by a pointer, or returned.
        (one(&format!("{G}  in rdx = p: ptr g\n"), "", ""), "E-PARSE"),
        (one(&format!("{G}  out rax = p: ptr g\n"), "", "  xor eax, eax\n").replace("clobber none", "clobber flags"), "E-PARSE"),
        (one("  out ghost0 = g: u64\n", "", ""), "E-PARSE"),
        (one("  in ghost0 = g: u64\n", "", ""), "E-PARSE"),
        // What a register holds must be known.
        (one(G, "  need n != 0\n", "  ghost g[0] = rax\n"), "E-JUNK"),
        (one(G, "  need n != 0\n", "  ghost g[0] = rdi\n"), "E-PTR"),
    ]);
    refused(&cases);
}

#[test]
fn headers_with_ghosts_are_checked() {
    let cases = [
        // Its length would be taken for a small one, and no address says so.
        (one("  in rdx = m: u64\n  in ghost0 = g: &mut [u64; m]\n", "", ""), "E-PARSE"),
        (one("  in ghost0 = g: &mut [u64; 2305843009213693952]\n", "", ""), "E-PARSE"),
        (one("  in rdx = m: u64\n  in ghost0 = g: &mut [u64; m]\n  in ghost1 = h: &mut [u64; m]\n", "", ""), "E-PARSE"),
        (one("  in ghost0 = g: &mut [u8; n]\n", "", ""), "E-PARSE"),
        (one(G, "  live g[i]: i < n\n", ""), "E-PARSE"),
        (one(G, "", "").replace("  give n == n\n", "  give n == n\n  loose g\n"), "E-PARSE"),
        (one(G, "", "").replace("  give n == n\n", "  give n == n\n  secret g\n"), "E-PARSE"),
        (one(G, "", "").replace("  give n == n\n", "  give n == n\n  secret d\n  reveal g\n"), "E-PARSE"),
        // Only ghosts, only those that may change, and with a value that makes sense.
        (one(G, "  need n != 0\n", "  ghost d[0] = 1\n"), "E-PARSE"),
        (one(G, "  need n != 0\n", "  ghost h[0] = 1\n"), "E-PARSE"),
        (one("  in ghost0 = g: &[u64; n]\n", "  need n != 0\n", "  ghost g[0] = 1\n"), "E-WRITE"),
        (one(G, "", "  ghost g[0] = 1\n"), "C-UNDEF"),
        (one(G, "", "  ghost g[n] = 1\n"), "C-UNDEF"),
        (one(G, "  need n != 0\n", "  ghost g[0] = g[0] + 1\n"), "C-UNDEF"),
        (one(G, "", "  ghost forall i in 0..n: g[i] = g[i] + 1\n"), "C-UNDEF"),
        (one(G, "", "  ghost forall i in 0..n: g[i] = g[i + 1]\n"), "C-UNDEF"),
        (one(G, "  need n != 0\n", "  ghost g[0] = n == n\n"), "E-PARSE"),
        (one(G, "", "  ghost forall i in 1..n: g[i] = 1\n"), "E-PARSE"),
        (one(G, "", "  ghost forall i in 0..8: g[i] = 1\n"), "E-PARSE"),
        (one(G, "", "  ghost forall i in 0..n: g[i + 1] = 1\n"), "E-PARSE"),
        (one(G, "", "  ghost forall n in 0..n: g[n] = 1\n"), "E-PARSE"),
        // As the length of bytes it can be 2^56, and a ghost of as many elements says nothing else.
        (one(G, "", "").replace("&mut [u64; n]\n  in rsi", "&mut [u8; n]\n  in rsi").replace("give n == n", "give n <= 9007199254740992"), "E-GIVE"),
        // No input has such a ghost.
        (one(G, "  need n != 0 && g[0] < 3 && g[0] > 5\n", ""), "C-VACUOUS"),
    ];
    refused(&cases);
}

/// What a ghost says is a promise about memory, and memory safety never rests on one.
#[test]
fn a_ghost_makes_no_access_safe() {
    let load = |need: &str, before: &str| one("  in rdx = i: u64\n  in ghost0 = g: &mut [u64; n]\n", need, &format!("{before}  mov rax, qword [rdi + rdx*8]\n")).replace("clobber none", "clobber rax");
    refused(&[
        (load("  need n != 0\n  need g[0] == i\n  need g[0] < n\n", ""), "E-BOUNDS"),
        (load("  need n != 0\n  need i < n || g[0] < 5 && g[0] > 7\n", ""), "E-BOUNDS"),
        // Not even where the line about the ghost itself has no meaning.
        (load("", "  ghost g[rdx] = 1\n"), "E-BOUNDS"),
    ]);
    let (l, c) = check(&load("  need i < n\n", "  ghost g[rdx] = 1\n").replace("d: &mut ", "d: &"), "one");
    assert_eq!(l, Level::Proven, "{}", c.json);
}

/// A ghost may come out in more than one way, a result of the code may not, even if the ghost would tell which one it was.
#[test]
fn a_ghost_hides_no_freedom() {
    let pick = "block one\n  in rdi = d: &mut [u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  out rax = r: u64\n  clobber none\n  stack 0\n  need n != 0\n  give r == g[0]\n  give r < 2\n  give forall i in 0..n: d[i] == old d[i]\n{\n  mov eax, 1\n  ghost g[0] = 1\n  ret\n}\n";
    let c = check(pick, "one").1.json.to_string();
    assert!(c.contains("C-WEAK"), "{c}");
    let memory = "block one\n  in rdi = d: &mut [u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  clobber none\n  stack 0\n  need n != 0\n  give forall i in 0..n: d[i] == g[i]\n{\n  ghost forall i in 0..n: g[i] = d[i]\n  ret\n}\n";
    let c = check(memory, "one").1.json.to_string();
    assert!(c.contains("C-WEAK"), "{c}");
}

/// At its head a loop knows nothing of the ghosts that it changes, itself or through a call. No run is short enough to
/// show these mistakes, so only the solver can.
#[test]
fn a_loop_forgets_the_ghosts_that_it_changes() {
    let bump = "block bump\n  in rdi = d: &[u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  clobber none\n  stack 0\n  need n != 0\n  give g[0] == (if old g[0] == 7 then 8 else 7)\n{\n  ghost g[0] = if g[0] == 7 then 8 else 7\n  ret\n}\n\n";
    let looped = |inv: &str, step: &str, stack: u8, give: &str| {
        format!("{bump}block many\n  in rdi = d: &[u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  clobber rax, flags\n  stack {stack}\n  need n > 1000000\n  need g[0] == 0\n  give {give}\n{{\n  xor eax, eax\nloop @next\n  inv rax < n\n{inv}  dec n - rax\n  {step}\n  add rax, 1\n  cmp rax, rsi\n  jb @next\n  ret\n}}\n")
    };
    let line = "ghost g[0] = if g[0] == 7 then 8 else 7";
    let all = "ghost forall i in 0..n: g[i] = if g[i] == 7 then 8 else 7";
    let steps = [(line, 0), (all, 0), ("call bump", 8)];
    let wrong = in_parallel(steps.len(), |i| {
        let (step, stack) = steps[i];
        // True after the first pass only.
        let (l, c) = check(&looped("", step, stack, "g[0] == 7"), "many");
        let (right, d) = check(&looped("  inv g[0] == 0 || g[0] == 7 || g[0] == 8\n", step, stack, "g[0] == 7 || g[0] == 8"), "many");
        let refused = l == Level::Safe && c.json.to_string().contains("E-GIVE");
        // Without a run the contract is checked, and nothing was tested.
        (!refused || right != Level::Proven).then(|| format!("{step}: {} {}", c.json, d.json))
    });
    assert!(wrong.iter().all(Option::is_none), "{wrong:?}");
}

/// Nor is a contract weak because changed code leaves another ghost behind.
#[test]
fn mistakes_that_change_only_a_ghost_are_none() {
    let src = "block one\n  in rdi = d: &[u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  out rax = r: u64\n  clobber none\n  stack 0\n  need n != 0\n  give r == 5\n{\n  mov eax, 1\n  ghost g[0] = rax\n  mov eax, 5\n  ret\n}\n";
    let (l, c) = check(src, "one");
    let m = c.reports[0].mutants.as_ref().unwrap();
    assert!(l == Level::Proven && m.same > 0 && m.missed == 0, "{}", c.json);
}

#[test]
fn calls_pass_ghosts_on() {
    let set = "block set\n  in rdi = d: &mut [u64; n]\n  in rsi = n: u64\n  in ghost0 = g: &mut [u64; n]\n  clobber none\n  stack 0\n  need n != 0\n  give g[0] == 1\n  give forall i in 0..n: d[i] == old d[i]\n{\n  ghost g[0] = 1\n  ret\n}\n\n";
    let call = |ghosts: &str, give: &str| {
        format!("{set}block two\n  in rdi = d: &mut [u64; n]\n  in rsi = n: u64\n{ghosts}  clobber none\n  stack 8\n  need n != 0\n  give forall i in 0..n: d[i] == old d[i]\n{give}{{\n  call set\n  ret\n}}\n")
    };
    let both = "  in ghost0 = a: &mut [u64; n]\n  in ghost1 = b: &mut [u64; n]\n";
    let (l, c) = check(&call(both, "  give a[0] == 1\n  give b[0] == old b[0]\n"), "two");
    assert_eq!(l, Level::Proven, "{}", c.json);
    refused(&[
        (call("", ""), "E-CALL"),
        (call("  in ghost1 = a: &mut [u64; n]\n", ""), "E-CALL"),
        (call("  in ghost0 = a: &[u64; n]\n", ""), "E-WRITE"),
        (call("  in ghost0 = a: &mut [u64; 1]\n", ""), "E-CALL"),
        // Only the first element is promised.
        (call("  in ghost0 = a: &mut [u64; n]\n", "  give forall i in 0..n: a[i] == old a[i]\n"), "E-GIVE"),
        (call(both, "  give b[0] == 1\n"), "E-GIVE"),
        // What the callee gives says nothing about the time before. Without a run, only the solver can tell.
        (call(both, "  give old a[0] == 1\n").replace("need n != 0\n  give forall i in 0..n: d[i] == old d[i]\n  give old", "need n > 1000000\n  give forall i in 0..n: d[i] == old d[i]\n  give old"), "E-GIVE"),
    ]);
}

/// The same bytes with and without the `ghost` lines, and C sees no ghost.
#[test]
fn no_instruction_comes_from_a_ghost() {
    for f in ["ghosts.tn", "ghost_list.tn"] {
        let with = parse(&read(f)).unwrap();
        let mut without = with.clone();
        without.iter_mut().for_each(|b| b.body.retain(|i| !matches!(i.kind, Kind::Ghost(_))));
        assert_ne!(print(&with), print(&without));
        for (a, b) in with.iter().zip(&without) {
            let code = |b| tenon::encode::assemble(b).concat();
            assert_eq!(code(a), code(b), "{}", a.name);
            let p = tenon::cabi::prototype(a);
            assert!(!p.as_ref().is_ok_and(|p| p.contains("rank") || p.contains("seen")), "{p:?}");
        }
    }
}

#[test]
fn c_uses_a_list_without_ranks() {
    let d = std::env::temp_dir().join(format!("tenon-ghost-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    let built = run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build"]).arg(Path::new(ROOT).join("tests/programs/ghost_list.tn")).arg(d.join("list")));
    assert!(String::from_utf8_lossy(&built).contains("\"c-keeps-what-the-blocks-need-of-ghosts\""));
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-DGHOST", "-I"]).arg(&d).arg("-o").arg(d.join("main")).arg(Path::new(ROOT).join("tests/list.c")).arg(d.join("list.s")).args(extra));
        assert_eq!(run(&mut Command::new(d.join("main"))), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}
