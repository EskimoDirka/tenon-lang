//! Trusted blocks and the ports of the first serial port (SPEC section 10): programs to accept and to refuse,
//! who must approve what, and what the reports say.
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tenon::check::{check_source, Checked};
use tenon::contract::regions;
use tenon::interp::{allowed, run, Input};
use tenon::json::{self, J};
use tenon::keys::{Identity, TRUST_FILE};
use tenon::model::{log_of, port_of, GHOSTS, LOGS, PORTS};
use tenon::solve::Solver;
use tenon::syntax::*;
use tenon::{cabi, encode};

const ONE: &str = r#"trusted block one
  assume "the port leads to a serial port"
  in dil = b: u8
  in wr3f8 = tx: &mut [u8; 1]
  in rd3fd = st: &[u8; 1]
  out rax = r: u64
  out wr3f8 = sent: u64
  out rd3fd = asked: u64
  clobber rdx, flags
  stack 0
  give asked == 1
  give r <= 1 && sent == r
  give r == (st[0] >> 5) & 1
  give tx[0] == (if r == 1 then b else 0)
{
  mov edx, 0x3fd
  in al, dx
  movzx eax, al
  shr eax, 5
  and eax, 1
  je @busy
  mov al, dil
  mov edx, 0x3f8
  out dx, al
  mov eax, 1
@busy:
  ret
}
"#;
/// Two calls of `one`, with no trust of its own.
const TWO: &str = r#"block two
  in rdi = b: u64
  in wr3f8 = tx: &mut [u8; 2]
  in rd3fd = st: &[u8; 2]
  out rax = r: u64
  out wr3f8 = sent: u64
  out rd3fd = asked: u64
  clobber rcx, rdx, flags
  stack 8
  give asked == 2
  give r == ((st[0] >> 5) & 1) + ((st[1] >> 5) & 1)
  give sent == r
  give r > 0 => tx[0] == b & 255
  give r == 2 => tx[1] == b & 255
  give forall i in r..2: tx[i] == 0
{
  call one
  mov rcx, rax
  call one
  add rax, rcx
  ret
}
"#;
/// Sends each byte of `buf`, whether the device is ready or not, in a loop.
const ALL: &str = r#"trusted block all
  assume "the device takes every byte at once"
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in wr3f8 = tx: &mut [u8; n]
  out wr3f8 = sent: u64
  clobber rax, rcx, rdx, flags
  stack 0
  give sent == n
  give forall i in 0..n: tx[i] == buf[i]
{
  xor ecx, ecx
loop @next
  inv rcx <= n
  inv wr3f8 == rcx
  inv forall i in 0..rcx: tx[i] == buf[i]
  dec n - rcx
  cmp rcx, rsi
  jae @end
  mov al, byte [rdi + rcx]
  mov edx, 0x3f8
  out dx, al
  add rcx, 1
  jmp @next
@end:
  ret
}
"#;

fn check(src: &str) -> Checked {
    check_source(src, &mut Solver::new().unwrap())
}
/// Every refusal but the one that asks for another agent's approval, which `check` alone cannot have.
fn refusals(c: &Checked) -> Vec<(String, String)> {
    let text = |j: &J, k: &str| if let Some(J::Str(t)) = j.get(k) { t.clone() } else { panic!("{j}") };
    let top = match c.json.get("errors") {
        Some(J::Arr(a)) => a.iter().map(|d| (text(d, "code"), text(d, "message"))).collect(),
        _ => vec![],
    };
    let all = c.reports.iter().flat_map(|r| &r.problems).map(|p| (p.d.code.to_string(), p.d.msg.clone()));
    top.into_iter().chain(all).filter(|p| !p.1.contains("needs another agent's approval")).collect()
}
#[track_caller]
fn refused(src: &str, code: &str, part: &str) {
    let c = check(src);
    let all = refusals(&c);
    assert!(all.iter().any(|(c, m)| c == code && m.contains(part)), "want {code} `{part}`, got {all:?}\n{src}");
    assert!(!c.ok);
}
#[track_caller]
fn swap(src: &str, from: &str, to: &str) -> String {
    assert_eq!(src.matches(from).count(), 1, "`{from}`");
    src.replace(from, to)
}
fn both() -> String {
    format!("{ONE}\n{TWO}")
}

