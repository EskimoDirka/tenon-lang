//! Long computations that are done in two ways, and sequences that go the same way at different places.
use tenon::check::{check_part, check_source, Checked, Level, Opts, Scope};
use tenon::solve::{piece_by_piece, Solver, Verdict};
use tenon::term::{all, eq, ite, not, or, ult, var, xor, T};

fn level(src: &str, block: &str) -> (Option<Level>, Checked) {
    let scope = Scope { only: Some(&[block]), ..Default::default() };
    let c = check_part(src, &scope, None, &Opts::default(), &mut Solver::new().unwrap());
    (c.reports.iter().find(|r| r.id == block).map(|r| r.level), c)
}
fn well_formed(c: &Checked) {
    let bad = |p: &tenon::check::Problem| ["E-PARSE", "E-CANON", "C-UNDEF"].contains(&p.d.code);
    assert!(!c.reports.is_empty() && !c.reports.iter().flat_map(|r| &r.problems).any(bad), "{}", c.json);
}
fn hash_block() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programs/hash_block.tn")).unwrap()
}
/// Is this block of `hash_block.tn` still accepted with one piece of text exchanged in it? It must fail in its contract.
fn refused(block: &str, changes: &[(&str, &str)]) {
    let src = hash_block();
    let at = src.find(&format!("block {block}\n")).unwrap();
    for (from, to) in changes {
        assert!(src[at..].contains(from), "{from}");
        let changed = src[at..].replacen(from, to, 1);
        let (l, c) = level(&format!("{}{changed}", &src[..at]), block);
        println!("{block}: {from} -> {to}: {l:?}");
        assert!(l.is_some() && l != Some(Level::Proven) && !c.ok, "{from} -> {to}: {}", c.json);
    }
}

/// The schedule and the rounds of SHA-256, 8 rounds in each pass, and a caller that says where in a long message they are.
#[test]
fn a_block_of_a_hash_is_proven() {
    let c = check_source(&hash_block(), &mut Solver::new().unwrap());
    assert!(c.ok && c.reports.len() == 3 && c.reports.iter().all(|r| r.level == Level::Proven), "{}", c.json);
}
#[test]
fn mistakes_in_the_rounds_are_refused() {
    refused("rounds", &[("ror r12d, 9", "ror r12d, 10"), ("add rbp, 8", "add rbp, 16"), ("add dword [rdi + 284], r11d", "add dword [rdi + 284], r10d"), ("turn(a, 13)", "turn(a, 12)")]);
    refused("spread", &[("shr r10d, 10", "shr r10d, 11"), ("rcx*4 + 36", "rcx*4 + 40"), ("x[k - 14]", "x[k - 13]")]);
}
#[test]
fn mistakes_in_the_places_of_a_hash_block_are_refused() {
    refused("one_block", &[
        // The words of another block, the rounds of another, and a step that is not the one that was done.
        ("near[0] = text[16 * j]", "near[0] = text[16 * j + 1]"),
        ("forall k in 0..64: near[k] == words[64 * j + k]", "forall k in 0..64: near[k] == words[63 * j + k]"),
        ("=> forall k in 4..68: turned[k] == s[128 * j + k]", "=> forall k in 4..68: turned[k] == s[128 * j + k - 1]"),
    ]);
}

