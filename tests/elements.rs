//! Claims about memory that is read and written in whole elements, in elements of
//! another size than a callee's, and round a ring.
use tenon::check::{check_source, Checked, Level};
use tenon::interp::{self, Rng};
use tenon::solve::Solver;
use tenon::{calls, contract};

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
fn program(n: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/programs/{n}.tn", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
fn codes(c: &Checked) -> Vec<&'static str> {
    c.reports.iter().flat_map(|r| r.problems.iter().map(|p| p.d.code)).collect()
}
fn proven(n: &str, src: &str) -> Checked {
    let c = check(src);
    assert!(c.ok && c.reports.iter().all(|r| r.level == Level::Proven), "{n}: {}", c.json);
    c
}
/// `src` with one piece of text exchanged is refused, and for a reason, not because the solver gave up.
fn refused(src: &str, from: &str, to: &str) {
    assert!(src.contains(from), "{from}");
    let c = check(&src.replacen(from, to, 1));
    let codes = codes(&c);
    println!("{from} -> {to}: {codes:?}");
    assert!(!c.ok && !codes.contains(&"E-UNKNOWN"), "{from} -> {to}: {}", c.json);
}

/// Three results in memory, each defined by the one before, and `r` by all of them.
#[test]
fn elements_that_build_on_each_other_are_fixed() {
    let all = program("three_ends");
    proven("three_ends", &all);
    // Without one of the lines, or with one that says less, the contract no longer fixes a result.
    for (line, less) in [
        ("  give o[0] < n => !(b[o[0]] >= 48 && b[o[0]] <= 57)\n", ""),
        ("  give o[1] < n => !(b[o[1]] == 32 || b[o[1]] == 9)\n", ""),
        ("  give forall k in o[1]..o[2]: b[k] >= 48 && b[k] <= 57\n", ""),
        ("  give o[2] < n => !(b[o[2]] >= 48 && b[o[2]] <= 57)\n", ""),
        ("give r == (if o[2] == n then o[2] - o[1] else 0)", "give r <= n"),
    ] {
        assert!(all.contains(line), "{line}");
        let c = check(&all.replacen(line, less, 1));
        assert_eq!(codes(&c), ["C-WEAK"], "{line}: {}", c.json);
    }
    refused(&all, "  cmp rcx, 9\n  ja @end\n", "  cmp rcx, 8\n  ja @end\n");
}
/// Every element of a short region counts, and `loose` frees only those that it names.
#[test]
fn each_element_of_a_short_region_must_be_fixed() {
    let strong = |len: u64, give: &str, loose: &str| {
        let give: String = give.split(" / ").map(|g| format!("  give {g}\n")).collect();
        let c = check(&format!("block f\n  in rdi = d: &mut [u16; {len}]\n  clobber none\n  stack 0\n{give}{loose}{{\n  ret\n}}\n"));
        c.reports[0].contract.unwrap()
    };
    // At the limit for one element at a time, and past it.
    for len in [1, 2, 16, 17] {
        let last = len - 1;
        // Two results are only looked for in regions of up to 16 elements.
        let weak = if len > 16 { "unknown" } else { "weak" };
        assert_eq!(strong(len, &format!("forall i in 0..{len}: d[i] == old d[i]"), ""), "strong", "{len}");
        assert_eq!(strong(len, &format!("d[{last}] <= 1 / forall i in 0..{last}: d[i] == old d[i]"), ""), weak, "{len}");
        assert_eq!(strong(len, &format!("d[0] <= 1 / forall i in 1..{len}: d[i] == old d[i]"), ""), weak, "{len}");
    }
    assert_eq!(strong(3, "d[0] == 7 / d[2] == d[0]", "  loose d[1..2]\n"), "strong");
    assert_eq!(strong(3, "d[0] == 7 / d[2] == d[1]", "  loose d[1..2]\n"), "weak");
    assert_eq!(strong(3, "d[0] == d[1] / d[1] == d[2] / d[2] == 7", ""), "strong");
    assert_eq!(strong(3, "d[0] == d[1] / d[1] == d[2] / d[2] == d[0]", ""), "weak");
}