#[test]
fn right_programs_are_proven() {
    for src in [ONE.to_string(), both(), ALL.to_string()] {
        let c = check(&src);
        assert_eq!(refusals(&c), [], "{}", c.json);
        assert!(!c.ok, "nobody has approved it");
        for r in &c.reports {
            assert!(r.contract == Some("strong") && r.holds, "{}", c.json);
        }
        assert_eq!(print_source(&read(&src, &[]).unwrap()), src);
    }
}

#[test]
fn only_trusted_blocks_reach_a_device() {
    let plain = ONE.replace("trusted block one\n  assume \"the port leads to a serial port\"", "block one");
    refused(&plain, "E-TRUSTED", "only a `trusted block` can talk to a device");
    refused(&ONE.replace("trusted block", "block"), "E-TRUSTED", "only a `trusted block` can take");
    refused(&swap(ONE, "  assume \"the port leads to a serial port\"\n", ""), "E-TRUSTED", "must say what it takes for granted");
    for text in ["\"\"", "\"yes\"", "\" the port leads to a serial port\"", "\"a tab\there and there\"", "\"le port s\u{e9}rie marche\"", "plain words", "\"no end"] {
        refused(&swap(ONE, "\"the port leads to a serial port\"", text), "E-PARSE", "");
    }
    let twice = "  assume \"the port leads to a serial port\"\n";
    refused(&swap(ONE, twice, &twice.repeat(2)), "E-PARSE", "each thing once");
    // Trust that nothing needs, also where only a callee does.
    refused("trusted block t\n  assume \"something about it\"\n  in rdi = x: u64\n  out rax = r: u64\n  clobber none\n  stack 0\n  give r == x\n{\n  mov rax, rdi\n  ret\n}\n", "E-TRUSTED", "nothing in this block needs trust");
    refused(&format!("{ONE}\n{}", TWO.replace("block two\n", "trusted block two\n  assume \"something about it\"\n")), "E-TRUSTED", "nothing in this block needs trust");
}

#[test]
fn a_port_is_named_right_above_and_in_the_header() {
    let above = "the line above must be `mov edx, PORT`";
    for (from, to) in [
        ("0x3f8\n  out", "0x60\n  out"),
        ("0x3f8\n  out", "0x3f7\n  out"),
        ("0x3f8\n  out", "0x400\n  out"),
        ("0x3f8\n  out", "0x103f8\n  out"),
        ("  mov edx, 0x3f8\n", ""),
        ("  mov edx, 0x3f8\n  out", "  mov edx, 0x3f8\n  mov al, dil\n  out"),
        ("  mov edx, 0x3f8\n  out", "  mov edx, 0x3f8\n@here:\n  out"),
        ("  mov edx, 0x3f8\n  out", "  mov edx, edi\n  out"),
        ("  mov edx, 0x3f8\n  out", "  mov ecx, 0x3f8\n  out"),
        ("  mov edx, 0x3f8\n  out", "  mov rdx, 0x3f8\n  out"),
        ("  mov edx, 0x3f8\n  out", "  mov dx, 0x3f8\n  out"),
        ("  mov edx, 0x3fd\n  in", "  add edx, 0x3fd\n  in"),
    ] {
        refused(&swap(ONE, from, to), "E-PORT", above);
    }
    // Another port than the header names.
    refused(&swap(ONE, "0x3f8\n  out", "0x3f9\n  out"), "E-PORT", "it needs `in wr3f9` and `out wr3f9`");
    refused(&swap(ONE, "0x3fd\n  in", "0x3fe\n  in"), "E-PORT", "it needs `in rd3fe` and `out rd3fe`");
    // The header names one that nothing uses.
    let more = swap(&swap(ONE, "  out rax", "  in wr3fc = m: &mut [u8; 1]\n  out rax"), "  clobber", "  out wr3fc = c: u64\n  clobber");
    refused(&more, "E-PORT", "nothing in this block uses this port");
    // One line of two, or a line of the wrong kind.
    for (from, to) in [
        ("  out wr3f8 = sent: u64\n", ""),
        ("  in wr3f8 = tx: &mut [u8; 1]\n", ""),
        ("  in wr3f8 = tx: &mut [u8; 1]\n", "  in wr3f8 = tx: &[u8; 1]\n"),
        ("  in rd3fd = st: &[u8; 1]\n", "  in rd3fd = st: &mut [u8; 1]\n"),
        ("  in wr3f8 = tx: &mut [u8; 1]\n", "  in wr3f8 = tx: &mut [u16; 1]\n"),
        ("  in wr3f8 = tx: &mut [u8; 1]\n", "  in wr3f8 = tx: u64\n"),
        ("  out wr3f8 = sent: u64\n", "  out wr3f8 = sent: u8\n"),
        ("  out wr3f8 = sent: u64\n", "  out wr3f8 = sent: ptr tx\n"),
    ] {
        let all = refusals(&check(&swap(ONE, from, to)));
        assert!(all.iter().any(|(c, _)| ["E-PORT", "E-PARSE"].contains(&c.as_str())), "{from} -> {to}: {all:?}");
    }
    // Also where no other line names them, and a pointer into what was sent.
    let quiet = ALL.replace("  out wr3f8 = sent: u64\n", "").replace("  give sent == n\n", "");
    refused(&quiet, "E-PORT", "has both lines");
    for (from, to) in [("  in rsi = n: u64\n", "  in rsi = n: u64\n  in r8 = p: ptr tx\n"), ("  out wr3f8 = sent: u64\n", "  out wr3f8 = sent: u64\n  out r8 = p: ptr tx\n")] {
        refused(&swap(ALL, from, to), "E-PARSE", "`tx` is not a region of this block");
    }
    refused(&swap(ALL, "  inv wr3f8 == rcx\n", "  inv wr3f8 == rcx\n  inv wr3f9 == 0\n"), "E-PORT", "the header has no line `in wr3f9`");
    for other in ["wr060", "wr3f7", "wr400", "wr3F8", "wr03f8", "wr+f8", "wr3f"] {
        refused(&ONE.replace("wr3f8", other), "E-PARSE", "");
    }
    for form in ["out dx, eax", "out dx, ax", "out 0x3f8, al", "out al, dx", "out edx, al", "out dx, cl", "out"] {
        refused(&swap(ONE, "out dx, al", form), "E-INSTR", "`out dx, al`");
    }
    for form in ["in eax, dx", "in al, 0x3fd", "in dx, al", "in cl, dx"] {
        refused(&swap(ONE, "in al, dx", form), "E-INSTR", "`in al, dx`");
    }
}

