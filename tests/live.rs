//! `live` lines: which elements of a region may be touched at each moment, so that memory
//! cannot be used after it was given back.
use tenon::calls::flow_of;
use tenon::check::{check_source, in_parallel, Checked, Level};
use tenon::interp;
use tenon::native::{self, Outcome};
use tenon::solve::Solver;
use tenon::syntax::*;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// Header lines and body lines, separated by ` / `.
fn block(name: &str, head: &str, body: &str) -> String {
    let line = |l: &str| if l.starts_with("loop") || l.starts_with('@') { format!("{l}\n") } else { format!("  {l}\n") };
    let ind = |t: &str| t.split(" / ").map(line).collect::<String>();
    format!("block {name}\n{}{{\n{}}}\n", ind(head), ind(body))
}
/// `d` is a heap of single bytes, and `u[i]` is 1 while byte `i` is in use.
const IN: &str = "in rdi = d: &mut [u8; n] / in rsi = u: &mut [u8; n] / in rdx = n: u64 / in rcx = i: u64";
const L: &str = "live d[k]: u[k] == 1";
fn helper(n: &str) -> String {
    let (head, body) = match n {
        // Gives byte `i` back.
        "free" => (format!("{IN} / clobber none / stack 0 / {L} / need i < n / give u[i] == 0 / give forall k in 0..n: k != i => u[k] == old u[k] / give forall k in 0..n: d[k] == old d[k]"), "mov byte [rsi + rcx], 0 / ret"),
        "take" => (format!("{IN} / clobber none / stack 0 / {L} / need i < n / give u[i] == 1 / give forall k in 0..n: k != i => u[k] == old u[k] / give forall k in 0..n: d[k] == old d[k]"), "mov byte [rsi + rcx], 1 / ret"),
        // Knows nothing of `u`.
        "zero" => ("in rdi = b: &mut [u8; m] / in rsi = m: u64 / clobber none / stack 0 / need m > 0 / give b[0] == 0 / give forall k in 1..m: b[k] == old b[k]".into(), "mov byte [rdi], 0 / ret"),
        "peek" => ("in rdi = b: &[u8; m] / in rsi = m: u64 / out rax = r: u64 / clobber none / stack 0 / need m > 0 / give r == b[0]".into(), "movzx eax, byte [rdi] / ret"),
        // Changes both, and says nothing about when `b` may be touched.
        "both" => ("in rdi = b: &mut [u8; m] / in r8 = v: &mut [u8; m] / in rsi = m: u64 / clobber none / stack 0 / need m > 0 / give b[0] == 0 / give v[0] == 0 / give forall k in 1..m: b[k] == old b[k] / give forall k in 1..m: v[k] == old v[k]".into(), "mov byte [r8], 0 / mov byte [rdi], 0 / ret"),
        "second" => ("in rdi = b: &mut [u8; m] / in r8 = v: &mut [u8; 1] / in rsi = m: u64 / clobber none / stack 0 / give v[0] == 0 / give forall k in 0..m: b[k] == old b[k]".into(), "mov byte [r8], 0 / ret"),
        // The same rule for words: a word is in use if its first byte is.
        "words" => ("in rdi = b: &[u64; m] / in rsi = v: &[u64; m] / in rdx = m: u64 / clobber none / stack 0 / live b[j]: v[j] & 255 == 1 / give 0 == 0".into(), "ret"),
        _ => panic!("{n}"),
    };
    block(n, &head, body)
}
fn program(head: &str, body: &str, rest: &[&str]) -> String {
    let all: Vec<String> = [block("t", head, body)].into_iter().chain(rest.iter().map(|n| helper(n))).collect();
    all.join("\n")
}
fn same(what: &str) -> String {
    format!("give forall k in 0..n: {what}[k] == old {what}[k]")
}

