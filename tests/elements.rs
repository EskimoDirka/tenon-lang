//! Claims about memory that is read and written in whole elements, in elements of
//! another size than a callee's, and round a ring.
use tenon::check::{check_source, Checked, Level};
use tenon::interp::{self, Rng};
use tenon::contract::Formula;
use tenon::solve::Solver;
use tenon::symex::Fact;
use tenon::term::{self, b64, var};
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

/// Elements that build on the ones before them, in a region of any length: by induction, first element first.
#[test]
fn a_list_of_any_length_must_be_fixed() {
    let says = |head: &str, give: &str, loose: &str| {
        let give: String = give.split(" / ").map(|g| format!("  give {g}\n")).collect();
        let c = check(&format!("block f\n  in rdi = d: &mut [u16; n]\n  in rsi = n: u64\n{head}  clobber none\n  stack 0\n{give}{loose}{{\n  ret\n}}\n"));
        c.reports[0].contract.unwrap()
    };
    let b = "  in rdx = b: &[u8; n]\n";
    let count = "  in rdx = b: &[u8; n]\n  out rcx = c: u64\n";
    let first = "n > 0 => d[0] == 7";
    for (head, give, loose) in [
        ("", "n > 0 => d[0] == 7 / forall i in 1..n: d[i] == d[i - 1] ^ (d[i - 1] >> 3)", ""),
        ("", "n > 0 => d[0] == 7 / forall i in 0..n: i + 1 < n => d[i + 1] == d[i] ^ (d[i] >> 3)", ""),
        ("", "forall i in 0..n: i < 2 => d[i] == i / forall i in 2..n: d[i] == d[i - 1] ^ d[i - 2]", ""),
        // A copy from a place further back, as a decoder makes it.
        (b, "forall i in 0..n: d[i] == (if b[i] > 0 && b[i] <= i then d[i - b[i]] else b[i])", ""),
        // A list whose length is a result: each entry says where the next one is.
        (count, "c <= n / c > 0 => d[0] == b[0] / forall i in 1..c: d[i - 1] < n && d[i] == d[i - 1] + b[d[i - 1]] / c > 0 && c < n => d[c - 1] >= n / n > 0 => c > 0 / forall i in c..n: d[i] == old d[i]", ""),
        ("", "n > 0 => d[0] == 7 / n > 1 => d[n - 1] <= 9 / forall i in 1..n: i + 1 < n => d[i] == d[i - 1]", "  loose d[1..n]\n"),
    ] {
        assert_eq!(says(head, give, loose), "strong", "{give}");
    }
    for (head, give, loose) in [
        // No first element, or a gap after it.
        ("", "forall i in 1..n: d[i] == d[i - 1]", ""),
        ("", "n > 0 => d[0] == 7 / forall i in 2..n: d[i] == d[i - 1]", ""),
        ("", "n > 0 => d[0] == 7 / forall i in 1..n: d[i] <= d[i - 1]", ""),
        // Elements that build on themselves or on each other.
        ("", "forall i in 0..n: d[i] == d[i]", ""),
        ("", "forall i in 0..n: d[i] == d[n - 1 - i]", ""),
        ("", "forall i in 0..n: i + 1 < n => d[i] == d[i + 1]", ""),
        (b, "forall i in 0..n: d[i] == (if b[i] <= i then d[i - b[i]] else b[i])", ""),
        // The length is free, so the entries after it are.
        (count, "c <= n / c > 0 => d[0] == b[0] / forall i in 1..c: d[i - 1] < n && d[i] == d[i - 1] + b[d[i - 1]] / forall i in c..n: d[i] == old d[i]", ""),
        // The same, further on than the search for two results looks.
        ("", "n > 0 => d[0] == 7 / forall i in 1..n: i != 6 => d[i] == d[i - 1]", ""),
        // The elements are fixed, the other result is not, for a length that the search for two results does not try.
        (count, "n > 0 => d[0] == 7 / forall i in 1..n: d[i] == d[i - 1] / n != 5 => c == 0", ""),
        // What is free cannot fix another element.
        ("", "n > 0 => d[0] == 7 / forall i in 1..n: i != 1 => d[i] == d[i - 1]", "  loose d[1..(if n > 1 then 2 else 1)]\n"),
    ] {
        assert_ne!(says(head, give, loose), "strong", "{give}");
    }
    assert_eq!(says("", first, ""), "weak");
    // True, but only by going from the last element to the first.
    assert_eq!(says("", "n > 0 => d[n - 1] == 7 / forall i in 0..n: i + 1 < n => d[i] == d[i + 1]", ""), "unknown");
}

