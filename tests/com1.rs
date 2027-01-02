//! `programs/com1.tn`, the driver for the first serial port of a PC: runs on the model of Tenon, and mistakes that must be
//! refused. `tests/com1/run.sh` runs it on an emulated PC.
use tenon::calls::flow_of;
use tenon::check::check_source;
use tenon::interp::{run, Input};
use tenon::solve::Solver;
use tenon::syntax::*;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/programs/com1.tn");

fn file() -> String {
    std::fs::read_to_string(FILE).unwrap()
}

/// A device that is ready at some of the questions only: what it gets, and what the caller is told.
#[test]
fn sends_while_the_device_is_ready() {
    let all = parse(&file()).unwrap();
    let send = all.iter().find(|b| b.name == "com1_send").unwrap();
    let flow = flow_of(send, &all).ok().unwrap();
    for (text, answers, sent, asked) in [
        (&b"abc"[..], &[0x60u8, 0x60, 0x60, 0x60][..], 3, 3),
        (b"abc", &[0, 0x20, 0x1f, 0xff, 0xdf], 2, 5),
        (b"abc", &[0, 0, 0xdf], 0, 3),
        (b"", &[0x20], 0, 0),
        (b"abc", &[], 0, 0),
    ] {
        let ints = vec![("n".into(), text.len() as u64), ("tries".into(), answers.len() as u64)];
        let i = Input { ints, mem: vec![text.to_vec(), vec![0; text.len()], answers.to_vec()] };
        let d = run(send, &flow, &i).unwrap().ok().unwrap();
        let mut want = vec![0; text.len()];
        want[..sent].copy_from_slice(&text[..sent]);
        assert_eq!(d.mem[1], want);
        let outs: Vec<(&str, u64)> = d.outs.iter().map(|x| (x.0.as_str(), x.1)).collect();
        assert_eq!(outs, [("r", sent as u64), ("sent", sent as u64), ("asked", asked)]);
    }
}

#[test]
fn mistakes_are_refused() {
    for (from, to) in [
        // Another speed, 7 bits, buffers off, the divisor still in the way, interrupts on.
        ("  mov eax, 1\n  mov edx, 0x3f8\n", "  mov eax, 2\n  mov edx, 0x3f8\n"),
        ("  mov eax, 3\n  mov edx, 0x3fb\n", "  mov eax, 2\n  mov edx, 0x3fb\n"),
        ("  mov eax, 7\n", "  mov eax, 0\n"),
        ("  mov eax, 3\n  mov edx, 0x3fb\n", "  mov eax, 131\n  mov edx, 0x3fb\n"),
        ("  xor eax, eax\n  mov edx, 0x3f9\n  out dx, al\n  mov eax, 7\n", "  mov eax, 1\n  mov edx, 0x3f9\n  out dx, al\n  mov eax, 7\n"),
        // Another bit, no wait, the wrong byte.
        ("  shr eax, 5\n", "  shr eax, 6\n"),
        ("  je @busy\n", "  jb @busy\n"),
        ("  mov al, dil\n", "  mov al, 0\n"),
        // The same byte again, one byte too many, one question too many.
        ("byte [r8 + rcx]", "byte [r8]"),
        ("  cmp rcx, rsi\n  je @done\n", "  cmp rcx, rsi\n  ja @done\n"),
        ("  jne @next\n", "  jae @next\n"),
    ] {
        let src = file();
        assert_eq!(src.matches(from).count(), 1, "{from}");
        let c = check_source(&src.replace(from, to), &mut Solver::new().unwrap());
        let found = c.reports.iter().flat_map(|r| &r.problems).filter(|p| !p.d.msg.contains("needs another agent's approval"));
        assert!(found.count() > 0, "accepted: {from} -> {to}");
    }
}