/// Eight steps in each pass, added up in another order than in the contract. One of them is wrong for one of 2^32 numbers, which
/// no test run meets.
#[test]
fn a_rare_mistake_in_a_long_computation_is_noticed() {
    let at = |n: u32, odd: &str| {
        let steps = "  mov ecx, eax\n  shr ecx, 7\n  xor eax, ecx\n  add eax, esi\n  add eax, 77\n".repeat(8);
        let (l, c) = level(&format!("block t\n  in edi = a: u32\n  in esi = b: u32\n  out rax = e: u64\n  clobber rcx, rdx, flags\n  stack 0\n  def low(w) = w & 0xffffffff\n  def step(v) = low(((low(v) >> 7) ^ low(v)) + low(b + 77))\n  def odd(v) = {odd}\n  seq x[0] = a, x[k + 1] = if k == {n} then odd(x[k]) else step(x[k]), k < 32\n  give e == x[32]\n{{\n  mov eax, edi\n  xor edx, edx\nloop @next\n  inv rdx & 7 == 0\n  inv rdx < 32\n  inv rax == x[rdx]\n  dec 32 - rdx\n{steps}  add rdx, 8\n  cmp rdx, 32\n  jb @next\n  ret\n}}\n"), "t");
        well_formed(&c);
        l.unwrap()
    };
    let of = |odd: &str| at(11, odd);
    assert_eq!(of("step(v)"), Level::Proven);
    assert_ne!(of("if low(v) == 0x12345678 then 0 else step(v)"), Level::Proven);
    assert_ne!(of("if low(v) == low(b) ^ 0x12345678 then 0 else step(v)"), Level::Proven);
    // Wrong only above the 32 bits that the next step uses, where the next pass begins.
    assert_ne!(at(15, "if low(v) == low(b) ^ 0x12345678 then step(v) + 0x100000000 else step(v)"), Level::Proven);
}

/// `y` goes through 16 places as the longer `x` does from place `16 * j` on.
#[test]
fn two_sequences_go_the_same_way() {
    let of = |x: &str, y: &str, need: &str, give: &str| {
        let src = format!("block t\n  in rdi = b: &[u8; 128]\n  in rsi = j: u64\n  in rdx = z: u64\n  clobber none\n  stack 0\n  def mix(p, q) = (((p & 255) * 5) ^ q) & 255\n  need j < 8\n{need}  seq x[0] = b[0], x[k + 1] = {x}, k < 127\n  seq y[0] = b[16 * j], y[k + 1] = {y}, k < 15\n  give {give}\n{{\n  ret\n}}\n");
        let (l, c) = level(&src, "t");
        well_formed(&c);
        l.unwrap()
    };
    let x = "if k + 1 & 15 < 4 then b[k + 1] else mix(x[k], x[k - 3])";
    let y = "if k < 3 then b[16 * j + k + 1] else mix(y[k], y[k - 3])";
    let all = "forall k in 0..16: y[k] == x[16 * j + k]";
    // Only the steps are the same, and what they start from is given for some `j`.
    let (x1, y1) = ("mix(x[k], x[k])", "mix(y[k], y[k])");
    for (x, y, need, give) in [
        (x, y, "", all),
        (x, y, "", "j < 4 => forall k in 0..16: y[k] == x[16 * j + k] && y[k] == x[j * 16 + k]"),
        (x1, y1, "  need j == 0\n", all),
    ] {
        assert_eq!(of(x, y, need, give), Level::Proven, "{x} {y} {give}");
    }
    for (x, y, need, give) in [
        // Another step, another start, another limit between the cases, another place.
        (x, "if k < 3 then b[16 * j + k + 1] else mix(y[k], y[k - 2])", "", all),
        (x, "if k < 3 then b[16 * j + k + 1] else (((y[k] & 255) * 5) | y[k - 3]) & 255", "", all),
        (x, "if k < 3 then b[16 * j + k] else mix(y[k], y[k - 3])", "", all),
        (x, "if k < 4 then b[16 * j + k + 1] else mix(y[k], y[k - 3])", "", all),
        (x, y, "", "forall k in 0..16: y[k] == x[15 * j + k]"),
        (x, y, "", "forall k in 1..16: y[k] == x[16 * j + k - 1]"),
        // The steps are the same, but not what they start from.
        (x1, y1, "", all),
        (x1, y1, "", "forall k in 1..16: y[k] == x[16 * j + k]"),
        // Wrong only for one `z`, so no test run shows it: a step, a limit between the cases, what they start from, the end.
        (x, "if k < 3 then b[16 * j + k + 1] else if z == 0x123456789ab && k == 9 then 1 else mix(y[k], y[k - 3])", "", all),
        (x, "if k < (if z == 0x123456789ab then 4 else 3) then b[16 * j + k + 1] else mix(y[k], y[k - 3])", "", all),
        (x, "if k < 3 then b[16 * j + k + 1] else if z == 0x123456789ab then ((y[k] & 255) * 5 + (y[k - 3] & 255)) & 255 else mix(y[k], y[k - 3])", "", all),
        (x1, y1, "  need j == 0 || z == 0x123456789ab\n", all),
        (x, y, "", "forall k in 0..16: y[k] == x[16 * j + k] && (z == 0x123456789ab => y[k] == x[15 * j + k])"),
        // And for one place.
        ("if k == 120 then b[7] else if k + 1 & 15 < 4 then b[k + 1] else mix(x[k], x[k - 3])", y, "", all),
        // Right only where the claim does not look.
        (x, "if k < 3 then b[16 * j + k + 1] else if k == 9 then 1 else mix(y[k], y[k - 3])", "", "forall k in 0..16: k != 9 => y[k] == x[16 * j + k]"),
    ] {
        assert_ne!(of(x, y, need, give), Level::Proven, "{x} {y} {give}");
    }
}