#[test]
fn accepted() {
    let (d, u) = (same("d"), same("u"));
    let cases: Vec<(&str, String, &str, &[&str])> = vec![
        ("touched after a check", format!("{IN} / out rax = r: u64 / clobber flags / stack 0 / {L} / give r == (if i < n && u[i] == 1 then d[i] else 0) / {d} / {u}"), "xor eax, eax / cmp rcx, rdx / jae @no / cmp byte [rsi + rcx], 1 / jne @no / movzx eax, byte [rdi + rcx] / @no: / ret", &[]),
        ("because of a `need`", format!("{IN} / clobber none / stack 0 / {L} / need i < n / need u[i] == 1 / give d[i] == 7 / give forall k in 0..n: k != i => d[k] == old d[k] / {u}"), "mov byte [rdi + rcx], 7 / ret", &[]),
        ("taken by hand", format!("{IN} / clobber none / stack 0 / {L} / need i < n / give d[i] == 7 / give u[i] == 1 / give forall k in 0..n: k != i => d[k] == old d[k] && u[k] == old u[k]"), "mov byte [rsi + rcx], 1 / mov byte [rdi + rcx], 7 / ret", &[]),
        ("used, then given back", format!("{IN} / clobber none / stack 8 / {L} / need i < n / give u[i] == 0 / give d[i] == 7 / give forall k in 0..n: k != i => d[k] == old d[k] && u[k] == old u[k]"), "call take / mov byte [rdi + rcx], 7 / call free / ret", &["free", "take"]),
        ("given back and taken again", format!("{IN} / clobber none / stack 8 / {L} / need i < n / give u[i] == 1 / give d[i] == 7 / give forall k in 0..n: k != i => d[k] == old d[k] && u[k] == old u[k]"), "call free / call take / mov byte [rdi + rcx], 7 / ret", &["free", "take"]),
        ("another element than the one given back", format!("{IN} / out rax = r: u64 / clobber none / stack 8 / {L} / need i < n && n > 0 && i > 0 / need u[0] == 1 / give r == d[0] / give u[i] == 0 / give forall k in 0..n: k != i => u[k] == old u[k] / {d}"), "call free / movzx eax, byte [rdi] / ret", &["free"]),
        ("a callee without a line gets live elements only", format!("{IN} / clobber rsi, rdi, flags / stack 8 / {L} / need i < n / need u[i] == 1 / give d[i] == 0 / give forall k in 0..n: k != i => d[k] == old d[k] / {u}"), "add rdi, rcx / mov esi, 1 / call zero / ret", &["zero"]),
        ("parts of both regions", format!("{IN} / clobber rcx, rdx, rsi, rdi, flags / stack 8 / {L} / need i < n / give u[i] == 0 / give forall k in 0..n: k != i => u[k] == old u[k] / {d}"), "add rdi, rcx / add rsi, rcx / mov edx, 1 / xor ecx, ecx / call free / ret", &["free"]),
        ("a rule about the length alone", "in rdi = d: &[u8; n] / in rdx = n: u64 / out rax = r: u64 / clobber none / stack 0 / live d[k]: k < 4 / need n > 3 / give r == d[3]".into(), "movzx eax, byte [rdi + 3] / ret", &[]),
        ("a rule that uses a `def`", "in rdi = d: &[u8; n] / in rdx = n: u64 / out rax = r: u64 / clobber none / stack 0 / def top = n >> 1 / live d[k]: k < top / need n > 7 / give r == d[3]".into(), "movzx eax, byte [rdi + 3] / ret", &[]),
        ("a rule about the region itself", "in rdi = d: &mut [u64; n] / in rdx = n: u64 / clobber none / stack 0 / live d[k]: k == 0 || k < d[0] / need n > 1 / give d[1] == 5 / give d[0] == 2 / give forall k in 2..n: d[k] == old d[k]".into(), "mov qword [rdi], 2 / mov qword [rdi + 8], 5 / ret", &[]),
        ("all bytes of a vector", "in rdi = d: &[u8; n] / in rdx = n: u64 / clobber xmm0 / stack 0 / live d[k]: k < 16 / need n > 15 / give 0 == 0".into(), "movdqu xmm0, xmmword [rdi] / ret", &[]),
        ("all bytes of a ymm register", "in rdi = d: &[u8; n] / in rdx = n: u64 / clobber xmm0 / stack 0 / cpu avx2 / live d[k]: k < 32 / need n > 31 / give 0 == 0".into(), "vmovdqu ymm0, ymmword [rdi] / vzeroupper / ret", &[]),
        ("all bytes of a fill", "in rdi = d: &mut [u8; n] / in rcx = n: u64 / clobber rax, rcx, rdi, flags / stack 0 / live d[k]: k < 9 / need n > 8 / give forall k in 0..9: d[k] == 0 / give forall k in 9..n: d[k] == old d[k]".into(), "mov ecx, 9 / xor eax, eax / rep stosb / ret", &[]),
        ("an empty copy of what is not live", "in rdi = d: &mut [u8; n] / in rcx = n: u64 / clobber rax, rcx, flags / stack 0 / live d[k]: k > n / give forall k in 0..n: d[k] == old d[k]".into(), "xor ecx, ecx / xor eax, eax / rep stosb / ret", &[]),
        ("a `rep` of one byte into what the line reads", "in rdi = d: &mut [u8; n] / in rcx = n: u64 / clobber rax, rcx, rdi, flags / stack 0 / live d[k]: d[0] == 1 / need n > 1 / need d[0] == 1 / give d[0] == 0 / give forall k in 1..n: d[k] == old d[k]".into(), "mov ecx, 1 / xor eax, eax / rep stosb / ret", &[]),
        ("an empty part, lent together with what the line reads", "in rdi = d: &mut [u8; 0] / in r8 = u: &mut [u8; 1] / clobber rsi / stack 8 / live d[k]: u[0] == 1 / give u[0] == 0".into(), "mov esi, 0 / call second / ret", &["second"]),
        ("fresh memory, which chance would not find", "in rdi = d: &mut [u8; n] / in rsi = u: &mut [u8; m] / in rdx = n: u64 / in rcx = m: u64 / clobber none / stack 0 / live d[k]: k >> 4 < m && u[k >> 4] != 0 / need m <= n >> 4 / need m > 4 / need forall k in 0..m: u[k] == 0 / give d[7] == 5 / give u[0] == 1 / give forall k in 1..m: u[k] == 0 / give forall k in 0..n: k != 7 => d[k] == old d[k]".into(), "mov byte [rsi], 1 / mov byte [rdi + 7], 5 / ret", &[]),
        ("in a loop", format!("in rdi = d: &mut [u8; n] / in rsi = u: &[u8; n] / in rdx = n: u64 / clobber rax, flags / stack 0 / {L} / give forall k in 0..n: d[k] == (if u[k] == 1 then 0 else old d[k])"), "xor eax, eax / test rdx, rdx / je @done / loop @l / inv rax < n / inv forall k in 0..n: d[k] == (if u[k] == 1 && k < rax then 0 else old d[k]) / dec n - rax / cmp byte [rsi + rax], 1 / jne @next / mov byte [rdi + rax], 0 / @next: / add rax, 1 / cmp rax, rdx / jb @l / @done: / ret", &[]),
        ("the same rule in wider elements", "in rdi = d: &[u8; 16] / in rsi = v: &[u8; 16] / clobber rdx / stack 8 / live d[k]: v[k & 8] == 1 / give 0 == 0".into(), "mov edx, 2 / call words / ret", &["words"]),
        ("the same rule in other words", "in rdi = a: &mut [u8; m] / in rsi = w: &mut [u8; m] / in rdx = m: u64 / in rcx = j: u64 / clobber none / stack 8 / live a[q]: q < m && !w[q] != 1 / need j < m / give w[j] == 0 / give forall k in 0..m: k != j => w[k] == old w[k] / give forall k in 0..m: a[k] == old a[k]".into(), "call free / ret", &["free"]),
    ];
    let done = in_parallel(cases.len(), |i| {
        let (why, head, body, rest) = &cases[i];
        let c = check(&program(head, body, rest));
        if !c.ok {
            return Some(format!("{why}: {}", c.json));
        }
        // The model holds each run to the line, and the CPU must agree with the model.
        let b = &c.blocks[0];
        let f = flow_of(b, &c.blocks).ok().unwrap();
        for i in interp::small_inputs(b).iter().take(100).chain(&interp::generated(b, 3, 50)) {
            let want = interp::run(b, &f, i).expect("ends").unwrap_or_else(|e| panic!("{e:?} on {i:?}"));
            let Outcome::Ret { mem, .. } = native::run(b, &f.callees, i, true) else { panic!("crashed on {i:?}") };
            assert_eq!(mem, want.mem);
        }
        None
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// A run that breaks the line settles the matter without the solver. So each is also checked for
/// regions so long that nothing is run, where the solver must notice alone. Each of these keeps every rule of L0, so only the `live` line can notice.
#[test]
fn rejected() {
    let r = "give 0 == 0";
    let one = |live: &str, need: &str| format!("in rdi = d: &mut [u8; n] / in rdx = n: u64 / clobber none / stack 0 / live d[k]: {live} / need {need} / loose d / {r}").replace(" / loose d", "");
    let cases: Vec<(&str, String, &str, &[&str])> = vec![
        ("read after it was given back", format!("{IN} / out rax = r: u64 / clobber none / stack 8 / {L} / need i < n / need u[i] == 1 / give r == d[i] / {r}"), "call free / movzx eax, byte [rdi + rcx] / ret", &["free"]),
        ("written after it was given back", format!("{IN} / clobber none / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "call free / mov byte [rdi + rcx], 7 / ret", &["free"]),
        ("read, changed and written", format!("{IN} / clobber flags / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "call free / add byte [rdi + rcx], 7 / ret", &["free"]),
        ("compared", format!("{IN} / clobber flags / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "call free / cmp byte [rdi + rcx], 7 / ret", &["free"]),
        ("never taken", format!("{IN} / clobber none / stack 0 / {L} / need i < n / {r}"), "mov byte [rdi + rcx], 7 / ret", &[]),
        ("given back on one of two ways", format!("{IN} / clobber flags / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "cmp rcx, 3 / jne @go / call free / @go: / mov byte [rdi + rcx], 7 / ret", &["free"]),
        ("given back on the pass before", format!("{IN} / clobber rax, flags / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "xor eax, eax / loop @l / inv rax < 2 / dec 2 - rax / mov byte [rdi + rcx], 7 / call free / add rax, 1 / cmp rax, 2 / jb @l / ret", &["free"]),
        ("marked as given back by hand", format!("{IN} / clobber none / stack 0 / {L} / need i < n / need u[i] == 1 / {r}"), "mov byte [rsi + rcx], 0 / mov byte [rdi + rcx], 7 / ret", &[]),
        ("lent after it was given back", format!("{IN} / clobber rsi, rdi, flags / stack 8 / {L} / need i < n / need u[i] == 1 / {r}"), "call free / add rdi, rcx / mov esi, 1 / call zero / ret", &["free", "zero"]),
        ("lent for reading only", format!("{IN} / out rax = r: u64 / clobber rsi, rdi, flags / stack 8 / {L} / need i < n / give r == d[i] / {r}"), "add rdi, rcx / mov esi, 1 / call peek / ret", &["peek"]),
        ("lent with one element too many", format!("{IN} / clobber rsi, rdi, flags / stack 8 / {L} / need i < n / need i + 1 < n / need u[i] == 1 && u[i + 1] == 0 / {r}"), "add rdi, rcx / mov esi, 2 / call zero / ret", &["zero"]),
        ("lent together with what the line reads", format!("{IN} / clobber rsi, r8 / stack 8 / {L} / need n > 0 / need u[0] == 1 / {r}"), "mov r8, rsi / mov esi, 1 / call both / ret", &["both"]),
        ("a callee with a line, and none here", format!("{IN} / clobber none / stack 8 / need i < n / {r}"), "call free / ret", &["free"]),
        ("another line than the callee's", format!("{IN} / clobber none / stack 8 / live d[k]: u[k] != 0 / need i < n / {r}"), "call free / ret", &["free"]),
        ("a line that allows less than the callee's", format!("{IN} / clobber none / stack 8 / live d[k]: u[k] == 1 && k != 3 / need i < n / {r}"), "call free / ret", &["free"]),
        ("a line that allows more than the callee's", format!("{IN} / clobber none / stack 8 / live d[k]: u[k] == 1 || k == 3 / need i < n / {r}"), "call free / ret", &["free"]),
        ("a part of the region, and a line that counts from the start", format!("{IN} / clobber rdi, rcx, rdx, flags / stack 8 / live d[k]: u[k] == 1 / need i < n / need i > 0 / {r}"), "add rdi, rcx / mov edx, 1 / xor ecx, ecx / call free / ret", &["free"]),
        ("a line that is the same only now", format!("{IN} / clobber none / stack 8 / live d[k]: k < 1 / need n == 2 / need i == 0 / need u[0] == 1 / need u[1] == 0 / {r}"), "call free / ret", &["free"]),
        ("the last byte of a word", one("k < 7", "n > 7"), "mov qword [rdi], 7 / ret", &[]),
        ("the first byte of a word", one("k > 0", "n > 7"), "mov qword [rdi], 7 / ret", &[]),
        ("a byte in the middle of a vector", one("k != 9", "n > 15").replace("clobber none", "clobber xmm0"), "movdqu xmm0, xmmword [rdi] / ret", &[]),
        ("a byte in the upper half of a ymm register", one("k != 25", "n > 31").replace("clobber none / stack 0", "clobber xmm0 / stack 0 / cpu avx2"), "vmovdqu ymm0, ymmword [rdi] / vzeroupper / ret", &[]),
        ("a word that crosses into the next element", "in rdi = d: &[u64; n] / in rdx = n: u64 / out rax = r: u64 / clobber none / stack 0 / live d[k]: k == 0 / need n > 1 / give r == r / give 0 == 0".replace("give r == r", "give r >= 0"), "mov rax, qword [rdi + 1] / ret", &[]),
        ("one byte of a fill", one("k != 5", "n > 8").replace("in rdx = n", "in rcx = n").replace("clobber none", "clobber rax, rcx, rdi, flags"), "mov ecx, 9 / xor eax, eax / rep stosb / ret", &[]),
        ("a fill that ends its own right", "in rdi = d: &mut [u8; n] / in rcx = n: u64 / clobber rax, rcx, rdi, flags / stack 0 / live d[k]: d[0] == 1 / need n > 1 / need d[0] == 1 / give forall k in 0..2: d[k] == 0 / give forall k in 2..n: d[k] == old d[k]".into(), "mov ecx, 2 / xor eax, eax / rep stosb / ret", &[]),
        ("a copy that ends the right to its source", "in rdi = u: &mut [u8; n] / in rsi = d: &[u8; n] / in rcx = n: u64 / clobber rcx, rsi, rdi / stack 0 / live d[k]: u[0] == 1 / need n > 1 / need u[0] == 1 / give forall k in 0..2: u[k] == d[k] / give forall k in 2..n: u[k] == old u[k]".into(), "mov ecx, 2 / rep movsb / ret", &[]),
        ("the source of a copy", "in rdi = to: &mut [u8; 4] / in rsi = d: &[u8; 4] / clobber rcx, rsi, rdi / stack 0 / live d[k]: k != 3 / give forall k in 0..4: to[k] == d[k]".into(), "mov ecx, 4 / rep movsb / ret", &[]),
        ("the other half of a wider rule", "in rdi = d: &[u8; 16] / in rsi = v: &[u8; 16] / clobber rdx / stack 8 / live d[k]: v[k] == 1 / give 0 == 0".into(), "mov edx, 2 / call words / ret", &["words"]),
    ];
    let judge = |head: &str, body: &str, rest: &[&str], far: bool| {
        let c = check(&program(head, body, rest));
        let j = c.json.to_string();
        let found = c.reports.first().and_then(|r| r.problems.iter().find(|p| p.d.code == "E-LIVE").map(|p| (r, p)));
        let Some((r, p)) = found else { return Err(j) };
        // Runs are short, and the solver's example is not.
        let alone = p.more.iter().any(|m| m.0 == "example" && m.1.to_string().contains("\"step\""));
        let bad = c.ok || r.level != Level::Safe || j.contains("E-INTERNAL") || far && !alone;
        if bad { Err(j) } else { Ok(p.d.msg.clone()) }
    };
    let done = in_parallel(cases.len(), |i| {
        let (why, head, body, rest) = &cases[i];
        let near = judge(head, body, rest, false);
        let far = match head.contains("n: u64") && !head.contains("n == 2") {
            true => judge(&head.replacen(" / give", " / need n > 0x98967f / give", 1), body, rest, true),
            false => near.clone(),
        };
        // Both must notice the same thing.
        (near.is_err() || near != far).then(|| format!("{why}: {near:?}\n    {far:?}"))
    });
    let wrong: Vec<String> = done.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{} of {}:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn headers() {
    let one = |lines: &str| program(&format!("in rdi = d: &[u8; n] / in rsi = u: &[u8; n] / in rdx = n: u64 / out rax = r: u64 / clobber none / stack 0 / {lines} / give r == 0"), "mov eax, 0 / ret", &[]);
    let cases = [
        ("def f = u[0] / live d[k]: k < f / need n > 0", "E-PARSE"), // what a `def` reads is from entry
        ("def f = u[0] / def g = f + 0 / live d[k]: k < g / need n > 0", "E-PARSE"),
        ("live d[k]: old u[k] == 1", "E-PARSE"),
        ("live n[k]: k < 1", "E-PARSE"),
        ("live d[n]: n < 1", "E-PARSE"),
        ("live d[k]: k", "E-PARSE"),
        ("live d[k]: rdi == k", "E-PARSE"),
        ("live d[k]: r == 0", "E-PARSE"),
        ("live d[k]: forall j in 0..n: u[j] == 1", "E-PARSE"),
        ("live d[k]: k < 1 / live d[j]: j > 1", "E-PARSE"),
        ("live d[k]: u[k + 1] == 1", "C-UNDEF"),
        ("live d[k]: u[0] < 9 && u[u[0]] == 1", "C-UNDEF"),
        // True on entry, but the line is about later too. Here `u` never changes, and still.
        ("live d[k]: u[u[0]] == 1 / need n > 0 && u[0] < n", "C-UNDEF"),
    ];
    for (lines, code) in cases {
        let c = check(&one(lines));
        assert!(!c.ok && c.json.to_string().contains(code), "{lines}: {}", c.json);
    }
    // One form, and its place among the header lines.
    let src = one("live d[k]: u[k] == 1");
    assert_eq!(print(&parse(&src).unwrap()), src);
    assert_eq!(print(&parse(&one("need n > 0 / live d[k]: u[k] == 1")).unwrap()), one("live d[k]: u[k] == 1 / need n > 0"));
}
