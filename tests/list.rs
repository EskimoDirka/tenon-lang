//! Lists and a search tree whose links are numbers (SPEC.md section 18): `programs/list.tn` and `samples/tree_has.tn`.
use std::path::Path;
use std::process::Command;
use tenon::check::{check_part, in_parallel, Checked, Level, Opts, Scope};
use tenon::solve::Solver;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

fn read(file: &str) -> String {
    std::fs::read_to_string(Path::new(ROOT).join(file)).unwrap()
}
fn check(src: &str, block: &str) -> (Level, Checked) {
    let scope = Scope { only: Some(&[block]), ..Default::default() };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    (c.reports.iter().find(|r| r.id == block).unwrap_or_else(|| panic!("{}", c.json)).level, c)
}

#[test]
fn lists_and_a_tree_are_proven() {
    let blocks = ["list_has", "list_push", "list_remove_after", "rank_shift", "list_insert_after", "tree_has"];
    let bad = in_parallel(blocks.len(), |i| {
        let file = if blocks[i] == "tree_has" { "samples/tree_has.tn" } else { "programs/list.tn" };
        let (l, c) = check(&read(file), blocks[i]);
        (l != Level::Proven).then_some(c.json)
    });
    assert!(bad.iter().all(Option::is_none), "{bad:?}");
}

#[test]
fn mistakes_in_lists_are_refused() {
    let cases = [
        // Without the line that rules out a circle nothing shows that the walk ends, without the one about ranks between
        // two nodes nothing shows that it meets every node.
        ("list_has", " && rank[next[i]] < rank[i]\n", "\n"),
        ("list_has", "  need forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] != 0 && rank[j] < rank[i] => next[i] != MAX && rank[j] <= rank[next[i]]\n", ""),
        ("list_has", "  need forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] == rank[i] => i == j\n", ""),
        // A link from memory is used without a look at its size.
        ("list_has", "  jb @next\n", "  cmp rcx, -1\n  jne @next\n"),
        // Leaves the first node out, and says yes at the end.
        ("list_has", "  jae @done\n", "  jae @done\n  mov rcx, qword [rdi + rcx*8]\n  cmp rcx, rdx\n  jae @done\n"),
        ("list_has", "  jb @next\n  ret\n", "  jb @next\n  mov eax, 1\n  ret\n"),
        // The new node has the rank of the old first one, leads to itself, or has no rank.
        ("list_push", "  mov eax, 1\n", "  xor eax, eax\n"),
        ("list_push", "  mov qword [rdi + r8*8], rcx\n", "  mov qword [rdi + r8*8], r8\n"),
        ("list_push", "  mov qword [rsi + r8*8], rax\n", ""),
        // The node that was taken out keeps its rank, the list ends there, or the wrong one goes.
        ("list_remove_after", "  mov qword [rsi + rax*8], 0\n", ""),
        ("list_remove_after", "  mov qword [rdi + r8*8], r9\n", "  mov qword [rdi + r8*8], -1\n"),
        ("list_remove_after", "  mov qword [rsi + rax*8], 0\n", "  mov qword [rsi + r8*8], 0\n"),
        // No room is made for the new rank, and the rest of the list is lost.
        ("list_insert_after", "  call rank_shift\n", ""),
        ("list_insert_after", "  mov qword [rdi + r9*8], rax\n", ""),
        ("rank_shift", "  jb @skip\n", "  jbe @skip\n"),
        // Left for right, and a tree whose keys are in no order.
        ("tree_has", "  ja @left\n", "  jb @left\n"),
        ("tree_has", "  need forall i in 0..n: on[i] == 1 => low[i] < key[i] && key[i] < high[i]\n", ""),
    ];
    let wrong = in_parallel(cases.len(), |i| {
        let (id, from, to) = cases[i];
        let src = read(if id == "tree_has" { "samples/tree_has.tn" } else { "programs/list.tn" });
        let at = src.find(&format!("block {id}\n")).unwrap();
        assert!(src[at..src[at..].find("\n}\n").unwrap() + at].contains(from), "{id}: {from}");
        let (l, c) = check(&format!("{}{}", &src[..at], src[at..].replacen(from, to, 1)), id);
        let text = c.json.to_string();
        let parsed = !text.contains("E-PARSE") && !text.contains("E-CANON");
        (l == Level::Proven || c.ok || !parsed).then(|| format!("{id}: {from}: {}", c.json))
    });
    let wrong: Vec<String> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn c_uses_a_list() {
    let d = std::env::temp_dir().join(format!("tenon-list-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build"]).arg(Path::new(ROOT).join("programs/list.tn")).arg(d.join("list")));
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(d.join("main")).arg(Path::new(ROOT).join("tests/list.c")).arg(d.join("list.s")).args(extra));
        assert_eq!(run(&mut Command::new(d.join("main"))), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}