#[test]
fn what_goes_through_a_port_is_proven() {
    for (from, to, code) in [
        // The wrong byte, none, one too many, and one when the device is not ready.
        ("mov al, dil", "mov al, 7", "E-GIVE"),
        ("  mov edx, 0x3f8\n  out dx, al\n", "", "E-PORT"),
        ("  out dx, al\n", "  out dx, al\n  mov edx, 0x3f8\n  out dx, al\n", "E-BOUNDS"),
        ("  je @busy\n", "  jb @busy\n", "E-GIVE"),
        ("shr eax, 5", "shr eax, 6", "E-GIVE"),
        ("  in al, dx\n", "  in al, dx\n  mov edx, 0x3fd\n  in al, dx\n", "E-BOUNDS"),
        // What was read is not what the header says it is. `in` leaves the rest of rax alone.
        ("  movzx eax, al\n", "", "E-JUNK"),
        ("give tx[0] == (if r == 1 then b else 0)", "give tx[0] == b", "E-GIVE"),
        // Nothing is known about an answer.
        ("give r <= 1 && sent == r", "give r == 1 && sent == r", "E-GIVE"),
        ("clobber rdx", "clobber flags", "E-CLOBBER"),
    ] {
        let src = swap(ONE, from, to);
        let all = refusals(&check(&src));
        assert!(!all.is_empty(), "accepted: {from} -> {to}");
        assert!(all.iter().any(|p| p.0 == code), "{from} -> {to}: {all:?}");
    }
    for (from, to, code) in [
        ("add rcx, 1", "add rcx, 2", ""),
        ("mov al, byte [rdi + rcx]", "mov al, byte [rdi]", ""),
        ("  inv wr3f8 == rcx\n", "", "E-BOUNDS"),
        ("  inv forall i in 0..rcx: tx[i] == buf[i]\n", "", "E-GIVE"),
        ("tx: &mut [u8; n]", "tx: &mut [u8; 1]", ""),
        ("jae @end", "ja @end", ""),
    ] {
        let all = refusals(&check(&swap(ALL, from, to)));
        assert!(!all.is_empty() && (code.is_empty() || all.iter().any(|p| p.0 == code)), "{from} -> {to}: {all:?}");
    }
}