/// What is taken apart is enough for the whole: the same operations under the same conditions.
#[test]
fn the_pieces_of_a_claim_are_enough_for_it() {
    let v: Vec<T> = (0..8).map(|_| var(64)).collect();
    let (c, d) = (ult(v[6], v[7]), ult(v[7], v[5]));
    let claims = [
        (eq(xor(v[0], v[1]), xor(v[2], v[3])), 2),
        (eq(ite(c, v[0], v[1]), ite(c, v[2], v[3])), 2),
        (eq(xor(v[4], ite(c, v[0], v[1])), xor(v[5], ite(c, v[2], v[3]))), 3),
        // The same two numbers under two conditions are two pieces.
        (eq(ite(c, v[0], xor(v[0], v[4])), ite(c, v[1], xor(v[1], v[4]))), 2),
        // Nothing to take apart, or not in the same way.
        (eq(v[0], v[1]), 0),
        (eq(xor(v[0], v[1]), or(v[2], v[3])), 0),
        (eq(ite(c, v[0], v[1]), ite(d, v[2], v[3])), 0),
        (eq(xor(v[4], ite(c, v[0], v[1])), xor(v[5], ite(d, v[2], v[3]))), 2),
    ];
    let mut s = Solver::new().unwrap();
    for (i, (m, n)) in claims.into_iter().enumerate() {
        let pieces = piece_by_piece(m);
        assert_eq!(pieces.len(), n, "{i}");
        assert!(n == 0 || matches!(s.sat(&[all(&pieces), not(m)], &[]), Verdict::Proved), "{i}");
    }
}

/// A callee's sequence is the caller's only if every number in its step is. One of them is written in another way here.
#[test]
fn every_piece_of_a_callees_step_counts() {
    let of = |q: &str| {
        let src = format!("block mix3\n  in rdi = a: u64\n  in rsi = p: u64\n  in rdx = q: u64\n  out rax = e: u64\n  clobber rcx, flags\n  stack 0\n  seq x[0] = a, x[k + 1] = (x[k] & 255) * 5 + (p & 255) ^ q, k < 3\n  give e == x[3]\n{{\n  mov rax, rdi\n  movzx ecx, sil\n{}  ret\n}}\n\nblock t\n  in rdi = a: u64\n  in rsi = p: u64\n  in rdx = q: u64\n  out rax = e: u64\n  clobber rcx, rsi, flags\n  stack 8\n  seq y[0] = a, y[k + 1] = (y[k] & 255) * 5 + ((p ^ q) & 255) ^ {q}, k < 3\n  give e == y[3]\n{{\n  mov rcx, rsi\n  or rcx, rdx\n  and rsi, rdx\n  sub rcx, rsi\n  mov rsi, rcx\n  call mix3\n  ret\n}}\n",
            "  and eax, 255\n  lea rax, [rax + rax*4]\n  add rax, rcx\n  xor rax, rdx\n".repeat(3));
        let (l, c) = level(&src, "t");
        well_formed(&c);
        l.unwrap()
    };
    assert_eq!(of("q"), Level::Proven);
    // Wrong for one number only, which is not written here, so no test run tries it.
    assert_ne!(of("(if q ^ 0x1234567800000000 == 0x9abcdef then 0 else q)"), Level::Proven);
}