/// A rule that reaches past the fourth element is tried at every place of a short region, so its two results are shown.
#[test]
fn two_results_are_shown_for_any_short_region() {
    let shown = |head: &str, give: &str| {
        let c = check(&format!("block t\n  in rdi = d: &mut [{head}]\n  clobber none\n  stack 0\n  {}\n{{\n  ret\n}}\n", give.replace(" / ", "\n  ")));
        let p = c.reports[0].problems.iter().find(|p| p.d.code == "C-WEAK").unwrap_or_else(|| panic!("{}", c.json));
        assert_eq!(c.reports[0].contract, Some("weak"), "{}", c.json);
        assert!(p.d.msg.contains("allows two different results"), "{}", c.json);
        c.json.to_string()
    };
    let j = shown("u8; 16", "give forall i in 0..14: d[i] == d[i + 1] / give d[15] == 0 / loose d[6..8]");
    assert!(j.contains(r#""results":[{"d":"01010101010101010101010101010100"},{"d":"00000000000000000000000000000000"}]"#), "{j}");
    shown("u8; 16", "give forall i in 0..16: d[i] <= 1 / give forall i in 0..15: d[i] == d[i + 1]");
    shown("u64; 7", "give forall i in 0..6: d[i] == d[i + 1]");
    // Fixed after all: no two results may be claimed.
    let c = check("block t\n  in rdi = d: &mut [u8; 16]\n  clobber none\n  stack 0\n  give forall i in 0..15: d[i] == d[i + 1]\n  give d[15] == 0\n{\n  ret\n}\n");
    assert!(!c.json.to_string().contains("allows two different results"), "{}", c.json);
}

/// What a call says about a stretch of any length is followed through a sequence, by induction.
#[test]
fn a_state_is_followed_over_a_stretch() {
    let skip = "block skip\n  in rdi = b: &[u8; n]\n  in rsi = n: u64\n  in rdx = i: u64\n  out rax = e: u64\n  clobber flags\n  stack 0\n  need i <= n\n  give i <= e && e <= n\n  give forall k in i..e: b[k] == 32\n  give e < n => b[e] != 32\n{\n  mov rax, rdx\nloop @next\n  inv i <= rax && rax <= n\n  inv forall k in i..rax: b[k] == 32\n  dec n - rax\n  cmp rax, rsi\n  jae @done\n  cmp byte [rdi + rax], 32\n  jne @done\n  add rax, 1\n  jmp @next\n@done:\n  ret\n}\n";
    let level = |first: &str, step: &str, give: &str| {
        let src = format!("{skip}\nblock t\n  in rdi = b: &[u8; n]\n  in rsi = n: u64\n  out rax = e: u64\n  clobber rdx, flags\n  stack 8\n  seq x[0] = {first}, x[k + 1] = {step}, k < n\n  give e <= n\n  give forall k in 0..e: b[k] == 32\n  give e < n => b[e] != 32\n  give {give}\n{{\n  xor edx, edx\n  call skip\n  ret\n}}\n");
        let c = check(&src);
        assert!(!codes(&c).iter().any(|c| ["E-PARSE", "E-CANON", "C-UNDEF"].contains(c)), "{}", c.json);
        c.reports.iter().find(|r| r.id == "t").unwrap().level
    };
    let blank = "if x[k] == 0 && b[k] == 32 then 0 else 1";
    for (first, step, give) in [
        ("0", blank, "forall k in 0..e + 1: x[k] == 0"),
        ("0", blank, "forall k in 1..e + 1: x[k] == 0 && x[k - 1] == 0"),
        // Each number is the one before and one more, so it is `k`.
        ("0", "if b[k] == 32 && x[k] < 100 then x[k] + 1 else x[k]", "forall k in 0..e + 1: k <= 100 => x[k] == k"),
        // The first ones differ, from the second on it holds.
        ("7", "if b[k] == 32 then 0 else 1", "forall k in 1..e + 1: x[k] == 0"),
        // Several claims at once.
        ("0", blank, "forall k in 0..e + 1: x[k] == 0 && (k > 0 => x[k - 1] == 0 && b[k - 1] == 32)"),
    ] {
        assert_eq!(level(first, step, give), Level::Proven, "{give}");
    }
    for (first, step, give) in [
        // Every step is right, the start is not.
        ("1", "x[k]", "forall k in 0..e + 1: x[k] == 0"),
        ("0", "x[k]", "forall k in 0..e + 1: x[k] == 5"),
        // One further than the call says.
        ("0", blank, "forall k in 0..e + 2: k <= n => x[k] == 0"),
        // Right in its first part only.
        ("0", blank, "forall k in 0..e + 1: x[k] == 0 && k < 40"),
        // Wrong everywhere but at the last place, and only there, so far on that no test run gets to it.
        ("0", blank, "forall k in 0..e + 1: k > 1000 && k < e => x[k] == 5"),
        ("0", blank, "forall k in 0..e + 1: k > 1000 && k == e => x[k] == 5"),
        // Wrong only at one place in the middle.
        ("0", "if k == 40 then 1 else if b[k] == 32 then 0 else 1", "forall k in 0..e + 1: x[k] == 0"),
        // Not true of the elements before, so it says nothing of the next.
        ("0", "if b[k] == 32 && x[k] < 100 then x[k] + 1 else x[k]", "forall k in 0..e + 1: k <= 101 => x[k] == k"),
    ] {
        assert_ne!(level(first, step, give), Level::Proven, "{give}");
    }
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

/// A header line that starts with `content-length:`: 18 bytes are read around each place, and the claim is about all places.
#[test]
fn a_claim_that_reads_far_around_each_place_is_proven() {
    let src = program("next_length");
    proven("next_length", &src);
    // The found line is passed over, or the search for the next line starts too late.
    refused(&src, "  test rax, rax\n  je @skip\n", "  test rax, rax\n  je @skip\n  jmp @skip\n");
    refused(&src, "  mov rdx, rbx\n  call next_line\n", "  lea rdx, [rbx + 1]\n  call next_line\n");
}

/// A `loose` line for elements that follow from those before them frees nothing.
#[test]
fn a_loose_line_for_a_list_that_is_fixed_must_go() {
    for (loose, want) in [("d[1..n]", true), ("d[(if n > 1 then n - 1 else n)..n]", true), ("d[0..n]", false)] {
        let first = if want { "n > 0 => d[0] == 7" } else { "n > 0 => d[0] <= 7" };
        let c = check(&format!("block f\n  in rdi = d: &mut [u16; n]\n  in rsi = n: u64\n  clobber none\n  stack 0\n  give {first}\n  give forall i in 1..n: d[i] == d[i - 1]\n  loose {loose}\n{{\n  ret\n}}\n"));
        assert_eq!((c.reports[0].contract, codes(&c).contains(&"C-LOOSE")), (Some("strong"), want), "{loose}: {}", c.json);
    }
}

/// The claim in cases: each place that the facts name, and all others.
#[test]
fn no_place_is_left_out() {
    let mut sv = Solver::new().unwrap();
    let (m, p, q, i) = (term::arr_var(), var(64), var(64), var(64));
    let is = |at, v| term::eq(term::sel(m, at), term::bv(8, v));
    let at = |t, v| Fact::new(Formula { vars: vec![], m: is(t, v), idx: vec![t] });
    let all = |m| Formula { vars: vec![i], m, idx: vec![i] };
    let others = term::disj(term::eq(i, p), term::disj(term::eq(i, q), is(i, 1)));
    let rest = Fact::new(all(others));
    let mut says = |facts: &[Fact], l0| sv.prove_apart(facts, l0, &all(is(i, 1)), &[]);
    assert!(says(&[at(p, 1), at(q, 1), rest.clone()], false));
    // Not at one of the two places, or nothing known about the others.
    assert!(!says(&[at(p, 2), at(q, 1), rest.clone()], false));
    assert!(!says(&[at(p, 1), at(q, 2), rest.clone()], false));
    assert!(!says(&[at(p, 1), at(q, 1)], false));
    // Facts about memory do not count for safety.
    let known = Fact { mem: true, ..at(q, 1) };
    assert!(!says(&[at(p, 1), known, rest], true));
    // Beside a place is another place.
    let next = term::add(p, b64(1));
    assert!(!says(&[at(p, 1), at(next, 2)], false));
}

/// A step that uses elements further back than the one before: two before, a round of four, and a key stream over a region.
#[test]
fn a_step_may_use_its_own_earlier_elements() {
    let two = program("two_before");
    proven("two_before", &two);
    for (from, to) in [("mov ecx, 1", "mov ecx, 2"), ("add ecx, edx", "sub ecx, edx"), ("inv rcx == f[n - rdi + 1]", "inv rcx == f[n - rdi]")] {
        refused(&two, from, to);
    }
    // Only elements up to `f[k]`, whatever the step does with the others.
    for (from, to) in [
        ("f[k - 1]", "f[k + 1]"),
        ("f[k - 1]", "f[k - 2]"),
        ("f[k - 1]", "f[k + 2]"),
        ("f[k - 1]", "(f[k + 1] & 0)"),
        ("f[k - 1]", "f[f[k]]"),
        ("if k == 0", "if k == 1"),
        ("f[k + 1] = if k == 0 then 1 else (f[k] & 0xffffffff) + (f[k - 1] & 0xffffffff) & 0xffffffff", "f[k + 1] = f[k + 1]"),
    ] {
        assert!(two.contains(from), "{from}");
        let c = check(&two.replacen(from, to, 1));
        assert!(!c.ok && codes(&c).contains(&"C-UNDEF"), "{from} -> {to}: {}", c.json);
    }

    assert_eq!(codes(&check(&two.replacen("f[k - 1]", "old f[k - 1]", 1))), ["E-PARSE"]);

    let mix = program("mix_rounds");
    proven("mix_rounds", &mix);
    // Two elements in one claim.
    let both = "inv rcx == x[4 * (n - rdx) + 1] && r8 == x[4 * (n - rdx) + 2]";
    proven("two in one", &mix.replacen("inv rcx == x[4 * (n - rdx) + 1]", both, 1));
    for (from, to) in [
        ("rol r9d, 16", "rol r9d, 15"),
        ("rol ecx, 12", "rol ecx, 13"),
        ("xor r9d, eax", "xor r9d, ecx"),
        ("add r8d, r9d", "add r8d, eax"),
        ("== x[4 * n + i]", "== x[4 * n + 3 - i]"),
        ("mov r9d, dword [rsi + 12]", "mov r9d, dword [rsi + 8]"),
        ("mov dword [rdi + 12], r9d", "mov dword [rdi + 12], r8d"),
    ] {
        refused(&mix, from, to);
    }

    // Two rounds in each pass, so a word leads back over several steps.
    let quarter = program("quarter_rounds");
    proven("quarter_rounds", &quarter);
    for (from, to) in [
        ("rol r9d, 8", "rol r9d, 7"),
        ("rol ecx, 7", "rol ecx, 8"),
        ("inv r8 == x[8 * (n - rdx) + 2]", "inv r8 == x[8 * (n - rdx) + 3]"),
        ("== x[8 * n + i]", "== x[8 * n + 3 - i]"),
        ("then 12 else 7", "then 12 else 8"),
    ] {
        refused(&quarter, from, to);
    }

    proven("pad_xor", &program("pad_xor"));
    refused(&program("pad_xor"), "  mov rdx, r9\n", "  lea rdx, [r9 + 1]\n");
    let stream = program("stream_xor");
    proven("stream_xor", &stream);
    for (from, to) in [
        ("add edx, r9d", "add edx, r8d"),
        ("xor dword [rdi + rcx*4], edx", "xor dword [rdi + rcx*4], r8d"),
        ("old d[i] ^ w[i]\n  secret", "old d[i] ^ w[i + 1]\n  secret"),
        ("  inv forall i in 0..rcx: d[i] == old d[i] ^ w[i]", "  inv forall i in 0..rcx: d[i] == old d[i] ^ w[i + 1]"),
        ("if k < 2", "if k < 3"),
    ] {
        refused(&stream, from, to);
    }
}

/// What is wrong only far from the places that test runs get to: at one index, in one element, in one case of a step.
#[test]
fn steps_back_miss_no_case() {
    let not_proven = |name: &str, from: &str, to: &str| {
        let src = program(name);
        assert!(src.contains(from), "{from}");
        let c = check(&src.replacen(from, to, 1));
        assert!(codes(&c).iter().all(|c| ["E-INV", "E-GIVE", "E-UNKNOWN"].contains(c)), "{to}: {}", c.json);
        assert_ne!(c.reports.last().unwrap().level, Level::Proven, "{to}");
        codes(&c)
    };
    for at in ["k == 5000", "k & 0xfff == 0xfff", "n > 5000 && k == n - 1"] {
        not_proven("two_before", "if k == 0 then 1 else", &format!("if k == 0 then 1 else if {at} then 9 else"));
    }
    not_proven("two_before", "  give r == f[n]\n", "  give r == (if n > 5000 then f[n - 1] else f[n])\n");
    // Both callees say what they do, and the claim about any element follows from that, but for one.
    not_proven("pad_xor", "give forall i in 0..len: d[i] == old d[i] ^ w[i]", "give forall i in 0..len: d[i] == old d[i] ^ (if i == 5000 then 0 else w[i])");
    // One step for each pass, and several.
    for (at, wrong) in [("k & 3 == 3 && k > 9000", "x[k]"), ("n > 5000 && k == 4 * n + 2", "x[k - 3]")] {
        not_proven("mix_rounds", "else next(k + 1 & 3,", &format!("else if {at} then {wrong} else next(k + 1 & 3,"));
    }
    for at in ["k & 7 == 6 && k > 9000", "k == 9001", "n > 5000 && k == 8 * n + 2", "n > 5000", "k + 8 >= 8 * n && n > 5000"] {
        let c = not_proven("quarter_rounds", "else next(k + 1 & 3,", &format!("else if {at} then x[k - 1] else next(k + 1 & 3,"));
        // Only the third is right about all passes: the comparison is false there. The last is wrong where one is false.
        assert_eq!(c.contains(&"E-INV"), !at.contains("+ 2"), "{at}: {c:?}");
    }
    for i in [0, 1, 3] {
        let more = |j: &str| format!("  give forall i in 0..4: n > 5000 && i == {i} => o[i] == x[8 * n + {j}]\n  secret key\n");
        not_proven("quarter_rounds", "  secret key\n", &more("(i + 1 & 3)"));
        // The same line, said rightly.
        proven("said twice", &program("quarter_rounds").replacen("  secret key\n", &more(&i.to_string()), 1));
    }
}

/// A claim that begins one step after a known element and goes on past the steps that are followed: by induction.
#[test]
fn a_known_element_does_not_end_the_search() {
    let proven = |step: &str, give: &str| {
        let head = |more: &str| format!("  in rdi = b: &[u8; n]\n  in rsi = n: u64\n  out rax = r: u64\n  clobber {more}\n  need n >= 40\n  need forall k in 0..n: b[k] == 32\n  seq x[0] = 2, x[k + 1] = if b[k] == 32 then {step} else 3, k < n\n");
        // Whether the called block keeps its promise is not the question here.
        let known = format!("block known\n{}  give r == x[20] && r == 2\n{{\n  mov eax, 2\n  ret\n}}\n", head("none\n  stack 0"));
        let c = check(&format!("{known}\nblock t\n{}  give r == 2\n  give {give}\n{{\n  call known\n  ret\n}}\n", head("none\n  stack 8")));
        assert!(!codes(&c).iter().any(|c| ["E-PARSE", "E-CANON", "C-UNDEF"].contains(c)), "{}", c.json);
        c.reports.iter().find(|r| r.id == "t").unwrap().problems.is_empty()
    };
    for (step, give) in [("x[k] & 3", "forall i in 22..41: x[i] <= 2"), ("x[k]", "forall i in 22..41: x[i] == 2"), ("x[k] & 3", "forall i in 22..n: x[i] <= 2")] {
        assert!(proven(step, give), "{step}: {give}");
    }
    for (step, give) in [("x[k] & 3", "forall i in 22..41: x[i] < 2"), ("if k == 38 then 3 else x[k]", "forall i in 22..41: x[i] <= 2")] {
        assert!(!proven(step, give), "{step}: {give}");
    }
}

/// One wrong instruction makes several lines false, and a run shows all of them, with the wrong result.
#[test]
fn a_run_shows_every_false_line() {
    let c = check(&program("mix_rounds").replacen("rol r9d, 16", "rol r9d, 15", 1));
    assert_eq!(codes(&c), ["E-GIVE", "E-INV", "E-INV", "E-INV"], "{}", c.json);
    let c = check(&program("mix_rounds").replacen("rol ecx, 12", "rol ecx, 13", 1));
    assert_eq!(codes(&c), ["E-GIVE", "E-INV"], "{}", c.json);
    // Both from runs, so the solver was not needed.
    assert_eq!(c.json.to_string().matches("\"kind\":\"run\"").count(), 2, "{}", c.json);
    // Every run breaks a line on the first arrival at the loop, and goes on to the wrong result.
    let c = check(&program("two_before").replacen("mov ecx, 1", "mov ecx, 2", 1));
    assert_eq!(codes(&c), ["E-GIVE", "E-INV"], "{}", c.json);
    assert_eq!(c.json.to_string().matches("\"kind\":\"run\"").count(), 2, "{}", c.json);
    // A right result, reached with a wrong line about the way there: only the line is false.
    let c = check(&program("mix_rounds").replacen("inv rdx <= n", "inv rdx < n", 1));
    assert_eq!(codes(&c), ["E-INV"], "{}", c.json);
}