#[test]
fn nobody_can_promise_what_a_device_does() {
    for line in ["need st[0] == 32", "need tx[0] == 0", "need tx[0] == 1"] {
        refused(&swap(ONE, "  give asked == 1\n", &format!("  {line}\n  give asked == 1\n")), "E-PARSE", "is what goes through a port");
    }
    refused(&swap(ONE, "  give asked == 1\n", "  def ready = st[0] == 32\n  need ready\n  give asked == 1\n"), "E-PARSE", "is what goes through a port");
    refused(&swap(ONE, "give tx[0] == (", "give old tx[0] == 0 && tx[0] == ("), "E-PARSE", "is what goes through a port");
    refused(&swap(ONE, "  give asked == 1\n", "  need sent == 0\n  give asked == 1\n"), "E-PARSE", "");
    // A log is no register.
    for line in ["mov rax, wr3f8", "mov wr3f8, rax", "mov al, [wr3f8]", "push wr3f8", "lea rax, [rd3fd + 1]"] {
        let all = refusals(&check(&swap(ONE, "  mov al, dil\n", &format!("  {line}\n  mov al, dil\n"))));
        assert!(all.iter().any(|p| p.0 == "E-PARSE"), "{line}: {all:?}");
    }
    assert!(parse(&ONE.replace("clobber rdx", "clobber rdx, wr3f8")).is_err());
    // A secret cannot leave through a port.
    let secret = swap(ONE, "  give asked == 1\n", "  secret b\n  give asked == 1\n");
    refused(&secret, "E-SECRET", "");
    refused(&swap(ONE, "  give asked == 1\n", "  secret st\n  give asked == 1\n"), "E-PARSE", "cannot be secret");
    refused(&secret.replace("  secret b\n", "  secret b\n  reveal tx\n"), "E-PARSE", "never secret");
    let mut b = parse(ONE).unwrap().remove(0);
    let i = Input { ints: vec![("b".into(), 1)], mem: vec![vec![0], vec![32]] };
    assert!(allowed(&b, &regions(&b), &i).is_some());
    assert!(allowed(&b, &regions(&b), &Input { mem: vec![vec![1], vec![32]], ..i }).is_none());
    // The tree without the line that names the port does not get through either.
    let at = b.body.iter().position(|i| names_port(&i.kind) == Some(0x3f8)).unwrap();
    b.body.remove(at);
    let e = tenon::flow::analyze(&b, &Default::default()).err().unwrap();
    assert!(e.iter().any(|d| d.code == "E-PORT"), "{e:?}");
}

#[test]
fn callers_carry_the_ports_of_what_they_call() {
    let none = both().replacen("  in rdi = b: u64\n  in wr3f8 = tx: &mut [u8; 2]\n", "  in rdi = b: u64\n", 1);
    let none = swap(&none, "  out wr3f8 = sent: u64\n  out rd3fd = asked: u64\n  clobber rcx", "  out rd3fd = asked: u64\n  clobber rcx");
    let none = none.replace("  give sent == r\n  give r > 0 => tx[0] == b & 255\n  give r == 2 => tx[1] == b & 255\n  give forall i in r..2: tx[i] == 0\n", "");
    refused(&none, "E-PORT", "this block has to say so too: `in wr3f8` and `out wr3f8`");
    let two = |from: &str, to: &str| format!("{ONE}\n{}", swap(TWO, from, to));
    refused(&two("tx: &mut [u8; 2]", "tx: &mut [u8; 1]"), "E-CALL", "");
    refused(&two("  call one\n  add", "  call one\n  call one\n  add"), "E-CALL", "");
    refused(&two("give r == 2 => tx[1] == b & 255", "give r == 2 => tx[1] == 0"), "E-GIVE", "");
    let other = two("  call one\n  mov rcx, rax\n", "  call one\n  mov rcx, rax\n  xor edi, edi\n").replace("clobber rcx, rdx, flags", "clobber rcx, rdx, rdi, flags");
    refused(&other, "E-GIVE", "");
}

