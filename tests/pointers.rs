//! `ptr REGION`: pointers that a block returns or takes back, and the allocators in `programs/alloc.tn`.
use std::path::Path;
use std::process::Command;
use tenon::calls::flow_of;
use tenon::check::{check_part, check_source, in_parallel, Checked, Level, Opts, Scope};
use tenon::contract::regions;
use tenon::interp::{self, Rng};
use tenon::native::{self, Outcome};
use tenon::solve::Solver;
use tenon::syntax::*;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/alloc.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// Header lines and body lines, separated by ` / `.
fn block(name: &str, head: &str, body: &str) -> String {
    let line = |l: &str| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") };
    let ind = |t: &str| t.split(" / ").map(line).collect::<String>();
    format!("block {name}\n{}{{\n{}}}\n", ind(head), ind(body))
}
/// Blocks to call. `find` may give null, `first` only if `n` is 0.
fn helper(n: &str) -> String {
    let (head, body) = match n {
        "find" => (
            "in rdi = d: &[u8; n] / in rsi = n: u64 / in rdx = i: u64 / out rax = p: ptr d / clobber flags / stack 0 / give i < n => p == i / give i >= n => p == MAX",
            "cmp rdx, rsi / jae @no / lea rax, [rdi + rdx] / ret / @no: / xor eax, eax / ret",
        ),
        "first" => (
            "in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = p: ptr d / clobber flags / stack 0 / give p == (if n > 0 then 0 else MAX)",
            "test rsi, rsi / je @no / mov rax, rdi / ret / @no: / xor eax, eax / ret",
        ),
        // Says more than it keeps.
        "liar" => (
            "in rdi = d: &[u8; n] / in rsi = n: u64 / out rax = p: ptr d / clobber none / stack 0 / give p < n / give p == 0",
            "mov rax, rdi / ret",
        ),
        "index" => (
            "in rdi = d: &[u8; n] / in rsi = n: u64 / in rdx = p: ptr d / out rax = r: u64 / clobber flags / stack 0 / give r == p",
            "mov rax, -1 / test rdx, rdx / je @done / mov rax, rdx / sub rax, rdi / @done: / ret",
        ),
        "words" => (
            "in rdi = d: &[u64; n] / in rsi = n: u64 / in rdx = p: ptr d / out rax = r: u64 / clobber flags / stack 0 / give r == (if p == MAX then 0 else d[p])",
            "test rdx, rdx / je @no / mov rax, qword [rdx] / ret / @no: / xor eax, eax / ret",
        ),
        _ => panic!("{n}"),
    };
    block(n, head, body)
}
fn program(head: &str, body: &str, rest: &[&str]) -> String {
    let all: Vec<String> = [block("t", head, body)].into_iter().chain(rest.iter().map(|n| helper(n))).collect();
    all.join("\n")
}

/// On this CPU, beside pages that may not be touched, against the model. Returns how many outputs were null and how many not.
fn runs_natively(blocks: &[Block], at: usize) -> (usize, usize) {
    let b = &blocks[at];
    let f = flow_of(b, blocks).ok().unwrap();
    let mut inputs = interp::small_inputs(b);
    inputs.truncate(150);
    inputs.extend(interp::generated(b, 3, 100));
    let mut kinds = (0, 0);
    for i in &inputs {
        let want = interp::run(b, &f, i).expect("ends").unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
        for end in [true, false] {
            let Outcome::Ret { before, after, mem } = native::run(b, &f.callees, i, end) else { panic!("{} crashed on {i:?}", b.name) };
            assert_eq!(mem, want.mem, "{} on {i:?}", b.name);
            for (o, (_, v)) in b.outs.iter().zip(&want.outs) {
                assert_eq!(native::output(b, &before, &after, o), Some(*v), "{} on {i:?}", b.name);
                if matches!(o.ty, Ty::Ptr(_)) {
                    *(if *v == u64::MAX { &mut kinds.0 } else { &mut kinds.1 }) += 1;
                }
            }
            for r in LISTED.into_iter().filter(|r| *r < 16 && !b.clobber.contains(r) && !b.outs.iter().any(|o| o.reg.0 == *r)) {
                assert_eq!(before.r[r as usize], after.r[r as usize], "{}: register {r} not preserved", b.name);
            }
        }
    }
    kinds
}

