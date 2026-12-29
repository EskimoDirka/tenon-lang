//! The allocator for blocks of any size in `programs/heap.tn`.
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use tenon::check::{check_source, in_parallel, Checked, Level};
use tenon::solve::Solver;

/// One test at a time: `build` gives Bitwuzla 30 s for a question, and the others use every core.
static ALONE: Mutex<()> = Mutex::new(());
const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/heap.tn");

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}

/// Takes two pieces, gives the first back, and takes its place again with a smaller one.
const REUSE: &str = "block reuse
  in rdi = map: &mut [u8; 8]
  in rdx = heap: &mut [u8; 128]
  out rax = r: u64
  clobber rcx, rbx, rsi, r8, r9, r10, r11, xmm0, xmm1, flags
  stack 16
  live heap[i]: i >> 4 < 8 && map[i >> 4] != 0
  need map[0] == 0
  need map[1] == 0
  need map[2] == 0
  need map[3] == 0
  need map[4] == 0
  need map[5] == 0
  need map[6] == 0
  need map[7] == 0
  give r == 7
  give map[0] == 1
  give map[1] == 0 && map[2] == 0
  give map[3] == 1 && map[4] == 2
  give forall j in 5..8: map[j] == 0
  give heap[0] == 5
  give heap[1] == 9
  give heap[52] == 7
  give forall i in 0..128: i != 0 && i != 1 && i != 52 => heap[i] == old heap[i]
{
  mov esi, 8
  mov ecx, 128
  mov r8, 40
  call heap_alloc
  test rax, rax
  je @no
  mov rbx, rax
  mov byte [rbx + 1], 9
  mov r8, 20
  call heap_alloc
  test rax, rax
  je @no
  mov r11, rax
  mov byte [r11 + 4], 7
  mov r8, rbx
  call heap_free
  mov r8, 3
  call heap_alloc
  test rax, rax
  je @no
  mov byte [rax], 5
  movzx eax, byte [r11 + 4]
  ret
@no:
  xor eax, eax
  ret
}
";

/// Takes memory for a while and leaves the map as it was.
const SCRATCH: &str = "block scratch
  in rdi = map: &mut [u8; m]
  in rsi = m: u64
  in rdx = heap: &mut [u8; cap]
  in rcx = cap: u64
  in r8 = n: u64
  out rax = r: u64
  clobber r8, r9, r10, xmm0, xmm1, flags
  stack 16
  live heap[i]: i >> 4 < m && map[i >> 4] != 0
  need m <= cap >> 4
  need n > 9
  need m > 0 => map[0] != 2
  need forall j in 1..m: map[j] == 2 => map[j - 1] != 0
  give r == 0 || r == 7
  give forall j in 0..m: map[j] == old map[j]
  give forall i in 0..cap: i >> 4 < m && old map[i >> 4] != 0 => heap[i] == old heap[i]
  loose r
  loose heap
{
  call heap_alloc
  test rax, rax
  je @no
  mov byte [rax + 9], 7
  mov r8, rax
  call heap_free
  mov eax, 7
  ret
@no:
  xor eax, eax
  ret
}
";