/// `in` changes al and nothing else, and every block that holds one says so.
#[test]
fn reading_a_port_changes_rax() {
    let three = r#"trusted block three
  assume "the port leads to a serial port"
  in rd3fd = st: &[u8; 3]
  out rax = r: u64
  out rd3fd = asked: u64
  clobber rcx, rdx, flags
  stack 0
  give asked == 3
  give r == st[2]
{
  xor ecx, ecx
  mov eax, 7
loop @next
  inv rcx < 3
  inv rd3fd == rcx
  inv rax < 256
  dec 3 - rcx
  mov edx, 0x3fd
  in al, dx
  add rcx, 1
  cmp rcx, 3
  jb @next
  ret
}
"#;
    let c = check(three);
    assert_eq!(refusals(&c), [], "{}", c.json);
    refused(&swap(three, "give r == st[2]", "give r == 7"), "E-GIVE", "");
    refused(&swap(&swap(three, "give r == st[2]", "give r == 7"), "inv rax < 256", "inv rax == 7"), "E-INV", "");
    // Without the line about rax, the loop has forgotten it.
    refused(&swap(three, "  inv rax < 256\n", ""), "E-GIVE", "");
    let quiet = swap(&swap(three, "  out rax = r: u64\n", ""), "  give r == st[2]\n", "");
    refused(&quiet, "E-CLOBBER", "rax");
    assert_eq!(refusals(&check(&swap(&quiet, "clobber rcx", "clobber rax, rcx"))), []);
}