const D: &str = "in rdi = d: &[u8; n] / in rsi = n: u64";
const M: &str = "in rdi = d: &mut [u8; n] / in rsi = n: u64";
const W: &str = "in rdi = d: &[u64; n] / in rsi = n: u64";

#[test]
fn accepted() {
    let cases: Vec<(&str, String, &str, &[&str])> = vec![
        ("null", format!("{D} / out rax = p: ptr d / clobber flags / stack 0 / give p == MAX"), "xor eax, eax / ret", &[]),
        ("the last word", format!("{W} / out rax = p: ptr d / clobber flags / stack 0 / need n > 0 / give p == n - 1"), "lea rax, [rdi + rsi*8] / lea rax, [rax + 8] / sub rax, 16 / ret", &[]),
        ("a pointer passed on", format!("{D} / in rdx = p: ptr d / out rax = q: ptr d / clobber none / stack 0 / give q == p"), "mov rax, rdx / ret", &[]),
        ("a pointer passed on from a callee", format!("{D} / in rdx = i: u64 / out rax = q: ptr d / clobber flags / stack 8 / give q == (if i < n then i else MAX)"), "call find / ret", &["find"]),
        ("a test before the use", format!("{D} / in rdx = p: ptr d / out rax = r: u64 / clobber flags / stack 0 / give r == (if p == MAX then 256 else d[p])"), "test rdx, rdx / je @no / movzx eax, byte [rdx] / ret / @no: / mov eax, 256 / ret", &[]),
        ("no test, because the contract rules null out", format!("{D} / out rax = r: u64 / clobber flags / stack 8 / need n > 0 / give r == d[0]"), "call first / movzx eax, byte [rax] / ret", &["first"]),
        ("a pointer moved after the test", format!("{D} / in rdx = p: ptr d / out rax = r: u64 / clobber rdx, flags / stack 0 / give r == (if p < n - 1 then d[p + 1] else 0) / need n > 0").replace("give r == (if p < n - 1 then d[p + 1] else 0) / need n > 0", "need n > 0 / give r == (if p < n - 1 then d[p + 1] else 0)"), "test rdx, rdx / je @no / mov rax, rdx / sub rax, rdi / add rax, 1 / cmp rax, rsi / jae @no / add rdx, 1 / movzx eax, byte [rdx] / ret / @no: / xor eax, eax / ret", &[]),
        ("a pointer kept on the stack", format!("{D} / in rdx = p: ptr d / out rax = r: u64 / clobber flags / stack 8 / give r == (if p == MAX then 0 else 1)"), "push rdx / mov edx, 7 / pop rdx / mov eax, 1 / test rdx, rdx / jne @done / mov eax, 0 / @done: / ret", &[]),
        ("the distance of two pointers", format!("{W} / in rdx = p: ptr d / out rax = r: u64 / clobber flags / stack 0 / need p != MAX / give r == 8 * p"), "mov rax, rdx / sub rax, rdi / ret", &[]),
        ("a write through a returned pointer", format!("{M} / in rdx = i: u64 / clobber rax, flags / stack 8 / give forall k in 0..n: d[k] == (if k == i then 7 else old d[k])"), "call find / test rax, rax / je @done / mov byte [rax], 7 / @done: / ret", &["find"]),
        ("two fills in a row through a returned pointer", format!("{M} / in rdx = p: ptr d / clobber rax, rcx, rdi, flags / stack 0 / give forall k in 0..n: d[k] == (if p != MAX && k == p then 0 else old d[k])"), "test rdx, rdx / je @no / mov rdi, rdx / mov ecx, 1 / xor eax, eax / rep stosb / mov ecx, 0 / rep stosb / @no: / ret", &[]),
        ("two copies in a row from a returned pointer", format!("{M} / in rbx = e: &[u8; 8] / in rdx = p: ptr e / clobber rcx, rsi, rdi / stack 0 / need n == 4 && p < 5 / give forall k in 0..4: d[k] == e[p + k]"), "mov rsi, rdx / mov ecx, 2 / rep movsb / mov ecx, 2 / rep movsb / ret", &[]),
        ("a pointer into part of a region", "in rdi = d: &[u8; 8] / in rsi = k: u64 / in rdx = p: ptr d / out rax = r: u64 / clobber rsi, rdi, flags / stack 8 / need p >= 4 && p < 8 / give r == p - 4".into(), "add rdi, 4 / mov esi, 4 / call index / ret", &["index"]),
        ("a pointer from part of a region", "in rdi = d: &[u8; 8] / out rax = p: ptr d / clobber rsi, rdi, flags / stack 8 / give p == 3".into(), "add rdi, 3 / mov esi, 5 / call first / ret", &["first"]),
        ("bytes seen as words", "in rdi = d: &[u8; 16] / out rax = r: u64 / clobber rdx, rsi, flags / stack 8 / give r == r / loose r".replace("give r == r / loose r", "give r & 255 == d[8] / give r & 0 == 0").replace("give r & 255 == d[8] / give r & 0 == 0", "need d[8] + d[9] + d[10] + d[11] + d[12] + d[13] + d[14] + d[15] == 0 / give r == 0"), "lea rdx, [rdi + 8] / mov esi, 2 / call words / ret", &["words"]),
        ("a region that comes after its pointer", "in rdx = p: ptr d / in rdi = d: &[u8; 4] / out rax = r: u64 / clobber none / stack 0 / need p < 4 / give r == d[p]".into(), "movzx eax, byte [rdx] / ret", &[]),
        ("a pointer that a loop leaves alone", format!("{D} / in rdx = p: ptr d / out rax = r: u64 / clobber rcx, flags / stack 0 / need p < n / give r == d[p]"), "xor ecx, ecx / loop @l / inv rcx < 3 / dec 3 - rcx / movzx eax, byte [rdx] / add rcx, 1 / cmp rcx, 3 / jb @l / movzx eax, byte [rdx] / ret", &[]),
        ("the result of a call in a loop, tested on each pass", format!("{M} / in rcx = m: u64 / clobber rax, rdx, flags / stack 8 / need m > 0 && m < 50 / give forall k in 0..n: d[k] == (if k < m then 0 else old d[k])"), "xor edx, edx / loop @l / inv rdx < m / inv forall k in 0..n: d[k] == (if k < rdx then 0 else old d[k]) / dec m - rdx / call find / test rax, rax / je @skip / mov byte [rax], 0 / @skip: / add rdx, 1 / cmp rdx, rcx / jb @l / ret", &["find"]),
    ];
    let done = in_parallel(cases.len(), |i| {
        let (why, head, body, rest) = &cases[i];
        let c = check(&program(head, body, rest));
        if !c.ok {
            return Some(format!("{why}: {}", c.json));
        }
        for k in 0..c.blocks.len() {
            runs_natively(&c.blocks, k);
        }
        None
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn rejected() {
    let r = "clobber rax, flags / stack 0 / give 0 == 0";
    let c = "clobber rax, rdx, flags / stack 8 / give 0 == 0";
    let p = format!("{D} / out rax = p: ptr d");
    let two = "in rdi = d: &[u8; n] / in rsi = n: u64 / in rbx = e: &[u8; n]";
    let cases: Vec<(&str, String, &str, &[&str], &str)> = vec![
        // null
        ("used without a test", format!("{D} / in rdx = i: u64 / {c}").replace("rdx, flags", "flags"), "call find / movzx eax, byte [rax] / ret", &["find"], "E-NULL"),
        ("the test the wrong way round", format!("{D} / in rdx = i: u64 / {c}").replace("rdx, flags", "flags"), "call find / test rax, rax / jne @no / movzx eax, byte [rax] / @no: / ret", &["find"], "E-NULL"),
        ("null moved before the test", format!("{D} / in rdx = p: ptr d / clobber rdx, flags / stack 0 / give 0 == 0"), "add rdx, 1 / ret", &[], "E-NULL"),
        ("null moved by lea", format!("{D} / in rdx = p: ptr d / {r}").replace(", flags", ""), "lea rax, [rdx + 1] / ret", &[], "E-NULL"),
        ("distance from null", format!("{D} / in rdx = p: ptr d / clobber rdx, flags / stack 0 / give 0 == 0"), "sub rdx, rdi / ret", &[], "E-NULL"),
        ("distance to null", format!("{D} / in rdx = p: ptr d / clobber rax, flags / stack 0 / give 0 == 0"), "mov rax, rdi / sub rax, rdx / ret", &[], "E-NULL"),
        ("null handed over as a region", format!("{D} / in rdx = i: u64 / clobber rax, rdi, flags / stack 8 / give 0 == 0"), "call find / mov rdi, rax / xor esi, esi / call first / ret".replace("xor esi, esi / ", "").leak(), &["find", "first"], "E-NULL"),
        ("a test of another copy that has changed since", format!("{D} / in rdx = i: u64 / clobber rax, rcx, rdx, flags / stack 8 / need i < 9 / give 0 == 0"), "call find / mov rcx, rax / add rdx, 1 / call find / test rax, rax / je @no / movzx eax, byte [rcx + 100] / @no: / ret", &["find"], "E-BOUNDS"),
        ("a loop forgets that it was tested", format!("{D} / in rdx = i: u64 / clobber rax, rcx, flags / stack 8 / give 0 == 0"), "call find / test rax, rax / je @no / xor ecx, ecx / loop @l / inv rcx < 2 / dec 2 - rcx / movzx r8d, byte [rax] / call find / add rcx, 1 / cmp rcx, 2 / jb @l / @no: / ret".replace("movzx r8d, byte [rax]", "cmp byte [rax], 0").leak(), &["find"], "E-NULL"),
        // where it leads
        ("one element past the region", format!("{p} / clobber none / stack 0 / give 0 == 0"), "lea rax, [rdi + rsi] / ret", &[], "E-OUT"),
        ("the start of an empty region", format!("{p} / clobber none / stack 0 / give 0 == 0"), "mov rax, rdi / ret", &[], "E-OUT"),
        ("before the region", format!("{p} / clobber flags / stack 0 / need n > 0 / give 0 == 0"), "mov rax, rdi / sub rax, 1 / ret", &[], "E-OUT"),
        ("the middle of an element", format!("{W} / out rax = p: ptr d / clobber none / stack 0 / need n > 1 / give 0 == 0"), "lea rax, [rdi + 4] / ret", &[], "E-OUT"),
        ("a number other than 0", format!("{p} / clobber none / stack 0 / give 0 == 0"), "mov eax, 1 / ret", &[], "E-OUT"),
        // No run can show these two: the inputs would be too long.
        ("a number that is 0 for short inputs", format!("{p} / clobber flags / stack 0 / give 0 == 0"), "mov rax, rsi / shr rax, 40 / ret", &[], "E-OUT"),
        ("another pointer, but only in long regions", format!("{D} / in rdx = p: ptr d / in rcx = q: ptr d / clobber none / stack 0 / need p == q || p > 0x10000000 / give 0 == 0"), "mov rdx, rcx / ret", &[], "E-CLOBBER"),
        ("an input number as a pointer", format!("{p} / clobber none / stack 0 / give 0 == 0"), "mov rax, rsi / ret", &[], "E-OUT"),
        ("a position read from memory", "in rdi = d: &[u64; n] / in rsi = n: u64 / out rax = p: ptr d / clobber none / stack 0 / need n > 0 / need d[0] < n / give p == d[0]".into(), "mov rax, qword [rdi] / lea rax, [rdi + rax*8] / ret", &[], "E-OUT"),
        ("another region", format!("{two} / out rax = p: ptr d / clobber none / stack 0 / need n > 0 / give 0 == 0"), "mov rax, rbx / ret", &[], "E-PTR"),
        ("junk", format!("{p} / clobber none / stack 0 / give 0 == 0"), "ret", &[], "E-OUT"),
        ("a pointer and null joined at a label", format!("{p} / clobber flags / stack 0 / give 0 == 0"), "xor eax, eax / test rsi, rsi / je @no / mov rax, rdi / @no: / ret", &[], "E-OUT"),
        ("a pointer that no header mentions", format!("{D} / in rdx = p: ptr d / out rax = r: u64 / clobber none / stack 0 / give 0 == 0"), "mov rax, rdx / ret", &[], "E-PTR"),
        ("past the end through a returned pointer", format!("{D} / in rdx = i: u64 / {c}").replace("rdx, flags", "flags"), "call find / test rax, rax / je @no / movzx eax, byte [rax + 1] / @no: / ret", &["find"], "E-BOUNDS"),
        ("a write into a read-only region", format!("{D} / in rdx = i: u64 / {c}").replace("rdx, flags", "flags"), "call find / test rax, rax / je @no / mov byte [rax], 1 / @no: / ret", &["find"], "E-WRITE"),
        // arguments
        ("a pointer into another region", format!("{two} / clobber rax, rdx, flags / stack 8 / give 0 == 0"), "mov rdx, rbx / call index / ret", &["index"], "E-PTR"),
        ("a number as an argument", format!("{D} / in rdx = x: u64 / clobber rax, flags / stack 8 / give 0 == 0"), "call index / ret", &["index"], "E-PTR"),
        ("a pointer before the part handed over", "in rdi = d: &[u8; 8] / clobber rax, rdx, rsi, rdi, flags / stack 8 / give 0 == 0".into(), "mov rdx, rdi / add rdi, 4 / mov esi, 4 / call index / ret", &["index"], "E-CALL"),
        ("a pointer behind the part handed over", "in rdi = d: &[u8; 8] / clobber rax, rdx, rsi, flags / stack 8 / give 0 == 0".into(), "lea rdx, [rdi + 4] / mov esi, 4 / call index / ret", &["index"], "E-CALL"),
        ("a pointer between two words", "in rdi = d: &[u8; 16] / clobber rax, rdx, rsi, flags / stack 8 / give 0 == 0".into(), "lea rdx, [rdi + 4] / mov esi, 2 / call words / ret", &["words"], "E-CALL"),
        // a pointer is no number
        ("compared with 0", format!("{D} / in rdx = p: ptr d / clobber flags / stack 0 / give 0 == 0"), "cmp rdx, 0 / ret", &[], "E-PTR"),
        ("half of it tested", format!("{D} / in rdx = p: ptr d / clobber flags / stack 0 / give 0 == 0"), "test edx, edx / ret", &[], "E-PTR"),
        ("a region's start tested", format!("{D} / clobber flags / stack 0 / give 0 == 0"), "test rdi, rdi / ret", &[], "E-PTR"),
        ("stored", format!("{M} / in rdx = p: ptr d / clobber none / stack 0 / need n >= 8 / give 0 == 0"), "mov qword [rdi], rdx / ret", &[], "E-PTR"),
        ("tested after a fill has moved it", format!("{M} / in rcx = m: u64 / in rdx = p: ptr d / clobber rax, rcx, rdi, flags / stack 0 / need m == 0 && p < n / give 0 == 0"), "mov rdi, rdx / xor eax, eax / rep stosb / test rdi, rdi / ret", &[], "E-PTR"),
        ("tested after a copy has moved it", format!("{M} / in rbx = e: &[u8; 8] / in rdx = p: ptr e / clobber rcx, rsi, rdi, flags / stack 0 / need n >= 8 && p < 4 / give 0 == 0"), "mov rsi, rdx / mov ecx, 4 / rep movsb / test rsi, rsi / ret", &[], "E-PTR"),
        ("the sign of an address", format!("{D} / in rdx = p: ptr d / clobber flags / stack 0 / give 0 == 0"), "test rdx, rdx / jl @a / @a: / ret", &[], "E-FLAG"),
        ("the distance of two regions", format!("{two} / clobber rbx, flags / stack 0 / give 0 == 0"), "sub rbx, rdi / ret", &[], "E-PTR"),
        ("changed and put back", format!("{D} / in rdx = p: ptr d / clobber flags / stack 0 / need p != MAX / give 0 == 0"), "add rdx, 1 / sub rdx, 1 / ret", &[], "E-CLOBBER"),
        // headers
        ("no such region", format!("{D} / out rax = p: ptr e / clobber none / stack 0 / give 0 == 0"), "ret", &[], "E-PARSE"),
        ("into a number", format!("{D} / out rax = p: ptr n / clobber none / stack 0 / give 0 == 0"), "ret", &[], "E-PARSE"),
        ("a narrow register", format!("{D} / out eax = p: ptr d / clobber none / stack 0 / give 0 == 0"), "ret", &[], "E-PARSE"),
        ("a secret address", format!("{D} / in rdx = p: ptr d / clobber none / stack 0 / give 0 == 0 / secret p"), "ret", &[], "E-PARSE"),
        ("a region returned", format!("{D} / out rax = p: &[u8; n] / clobber none / stack 0 / give 0 == 0"), "mov rax, rdi / ret", &[], "E-PTR"),
        // contracts
        ("which element it is left open", format!("{p} / clobber flags / stack 0 / need n > 1 / give p < n"), "mov rax, rdi / ret", &[], "C-WEAK"),
        ("an element that null does not have", format!("{p} / clobber flags / stack 0 / give d[p] == 0"), "xor eax, eax / ret", &[], "C-UNDEF"),
        ("the wrong element", format!("{p} / clobber none / stack 0 / need n > 1 / give p == 1"), "mov rax, rdi / ret", &[], "E-GIVE"),
    ];
    let done = in_parallel(cases.len(), |i| {
        let (why, head, body, rest, code) = &cases[i];
        let c = check(&program(head, body, rest));
        let j = c.json.to_string();
        let has = c.reports.first().is_some_and(|r| r.problems.iter().any(|p| p.d.code == *code)) || (c.reports.is_empty() && j.contains(code));
        let level = c.reports.first().map_or(Level::None, |r| r.level);
        let safe_code = ["E-GIVE", "C-WEAK", "C-UNDEF"].contains(code);
        let bad = !has || j.contains("E-INTERNAL") || c.ok || (!safe_code && level != Level::None);
        bad.then(|| format!("{why}: wanted {code}, got {j}"))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// A caller that trusts a false promise about null is no better than the callee.
#[test]
fn a_false_promise_holds_the_caller_back() {
    let c = check(&program(&format!("{D} / out rax = r: u64 / clobber none / stack 8 / give 0 == 0"), "call liar / movzx eax, byte [rax] / ret", &["liar"]));
    assert!(c.reports.iter().all(|r| r.level == Level::None), "{}", c.json);
}

/// Takes two pieces from an arena and writes into both. That the first keeps its content
/// follows from the contract of `arena_alloc` alone.
const TWO: &str = "block two
  in rdi = used: &mut [u64; 1]
  in rsi = heap: &mut [u8; cap]
  in rdx = cap: u64
  out rax = r: u64
  clobber rcx, r8, r9, r10, flags
  stack 8
  live heap[i]: i < used[0]
  need cap >= 100
  need used[0] == 0
  give r == 7
  give used[0] == 26
  give heap[9] == 7
  give heap[25] == 9
  give forall i in 0..cap: i != 9 && i != 25 => heap[i] == old heap[i]
{
  mov ecx, 10
  call arena_alloc
  test rax, rax
  je @no
  mov r10, rax
  mov byte [r10 + 9], 7
  call arena_alloc
  test rax, rax
  je @no
  mov byte [rax + 9], 9
  movzx eax, byte [r10 + 9]
  ret
@no:
  mov eax, 7
  ret
}
";
/// Takes a block, gives it back twice and takes one again.
const AGAIN: &str = "block again
  in rdi = head: &mut [u64; 1]
  in rsi = link: &mut [u64; n]
  in rdx = n: u64
  in rcx = heap: &mut [u64; cells]
  in r8 = cells: u64
  out rax = second: u64
  out r11 = same: ptr heap
  clobber r9, r10, flags
  stack 8
  live heap[i]: i >> 3 < n && link[i >> 3] == MAX
  need n <= cells
  need 8 * n <= cells
  need n > 0
  need head[0] == 0
  need link[0] == 1
  give second == 0
  give same == 0
  give head[0] == 1
  give link[0] == MAX
  give forall i in 1..n: link[i] == old link[i]
  give heap[0] == 5
  give forall i in 1..cells: heap[i] == old heap[i]
{
  call pool_alloc
  test rax, rax
  je @no
  mov r11, rax
  mov qword [r11], 5
  mov r9, r11
  call pool_free
  mov r9, r11
  call pool_free
  push rax
  call pool_alloc
  mov r11, rax
  pop rax
  ret
@no:
  xor r11d, r11d
  mov eax, 2
  ret
}
";

#[test]
fn allocators_are_proven_and_used() {
    let lib = std::fs::read_to_string(FILE).unwrap();
    let c = check(&lib);
    assert!(c.ok, "{}", c.json);
    for k in 0..c.blocks.len() {
        let (null, not) = runs_natively(&c.blocks, k);
        if c.blocks[k].name.ends_with("_alloc") {
            assert!(null >= 10 && not >= 10, "{}: {null} null, {not} not", c.blocks[k].name);
        }
    }
    let again = AGAIN.replace("stack 8", "stack 16");
    let c = check(&format!("{TWO}\n{again}\n{lib}"));
    assert!(c.ok, "{}", c.json);
    runs_natively(&c.blocks, 0);
    runs_natively(&c.blocks, 1);
    // Memory is used after it was given back, or by a block that does not know when it may.
    for (whose, from, to) in [
        (TWO, "  live heap[i]: i < used[0]\n", ""),
        (TWO, "live heap[i]: i < used[0]", "live heap[i]: i <= used[0]"),
        (TWO, "  movzx eax, byte [r10 + 9]\n", "  mov qword [rdi], 0\n  movzx eax, byte [r10 + 9]\n"),
        (TWO, "mov byte [r10 + 9], 7", "mov byte [rsi + 50], 7"),
        (&again, "  live heap[i]: i >> 3 < n && link[i >> 3] == MAX\n", ""),
        (&again, "  mov r9, r11\n  call pool_free\n  push", "  mov qword [r11], 5\n  mov r9, r11\n  call pool_free\n  push"),
        (&again, "  push rax\n", "  mov r9, qword [r11]\n  push rax\n"),
    ] {
        assert_eq!(whose.matches(from).count(), 1, "{from}");
        let c = check(&format!("{}\n{lib}", whose.replace(from, to)));
        let found: Vec<&str> = c.reports[0].problems.iter().map(|p| p.d.code).collect();
        assert!(c.reports[0].level == Level::Safe && found.contains(&"E-LIVE"), "{from}: {}", c.json);
    }
    // The second piece is where it is because the first one is taken.
    for (from, to) in [("  je @no\n  mov byte [rax + 9], 9", "  mov byte [rax + 9], 9"), ("[r10 + 9], 7", "[r10 + 30], 7"), ("  need used[0] == 0\n", "")] {
        assert_eq!(TWO.matches(from).count(), 1);
        let c = check(&format!("{}\n{lib}", TWO.replace(from, to)));
        assert!(!c.ok && !c.reports[0].problems.is_empty() && !c.json.to_string().contains("E-INTERNAL"), "{from}: {}", c.json);
    }
}

#[test]
fn broken_allocators_are_refused() {
    let lib = std::fs::read_to_string(FILE).unwrap();
    let cases = [
        ("arena_alloc", "  mov qword [rdi], r8\n", "", "E-GIVE"),                  // hands out the same bytes again
        ("arena_alloc", "  ja @full\n  lea", "  lea", "E-OUT"),                     // more than there is
        ("arena_alloc", "  test rcx, rcx\n  je @full\n", "", "E-OUT"),              // no bytes, at the very end
        ("arena_alloc", "  and r8, -16\n", "", "E-GIVE"),                           // not aligned
        ("arena_alloc", "  cmp r8, rdx\n  ja @full\n", "", "E-GIVE"),               // trusts what memory says
        ("arena_alloc", "lea rax, [rsi + r8]", "lea rax, [rsi + rcx]", "E-OUT"),
        ("pool_alloc", "  jae @full\n", "", "E-BOUNDS"),
        ("pool_alloc", "  jae @full\n", "  ja @full\n", "E-BOUNDS"),
        ("pool_alloc", "  cmp r10, -1\n  je @full\n", "", "E-GIVE"),                // a block that is in use
        ("pool_alloc", "  mov qword [rsi + r9*8], -1\n", "", "E-GIVE"),
        ("pool_alloc", "shl r9, 6", "shl r9, 7", "E-OUT"),
        ("pool_alloc", "shl r9, 6", "shl r9, 5", "E-GIVE"),                         // blocks that overlap
        ("pool_free", "  test r9, r9\n  je @no\n", "", "E-NULL"),
        ("pool_free", "  jne @no\n  mov r10", "  mov r10", "E-GIVE"),               // frees twice
        ("pool_free", "  test r9, 63\n  jne @no\n", "", "E-GIVE"),                  // a pointer inside a block
        ("pool_free", "  jae @no\n", "", "E-BOUNDS"),
    ];
    let done = in_parallel(cases.len(), |i| {
        let (name, from, to, code) = cases[i];
        let b = lib.split("\n\n").find(|b| b.starts_with(&format!("block {name}\n"))).unwrap().trim_end().to_owned() + "\n";
        assert_eq!(b.matches(from).count(), 1, "{name}: {from}");
        let c = check(&b.replace(from, to));
        let found: Vec<&str> = c.reports[0].problems.iter().map(|p| p.d.code).collect();
        (c.ok || !found.contains(&code) || found.contains(&"E-INTERNAL")).then(|| format!("{name} {from:?}: wanted {code}, got {}", c.json))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Break the allocators and their users at random. Whatever is still called safe must run
/// without fault on this CPU, and return what the model says.
#[test]
fn accepted_mutants_never_misbehave() {
    let lib = std::fs::read_to_string(FILE).unwrap();
    let again = AGAIN.replace("stack 8", "stack 16");
    let all: Vec<String> = [TWO, &again].iter().map(|t| t.trim_end().to_string()).chain(lib.trim_end().split("\n\n").filter(|b| !b.contains("loop")).map(String::from)).collect();
    let swaps = [
        ("jae ", "ja "), ("ja ", "jae "), ("je ", "jne "), ("jne ", "je "), ("+ 9", "+ 10"), (", 6", ", 7"), (", -1", ", 1"), ("*8", ""), ("r9", "r10"), ("r10", "r9"),
        ("rsi", "rcx"), ("rcx", "rsi"), ("rax", "r11"), ("add", "sub"), ("lea rax", "mov r9, rax\n  lea rax"), ("test", "cmp"), ("xor eax, eax", "mov rax, rsi"), ("sub r9, rcx", "sub r9, 8"),
    ];
    let done = in_parallel(8, |job| {
        let (mut safe, mut refused) = (0, 0);
        let mut r = Rng(91 + job as u64);
        let k = job % all.len();
        for _ in 0..25 {
            let mut lines: Vec<String> = all[k].lines().map(String::from).collect();
            let start = lines.iter().position(|l| l == "{").unwrap() + 1;
            for _ in 0..1 + r.next() % 2 {
                let i = start + r.next() as usize % (lines.len() - start - 1);
                if r.next() % 4 == 0 {
                    lines.remove(i);
                } else {
                    let fits: Vec<&(&str, &str)> = swaps.iter().filter(|s| lines[i].contains(s.0)).collect();
                    if !fits.is_empty() {
                        let s = fits[r.next() as usize % fits.len()];
                        lines[i] = lines[i].replacen(s.0, s.1, 1);
                    }
                }
            }
            let text = lines.join("\n") + "\n";
            // The callees stay whole.
            let src = if k < 2 { format!("{text}\n{lib}") } else { text };
            let Ok(blocks) = parse(&src) else { continue };
            if print(&blocks) != src {
                continue;
            }
            let scope = Scope { only: Some(&[&blocks[0].name]), ..Default::default() };
            let c = check_part(&src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
            assert!(!c.json.to_string().contains("E-INTERNAL"), "{src}\n{}", c.json);
            if c.reports[0].level == Level::None {
                refused += 1;
                continue;
            }
            safe += 1;
            let b = &blocks[0];
            let f = flow_of(b, &blocks).ok().unwrap();
            for i in interp::small_inputs(b).iter().step_by(5).chain(&interp::generated(b, 5, 20)) {
                for end in [true, false] {
                    let Outcome::Ret { before, after, .. } = native::run(b, &f.callees, i, end) else { panic!("crashed: {src}\non {i:?}") };
                    for o in b.outs.iter().filter(|o| matches!(o.ty, Ty::Ptr(_))) {
                        let v = native::output(b, &before, &after, o).unwrap_or(u64::MAX - 1);
                        let mut vals = i.ints.clone();
                        vals.push((o.name.clone(), v));
                        assert!(tenon::contract::pointers_fit(b, &regions(b), &vals), "{} = {v}: {src}\non {i:?}", o.name);
                    }
                }
            }
        }
        (safe, refused)
    });
    let (safe, refused) = done.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    println!("{safe} still safe, {refused} refused");
    assert!(safe >= 20 && refused >= 40, "{safe} still safe, {refused} refused");
}

/// `build` proves the allocators with both solvers, and a C program uses them.
#[test]
fn c_calls_the_allocators() {
    let d = std::env::temp_dir().join(format!("tenon-alloc-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("alloc")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/alloc.c");
    let exe = d.join("main");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("alloc.s")).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}