#[test]
fn a_sorted_insert_is_proven_for_every_element_size() {
    let wide = program("insert_sorted");
    let c = proven("u64", &wide);
    // The array as another program would keep it.
    let b = &c.blocks[0];
    let flow = calls::flow_of(b, &[]).ok().unwrap();
    let mut rng = Rng(3);
    for len in 0..40u64 {
        let mut want: Vec<u64> = (0..len).map(|_| rng.next() % 50).collect();
        want.sort();
        let v = rng.next() % 50;
        let ints = vec![("cap".to_string(), 41), ("len".to_string(), len), ("v".to_string(), v)];
        let mut mem = interp::fill(&contract::regions(b), &ints, &mut rng, 1).unwrap();
        for (i, x) in want.iter().enumerate() {
            mem[0][8 * i..8 * i + 8].copy_from_slice(&x.to_le_bytes());
        }
        let out = interp::run(b, &flow, &interp::Input { ints, mem }).unwrap().unwrap();
        want.push(v);
        want.sort();
        let got: Vec<u64> = out.mem[0].chunks(8).take(want.len()).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        assert_eq!(got, want);
    }
    for (from, to) in [
        ("jbe @put", "jb @put"),
        ("mov qword [rdi + rax*8], r8", "mov qword [rdi + rax*8], rcx"),
        ("  mov rax, r9\n", "  sub rax, 1\n  mov qword [rdi], r8\n"),
        ("inv forall i in rax + 1..len + 1: a[i] == old a[i - 1]", "inv forall i in rax..len + 1: a[i] == old a[i - 1]"),
        ("give ok => forall i in r + 1..len + 1: a[i] == old a[i - 1]", "give ok => forall i in r + 1..len + 1: a[i] == old a[i]"),
    ] {
        refused(&wide, from, to);
    }
    let narrow = wide.replace("u64; cap", "u32; cap").replace("rcx = v: u64", "ecx = v: u32").replace("*8", "*4");
    let narrow = narrow.replace("mov r8, qword", "mov r8d, dword").replace("mov qword", "mov dword").replace("cmp r8, rcx", "cmp r8d, ecx");
    let narrow = narrow.replace("], r8\n", "], r8d\n").replace("], rcx\n", "], ecx\n");
    proven("u32", &narrow);
    refused(&narrow, "jbe @put", "jb @put");
}

#[test]
fn several_words_are_moved_and_compared_on_each_pass() {
    let copy = program("copy_words");
    proven("copy", &copy);
    refused(&copy, "mov r11, qword [rsi + rcx*8 + 24]", "mov r11, qword [rsi + rcx*8 + 16]");
    refused(&copy, "mov qword [rdi + rcx*8 + 24], r11", "mov qword [rdi + rcx*8 + 16], r11");
    let find = program("find_difference_16");
    proven("find", &find);
    refused(&find, "  add rax, 8\n", "  add rax, 7\n");
}

/// The caller sees `u64`, the callee clears bytes.
#[test]
fn promises_about_bytes_are_used_for_whole_elements() {
    let src = program("clear_rest");
    proven("clear", &src);
    // One byte of every element is left out: a caller that looked at the first byte only would not notice.
    for k in [0, 3, 7] {
        let less = src.replace("  give forall i in 0..n: d[i] == 0", &format!("  give forall i in 0..n: i % 8 != {k} => d[i] == 0"));
        let c = check(&less);
        let of = |id: &str| c.reports.iter().find(|r| r.id == id).unwrap().problems.iter().map(|p| p.d.code).collect::<Vec<_>>();
        assert_eq!(of("total"), ["E-GIVE"], "{}", c.json);
    }
    refused(&src, "sub rcx, 8", "sub rcx, 9");
}

#[test]
fn rings_are_written_and_read_in_more_than_one_form() {
    let write = program("ring_write_by_source");
    proven("write", &write);
    refused(&write, "xor eax, eax\n@keep", "mov eax, 1\n@keep");
    // Without the line about the second part, two results fit.
    refused(&write, "  give forall i in 0..n: i >= cap - t => buf[i - (cap - t)] == src[i]\n", "");
    let read = program("ring_read_queue");
    proven("read", &read);
    refused(&read, "movzx r11d, byte [rdx + r9]", "movzx r11d, byte [rdx + rax]");
}

/// A pool block is taken and given back: every link is as before.
#[test]
fn a_block_taken_and_given_back_leaves_no_trace() {
    let lib = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/programs/alloc.tn")).unwrap();
    let src = format!("{ROUND_TRIP}\n{lib}");
    proven("round trip", &src);
    refused(&src, "  mov r9, rax\n  call pool_free\n", "  mov eax, 1\n");
    refused(&src, "  give head[0] == old head[0]\n", "  give head[0] == 0\n");
}
const ROUND_TRIP: &str = "block round_trip
  in rdi = head: &mut [u64; 1]
  in rsi = link: &mut [u64; n]
  in rdx = n: u64
  in rcx = heap: &[u64; cells]
  in r8 = cells: u64
  out rax = done: u64
  clobber r9, r10, flags
  stack 8
  live heap[i]: i >> 3 < n && link[i >> 3] == MAX
  need n <= cells
  need 8 * n <= cells
  need head[0] < n
  need link[head[0]] != MAX
  give done == 1
  give head[0] == old head[0]
  give forall i in 0..n: link[i] == old link[i]
{
  call pool_alloc
  mov r9, rax
  call pool_free
  ret
}
";