/// Port 0x3f9 switches the chip's interrupts on.
#[test]
fn no_interrupts() {
    let set = |value: &str| {
        format!("trusted block set\n  assume \"the port leads to a serial port\"\n  in dil = b: u8\n  in wr3f9 = tx: &mut [u8; 1]\n  out wr3f9 = sent: u64\n  clobber rax, rdx, flags\n  stack 0\n{value}  mov edx, 0x3f9\n  out dx, al\n  ret\n}}\n")
    };
    let c = check(&set("  give sent == 1 && tx[0] == 0\n{\n  xor eax, eax\n"));
    assert_eq!(refusals(&c), [], "{}", c.json);
    let why = "only 0 may be written to port 0x3f9";
    refused(&set("  give sent == 1 && tx[0] == 1\n{\n  xor eax, eax\n  mov eax, 1\n"), "E-PORT", why);
    refused(&set("  give sent == 1 && tx[0] == 128\n{\n  xor eax, eax\n  mov eax, 128\n"), "E-PORT", why);
    refused(&set("  give sent == 1 && tx[0] == b\n{\n  xor eax, eax\n  mov al, dil\n"), "E-PORT", why);
    let t = check(&set("  give sent == 1 && tx[0] == b\n{\n  xor eax, eax\n  mov al, dil\n")).json.to_string();
    assert!(t.contains(r#""kind":"run","in":{"b":"#), "{t}");
    let c = check(&set("  need b == 0\n  give sent == 1 && tx[0] == 0\n{\n  xor eax, eax\n  mov al, dil\n"));
    assert_eq!(refusals(&c), [], "{}", c.json);
}

/// Claims about what was not sent, in all forms: the solver must never see memory that is one byte everywhere.
#[test]
fn what_was_not_sent_is_zero() {
    let src = |len: &str, give: &str, extra: &str| {
        format!("trusted block t\n  assume \"the port leads to a serial port\"\n  in dil = b: u8\n  in rsi = m: u64\n  in wr3f8 = tx: &mut [u8; {len}]\n  out wr3f8 = sent: u64\n  clobber rax, rdx, flags\n  stack 0\n  need m > {extra}\n  give sent == 1 && tx[0] == b\n  give {give}\n{{\n  xor eax, eax\n  mov al, dil\n  mov edx, 0x3f8\n  out dx, al\n  ret\n}}\n")
    };
    for (len, give, extra) in [("m", "forall i in 1..m: tx[i] == 0", "0"), ("400", "forall i in 1..400: tx[i] == 0", "0"), ("m", "forall i in sent..m: tx[i] == 0", "0"), ("m", "forall i in 1..m: tx[i] < 1", "9")] {
        let c = check(&src(len, give, extra));
        assert_eq!(refusals(&c), [], "{}", c.json);
        refused(&src(len, &give.replace("== 0", "== 1").replace("< 1", "> 0"), extra), "E-GIVE", "");
    }
    // Through a call, with the callee's claim about the rest of its part.
    let call = "block u\n  in dil = b: u8\n  in rsi = m: u64\n  in wr3f8 = tx: &mut [u8; m]\n  out wr3f8 = sent: u64\n  clobber rax, rdx, flags\n  stack 8\n  need m > 0\n  give sent == 1 && tx[0] == b\n  give forall i in 1..m: tx[i] == 0\n{\n  call t\n  ret\n}\n";
    let t = src("m", "forall i in 1..m: tx[i] == 0", "0");
    let c = check(&format!("{t}\n{call}"));
    assert_eq!(refusals(&c), [], "{}", c.json);
    refused(&format!("{t}\n{}", call.replace("tx[i] == 0", "tx[i] == 1")), "E-GIVE", "");
}

/// A callee with a secret of its own sends nothing of it, so the port stays usable after the call.
#[test]
fn a_port_is_public_after_a_call_with_a_secret() {
    let sec = "trusted block sec\n  assume \"the port leads to a serial port\"\n  in rdi = key: u64\n  in wr3f8 = tx: &mut [u8; 1]\n  out rax = r: u64\n  out wr3f8 = sent: u64\n  clobber rdx\n  stack 0\n  give sent == 1\n  give tx[0] == 9\n  give r == key\n  secret key\n{\n  mov eax, 9\n  mov edx, 0x3f8\n  out dx, al\n  mov rax, rdi\n  ret\n}\n";
    let top = "block top\n  in rdi = key: u64\n  in wr3f8 = tx: &mut [u8; 2]\n  out rax = r: u64\n  out wr3f8 = sent: u64\n  clobber rdx\n  stack 8\n  give sent == 2 && tx[0] == 9 && tx[1] == 9\n  give r == key\n  secret key\n{\n  call sec\n  call sec\n  ret\n}\n";
    let c = check(&format!("{sec}\n{top}"));
    assert_eq!(refusals(&c), [], "{}", c.json);
    // And for an `out` of the caller's own.
    let own = "trusted block own\n  assume \"the port leads to a serial port\"\n  in rdi = key: u64\n  in wr3f8 = tx: &mut [u8; 2]\n  out wr3f8 = sent: u64\n  clobber rax, rdx\n  stack 8\n  give sent == 2\n  give tx[0] == 9 && tx[1] == 9\n  secret key\n{\n  call sec\n  mov eax, 9\n  mov edx, 0x3f8\n  out dx, al\n  ret\n}\n";
    let c = check(&format!("{sec}\n{own}"));
    assert_eq!(refusals(&c), [], "{}", c.json);
    // Its result is still secret.
    let leak = swap(&swap(sec, "  mov eax, 9\n", "  mov rax, rdi\n"), "tx[0] == 9", "tx[0] == key & 255");
    refused(&leak, "E-SECRET", "");
    refused(&format!("{sec}\n{}", swap(&swap(top, "clobber rdx", "clobber rdx, flags"), "  call sec\n  call sec\n", "  call sec\n  test rax, rax\n  je @end\n@end:\n  call sec\n")), "E-SECRET", "");
}

/// A callee that is not there is reported, in every block above it, and nothing is said about its ports.
#[test]
fn a_missing_callee_is_reported() {
    let block = |n: &str, calls: &str, stack: u8| {
        format!("block {n}\n  in rd3fd = st: &[u8; 1]\n  out rd3fd = asked: u64\n  clobber rax, rdx, flags\n  stack {stack}\n  give asked == 1\n{{\n  call {calls}\n  ret\n}}\n")
    };
    for src in [block("child", "missing", 8), [block("child", "missing", 8), block("root", "child", 16)].join("\n")] {
        let all = refusals(&check(&src));
        assert!(all.iter().any(|p| p.0 == "E-CALL" && p.1.contains("missing")) && all.iter().all(|p| p.0 == "E-CALL"), "{all:?}");
    }
}

/// The model of a run, byte for byte.
#[test]
fn a_run_on_the_model() {
    let all = parse(&both()).unwrap();
    let f = tenon::calls::flow_of(&all[1], &all).ok().unwrap();
    for (st, want, n) in [([0u8, 0], [0u8, 0], 0), ([32, 0], [65, 0], 1), ([0, 0x60], [65, 0], 1), ([255, 32], [65, 65], 2)] {
        let i = Input { ints: vec![("b".into(), 0x141)], mem: vec![vec![0; 2], st.to_vec()] };
        let d = run(&all[1], &f, &i).unwrap().ok().unwrap();
        assert_eq!(d.mem[0], want);
        let outs: Vec<(&str, u64)> = d.outs.iter().map(|x| (x.0.as_str(), x.1)).collect();
        assert_eq!(outs, [("r", n), ("sent", n), ("asked", 2)]);
    }
}

#[test]
fn names_numbers_and_bytes() {
    assert_eq!(LOGS as usize + 2 * PORTS.len(), GHOSTS as usize);
    for p in 0..=0xffffu64 {
        for write in [false, true] {
            let log = log_of(p, write);
            assert_eq!(log.is_some(), (0x3f8..=0x3ff).contains(&p));
            if let Some(l) = log {
                assert_eq!(port_of(l), (p as u16, write));
                let name = reg_name((l, 64));
                assert_eq!(name, format!("{}{p:x}", if write { "wr" } else { "rd" }));
                assert_eq!(reg(&name), Some((l, 64)));
            }
        }
    }
    for p in [0x103f8u64, 0x1_0000_03f8, u64::MAX] {
        assert_eq!(log_of(p, true), None);
    }
    let b = &parse(ONE).unwrap()[0];
    let code = encode::assemble(b);
    let mut ports = vec![];
    for (i, bytes) in b.body.iter().zip(&code) {
        if let Kind::Port { write, .. } = i.kind {
            assert_eq!(bytes[..], [if write { 0xee } else { 0xec }]);
            ports.push(write);
        }
    }
    assert_eq!(ports, [false, true]);
    // `build` notices an `in` in the place of an `out`, and the other way round.
    let parts = || encode::link(b, &Default::default());
    assert!(tenon::decode::confirm(&[b], &parts()).is_ok());
    for (i, _) in b.body.iter().enumerate().filter(|(_, i)| matches!(i.kind, Kind::Port { .. })) {
        let mut p = parts();
        p[0].items[i][0] ^= 0xec ^ 0xee;
        assert_eq!(tenon::decode::confirm(&[b], &p).unwrap_err().code, "E-INTERNAL");
    }
}

#[test]
fn the_header_for_c_says_what_is_believed() {
    let h = cabi::header(&parse(&both()).unwrap());
    assert!(h.contains("\nuint64_t one(uint8_t b);\n") && h.contains("\nuint64_t two(uint64_t b);\n"), "{h}");
    assert_eq!(h.matches("Proven only if this holds, which Tenon cannot check: one: the port leads to a serial port\n").count(), 2);
    // With TENON_CHECK: the room, and no `return` where C gets nothing.
    let h = cabi::header(&parse(ALL).unwrap());
    assert!(h.contains("\nvoid all(const uint8_t *buf, uint64_t n);\n") && h.contains("    all(buf, n);\n"), "{h}");
    assert!(h.contains("if (!((uint64_t)n <= UINT64_C(72057594037927936))) TENON_FAIL(\"all\", \"tx has at most 2^56 elements\");"), "{h}");
    let sly = ONE.replace("the port leads to a serial port", "the port */ int x; /* is there");
    let h = cabi::header(&parse(&sly).unwrap());
    assert!(!h.contains("*/ int x"), "{h}");
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("tenon-ports-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let issuer = Identity::new().unwrap();
        std::fs::write(d.join(TRUST_FILE), issuer.public() + "\n").unwrap();
        for n in ["ann", "bob"] {
            let mut k = Identity::new().unwrap();
            k.name = n.into();
            k.cert = issuer.certify(n, &k.public()).unwrap();
            k.save(&d.join(format!("{n}.key")), false).unwrap();
        }
        Dir(d)
    }
    fn src(&self) -> String {
        std::fs::read_to_string(self.0.join("p.tn")).unwrap_or_default()
    }
    fn tenon(&self, args: &str, input: &str) -> J {
        let mut a: Vec<&str> = args.split(' ').collect();
        a.insert(1, "p.tn");
        let mut c = Command::new(env!("CARGO_BIN_EXE_tenon")).args(a).current_dir(&self.0).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
        let out = String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap();
        json::parse(out.trim_end()).unwrap_or_else(|| panic!("{args}: {out}"))
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn is(j: &J, k: &str, v: bool) -> bool {
    matches!(j.get(k), Some(J::Bool(b)) if *b == v)
}

/// A trusted block counts only once another agent has approved all of it, and no change of it goes by itself.
#[test]
fn another_agent_approves_every_line() {
    let d = Dir::new("approve");
    let p = d.tenon("edit one --id ann.key --base new --why first", ONE);
    assert!(is(&p, "applied", false) && d.src().is_empty(), "{p}");
    let Some(J::Num(n)) = p.get("proposal") else { panic!("{p}") };
    let own = d.tenon(&format!("approve {n} --id ann.key --why mine"), "");
    assert!(own.to_string().contains("another agent must decide") && d.src().is_empty(), "{own}");
    let yes = d.tenon(&format!("approve {n} --id bob.key --why read-it"), "");
    assert!(is(&yes, "applied", true), "{yes}");
    let two = d.tenon("edit two --id ann.key --base new --why first", TWO);
    assert!(is(&two, "applied", true), "{two}");
    assert_eq!(d.src(), both());

    let all = d.tenon("check", "");
    assert!(is(&all, "ok", true), "{all}");
    let part = d.tenon("check two", "").to_string();
    assert!(part.contains(r#""ok":true"#) && part.contains("L2-if") && !part.contains("held_back_by"), "{part}");
    let t = all.to_string();
    // Never plain `L2`, for the block and for its caller.
    assert_eq!((t.matches(r#""level":"L2-if""#).count(), t.matches(r#""level":"L2""#).count()), (2, 0), "{t}");
    assert_eq!(t.matches(r#""if":["one: the port leads to a serial port"]"#).count(), 2, "{t}");
    assert!(t.contains(r#""trusted":[{"id":"one","rev":""#) && t.contains(r#""assume":["the port leads to a serial port"]"#), "{t}");
    assert!(t.contains(r#""device-ports-may-be-used","no-one-else-uses-the-device""#), "{t}");

    // The code of a trusted block, with the same promises: in the file by hand, and as an edit.
    let same = swap(ONE, "  and eax, 1\n  je @busy\n", "  and eax, 1\n  test eax, eax\n  je @busy\n");
    std::fs::write(d.0.join("p.tn"), format!("{same}\n{TWO}")).unwrap();
    let t = d.tenon("check", "").to_string();
    assert!(t.contains(r#""code":"E-TRUSTED""#) && t.contains("with its code, is not the approved one") && !t.contains("L2"), "{t}");
    // Also where only its caller is checked, or edited.
    let j = d.tenon("check two", "");
    let t = j.to_string();
    assert!(is(&j, "ok", false) && t.contains(r#""held_back_by":["one"]"#) && !t.contains("L2"), "{t}");
    let base = tenon::edit::rev(&parse(&both()).unwrap()[1]);
    let t = d.tenon(&format!("edit two --id ann.key --base {base} --why order"), &swap(TWO, "  mov rcx, rax\n", "  mov rcx, rax\n  mov rcx, rax\n")).to_string();
    assert!(t.contains(r#""held_back_by":["one"]"#) && !t.contains("L2"), "{t}");
    std::fs::write(d.0.join("p.tn"), both()).unwrap();
    let rev = |id: &str| tenon::edit::rev(parse(&d.src()).unwrap().iter().find(|b| b.name == id).unwrap());
    let p = d.tenon(&format!("edit one --id ann.key --base {} --why shorter", rev("one")), &same);
    assert!(is(&p, "applied", false) && d.src() == both(), "{p}");
    // A plain block may not turn into a trusted one by itself, and its code may still change.
    let p = d.tenon(&format!("edit two --id ann.key --base {} --why more", rev("two")), &ONE.replace("block one", "block two"));
    assert!(is(&p, "applied", false) && d.src() == both(), "{p}");
    let p = d.tenon(&format!("edit two --id ann.key --base {} --why order", rev("two")), &swap(TWO, "add rax, rcx", "lea rax, [rax + rcx]"));
    assert!(!is(&p, "applied", false) || p.to_string().contains("E-CLOBBER"), "{p}");

    // No program can run it here. On the model it can.
    let out = Command::new(env!("CARGO_BIN_EXE_tenon")).args(["run", "p.tn", "one", "b=65", "tx=0x00", "st=0x20"]).current_dir(&d.0).output().unwrap();
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stdout).contains("talks to a device"), "{out:?}");
    let j = d.tenon("run one --trace b=65 tx=0x00 st=0x20", "").to_string();
    assert!(j.contains(r#""sent""#), "{j}");
    // Wrong code that keeps the promises could stand as an attack, other promises could not.
    std::fs::write(d.0.join("a.tn"), &same).unwrap();
    let j = d.tenon("challenge one --id bob.key --why same --code a.tn b=65 tx=0x00 st=0x20", "");
    assert!(!j.to_string().contains("must keep the header"), "{j}");
}