#[test]
fn the_allocator_is_proven_and_used() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let lib = std::fs::read_to_string(FILE).unwrap();
    let c = check(&format!("{REUSE}\n{SCRATCH}\n{lib}"));
    let left: Vec<(&str, usize)> = c.reports.iter().flat_map(|r| r.problems.iter().map(|p| (p.d.code, p.d.line))).collect();
    // Only that nobody has approved the `loose` lines here.
    assert!(left.iter().all(|p| p.0 == "E-APPROVAL") && left.len() == 1, "{}", c.json);
    assert!(c.reports.iter().filter(|r| r.id != "scratch").all(|r| r.level == Level::Proven), "{}", c.json);
    // (whose, from, to, what must be reported in it)
    let cases = [
        // Used after it was given back.
        (REUSE, "  mov r8, 3\n", "  mov byte [rbx], 3\n  mov r8, 3\n", "E-LIVE"),
        // Beyond the end of the piece.
        (SCRATCH, "[rax + 9]", "[rax + 16]", "E-BOUNDS"),
        // Without asking whether there was room.
        (SCRATCH, "  je @no\n", "  jne @no\n", "E-NULL"),
        // The first piece is still there, so the second is somewhere else.
        (REUSE, "  mov r8, rbx\n  call heap_free\n", "", "E-GIVE"),
        (REUSE, "  live heap[i]: i >> 4 < 8 && map[i >> 4] != 0\n", "", "E-LIVE"),
    ];
    let done = in_parallel(cases.len(), |i| {
        let (whose, from, to, code) = cases[i];
        assert_eq!(whose.matches(from).count(), 1, "{from}");
        let c = check(&format!("{}\n{lib}", whose.replace(from, to)));
        (!c.reports[0].problems.iter().any(|p| p.d.code == code)).then(|| format!("{from} -> {to}: {}", c.json))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each breaks a rule that a caller relies on.
#[test]
fn broken_versions_are_refused() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let lib = std::fs::read_to_string(FILE).unwrap();
    let cases = [
        ("heap_alloc", "  sub r8, 1\n  shr", "  shr"),              // one unit too many for 16 bytes
        ("heap_alloc", "  adc r8, 0\n", ""),                         // 0 bytes
        ("heap_alloc", "  mov r9, r8\n  add rax, 1\n  call", "  add rax, 1\n  call"), // a hole counts as larger than it is
        ("heap_alloc", "  jne @taken\n", "  jne @none\n"),           // gives up at the first taken unit
        ("heap_alloc", "  shl rax, 4\n", "  shl rax, 5\n"),          // the wrong place
        ("map_next", "  add rax, 16\n", "  add rax, 17\n"),          // skips a unit
        ("map_next", "  add rax, r10\n", ""),                        // not at the hole
        ("map_mark", "  mov byte [rdi + rax], 1\n", ""),             // a piece without a start
        ("heap_free", "  test r8, 15\n  jne @done\n", ""),           // the middle of a unit
        ("heap_free", "  cmp byte [rdi + r8], 1\n  jne @done\n", ""), // the middle of a piece, or twice
        ("heap_free", "  je @clear\n", ""),                          // only the first unit
    ];
    let done = in_parallel(cases.len(), |i| {
        let (id, from, to) = cases[i];
        let at = lib.find(&format!("block {id}\n")).unwrap();
        let end = lib[at..].find("\n}\n").unwrap() + at;
        assert_eq!(lib[at..end].matches(from).count(), 1, "{id}: {from}");
        // What it calls comes after it in the file. The other blocks stand for themselves.
        let rest = if id == "heap_alloc" { &lib[end..lib.find("block heap_free").unwrap()] } else { "\n}\n" };
        let c = check(&format!("{}{}", lib[at..end].replace(from, to), rest.trim_end_matches('\n').to_owned() + "\n"));
        let r = c.reports.iter().find(|r| r.id == id).unwrap();
        (r.level == Level::Proven || c.ok).then(|| format!("{id}: {from}"))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn c_calls_the_allocator() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let d = std::env::temp_dir().join(format!("tenon-heap-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let run = |c: &mut Command| {
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        o.stdout
    };
    run(Command::new(env!("CARGO_BIN_EXE_tenon")).args(["build", FILE]).arg(d.join("heap")));
    let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/heap.c");
    let exe = d.join("main");
    for extra in [&[][..], &["-DTENON_CHECK"]] {
        run(Command::new("cc").args(["-Wall", "-Wextra", "-Werror", "-O2", "-I"]).arg(&d).arg("-o").arg(&exe).arg(&main).arg(d.join("heap.s")).args(extra));
        assert_eq!(run(&mut Command::new(&exe)), b"all right\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}