/// A table with a number of its own at each place. What is wrong in it is so for one `k` only, so no test run shows it.
#[test]
fn a_table_is_right_at_every_place() {
    let with = |wrong: usize, by: usize, to: usize, rest: &str| {
        let value = |i: usize| (i * i + 7) % 251;
        let mut def = "0".to_string();
        for i in (0..40).rev() {
            def = format!("if t == {i} then {} else {def}", value(i));
        }
        let at = |i: usize| if i > 0 { format!("[rdi + {}]", 4 * i) } else { "[rdi]".into() };
        let stores: String = (0..40).map(|i| format!("  mov dword {}, {}\n", at(i), value(i))).collect();
        let src = format!("block t\n  in rdi = d: &mut [u32; 50]\n  in esi = k: u32\n  clobber flags\n  stack 0\n  def v(t) = {def}\n  give forall i in 0..{to}: d[i] == v(i)\n  give forall i in {rest}: d[i] == old d[i]\n{{\n{stores}  cmp esi, 1234567\n  jne @done\n  mov dword {}, {}\n@done:\n  ret\n}}\n", at(wrong), if wrong < 40 { value(wrong) + by } else { 9 });
        let (l, c) = level(&src, "t");
        well_formed(&c);
        l.unwrap()
    };
    assert_eq!(with(17, 0, 40, "40..50"), Level::Proven);
    for (wrong, to, rest) in [(0, 40, "40..50"), (17, 40, "40..50"), (39, 40, "40..50"), (40, 41, "41..50"), (45, 40, "40..50"), (49, 40, "40..50")] {
        assert_ne!(with(wrong, 1, to, rest), Level::Proven, "{wrong} {to} {rest}");
    }
}

/// Twenty rounds of a cipher in one piece, 640 steps for each of four blocks, and a block that calls it and says at which
/// places of a longer sequence its results are.
fn cipher(block: &str, from: &str, to: &str) -> (Option<Level>, Checked) {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/programs/chacha20.tn")).unwrap();
    let at = src.find(&format!("block {block}\n")).unwrap();
    assert!(src[at..].contains(from), "{from}");
    level(&format!("{}{}", &src[..at], src[at..].replacen(from, to, 1)), block)
}
#[test]
fn rounds_of_a_cipher_in_one_piece_are_proven() {
    for block in ["chacha20_rounds_avx2", "chacha20_four_near"] {
        let (l, c) = cipher(block, "", "");
        assert_eq!(l, Some(Level::Proven), "{}", c.json);
    }
}
#[test]
fn mistakes_in_the_rounds_of_a_cipher_are_refused() {
    for (block, from, to) in [
        // The wrong half of the key, a rotation in the first round, a counter without what the caller adds.
        ("chacha20_rounds_avx2", "  vperm2i128 ymm13, ymm0, ymm0, 0x31\n", "  vperm2i128 ymm13, ymm0, ymm0, 0x21\n"),
        ("chacha20_rounds_avx2", "  vpsrld ymm1, ymm1, 25\n", "  vpsrld ymm1, ymm1, 24\n"),
        ("chacha20_four_near", "  add ecx, r8d\n", ""),
        // Wrong only for one `j`, so no test run shows it: what the nearer sequence starts from, and how far apart the places are.
        ("chacha20_four_near", "  give forall k in 0..4096: near[k] == x[1024 * j + k]\n", "  give forall k in 0..4096: near[k] == x[(if j == 0x12345678 then 1023 else 1024) * j + k]\n"),
        ("chacha20_four_near", "seq near[0] = given_here(0), near[k + 1] = if k + 1 & 1023 < 16 then", "seq near[0] = given_here(0), near[k + 1] = if k + 1 & 1023 < (if j == 0x12345678 then 17 else 16) then"),
    ] {
        let (l, c) = cipher(block, from, to);
        well_formed(&c);
        assert!(l != Some(Level::Proven) && !c.ok, "{from} -> {to}: {}", c.json);
    }
}
