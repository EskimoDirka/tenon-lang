//! Lists and a search tree whose links are numbers (SPEC.md section 18): `programs/list.tn` and `samples/tree_has.tn`.
use std::path::Path;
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
    let blocks = ["list_has", "list_push", "list_remove_after", "list_insert_after", "tree_has"];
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
        ("list_has", "  jb @next\n", "  cmp rdx, -1\n  jne @next\n"),
        // Leaves the first node out, and says yes at the end.
        ("list_has", "  jae @done\n", "  jae @done\n  mov rdx, qword [rdi + rdx*8]\n  cmp rdx, rsi\n  jae @done\n"),
        ("list_has", "  jb @next\n  ret\n", "  jb @next\n  mov eax, 1\n  ret\n"),
        // The new node has the rank of the old first one, leads to itself, or has no rank.
        ("list_push", "rank[rdx] + 1\n", "rank[rdx]\n"),
        ("list_push", "  mov qword [rdi + rcx*8], rdx\n", "  mov qword [rdi + rcx*8], rcx\n"),
        ("list_push", "  ghost rank[rcx] = if rdx == MAX then 1 else rank[rdx] + 1\n", ""),
        // The node that was taken out keeps its rank, the list ends there, or the wrong one goes.
        ("list_remove_after", "  ghost rank[rax] = 0\n", ""),
        ("list_remove_after", "  mov qword [rdi + rcx*8], r8\n", "  mov qword [rdi + rcx*8], -1\n"),
        ("list_remove_after", "  ghost rank[rax] = 0\n", "  ghost rank[rcx] = 0\n"),
        // No room is made for the new rank, or for one too few, and the rest of the list is lost.
        ("list_insert_after", "  ghost forall i in 0..n: rank[i] = if i != r8 && rank[i] >= rank[r8] then rank[i] + 1 else rank[i]\n", ""),
        ("list_insert_after", "rank[i] >= rank[r8]", "rank[i] > rank[r8]"),
        ("list_insert_after", "  mov qword [rdi + r8*8], rax\n", ""),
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
