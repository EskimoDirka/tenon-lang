//! Decode our bytes with two decoders we did not write and compare the text.
mod common;
use common::*;
use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use std::collections::HashMap;
use tenon::encode::encode;
use tenon::model::Op;
use tenon::syntax::*;

fn forms() -> Vec<Ins> {
    let mut v = reg_forms();
    for w in [32, 64] {
        v.extend(regs().flat_map(|d| regs().map(move |s| Ins { op: Op::Bsf, dst: Opnd::Reg((d, w)), src: Opnd::Reg((s, w)) })));
    }
    for (n, (b, i, d)) in addresses().into_iter().enumerate() {
        // Every address with a few data registers; every data register across the set.
        let data = [(n % 16) as u8, 1, 6, 13].into_iter().filter(|r| *r != 4);
        v.extend(mem_forms(b, i, d, data));
    }
    v
}

/// Numbers in our canonical spelling, whatever the decoder printed.
fn tidy(text: &str, i: &Ins) -> String {
    let w = i.width();
    let t = text.to_lowercase().replace("ptr ", "").replace("movabs", "mov").replace(',', ", ").replace(",  ", ", ");
    let (m, ops) = t.trim().split_once(char::is_whitespace).expect("operands");
    let mut out = format!("{m} ");
    let ops = ops.trim().replace('+', " + ").replace("*1", "");
    let mut inside = false;
    for tok in ops.split_inclusive([' ', ',', '[', ']']) {
        let (body, end) = match tok.char_indices().last() {
            Some((i, c)) if " ,[]".contains(c) => (&tok[..i], &tok[i..]),
            _ => (tok, ""),
        };
        let digits = body.strip_prefix('-').unwrap_or(body);
        let v = match digits.strip_prefix("0x") {
            Some(h) => u64::from_str_radix(h, 16).ok(),
            None => digits.parse().ok(),
        };
        match v {
            Some(v) => {
                let v = if body.starts_with('-') { v.wrapping_neg() } else { v };
                let w = if inside { 64 } else { w };
                out += &print_ins(&Ins { op: Op::Mov, dst: Opnd::Reg((0, w)), src: Opnd::Imm(v & tenon::term::mask(w)) })
                    .split(", ")
                    .nth(1)
                    .unwrap()
            }
            None => out += body,
        }
        out += end;
        inside = (inside || end == "[") && end != "]";
    }
    // objdump prints the zero displacement that rbp and r13 bases need.
    let out = out.replace(" + 0]", "]");
    match i.op {
        // iced writes a size that `lea` does not have.
        Op::Lea => out.replace("qword [", "["),
        _ => out,
    }
}

#[test]
fn iced_agrees_on_every_form() {
    let mut f = IntelFormatter::new();
    let o = f.options_mut();
    o.set_hex_prefix("0x");
    o.set_hex_suffix("");
    o.set_uppercase_hex(false);
    o.set_space_after_operand_separator(true);
    o.set_memory_size_options(iced_x86::MemorySizeOptions::Always);
    o.set_leading_zeros(false);
    o.set_branch_leading_zeros(false);
    let forms = forms();
    println!("{} forms", forms.len());
    for i in &forms {
        let bytes = encode(i);
        let mut d = Decoder::new(64, &bytes, DecoderOptions::NONE);
        let x = d.decode();
        assert!(!x.is_invalid() && x.len() == bytes.len(), "{}: {bytes:02x?}", print_ins(i));
        let mut s = String::new();
        f.format(&x, &mut s);
        assert_eq!(tidy(&s, i), print_ins(i), "{bytes:02x?} decoded as `{s}`");
    }
}

#[test]
fn objdump_agrees_on_every_form() {
    let forms = forms();
    let code: Vec<Vec<u8>> = forms.iter().map(encode).collect();
    let file = std::env::temp_dir().join(format!("tenon-enc-{}.bin", std::process::id()));
    std::fs::write(&file, code.concat()).unwrap();
    let out = std::process::Command::new("objdump")
        .args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn"])
        .arg(&file)
        .output()
        .expect("objdump is needed for this test");
    std::fs::remove_file(&file).unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: HashMap<usize, &str> = text
        .lines()
        .filter_map(|l| l.split_once(":\t"))
        .filter_map(|(a, t)| Some((usize::from_str_radix(a.trim(), 16).ok()?, t)))
        .collect();
    let mut at = 0;
    for (i, c) in forms.iter().zip(&code) {
        assert_eq!(tidy(lines[&at], i), print_ins(i), "{c:02x?}");
        at += c.len();
    }
    assert_eq!(lines.len(), forms.len(), "objdump found a different number of instructions");
}

#[test]
fn encodings_stay_fixed() {
    let one = |t: &str| {
        let src = format!("block x\n  clobber none\n  stack 0\n  give 0 == 0\n{{\n  {t}\n  ret\n}}\n");
        let b = parse(&src).unwrap().remove(0);
        tenon::encode::assemble(&b)[0].iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    for (t, want) in [
        ("xor ecx, ecx", "31c9"),
        ("mov sil, dl", "4088d6"),
        ("mov rax, -1", "48c7c0ffffffff"),
        ("mov rax, 0xffffffff", "48b8ffffffff00000000"),
        ("movzx eax, byte [rsi + rcx]", "0fb6040e"),
        ("add r13, 1", "4983c501"),
        ("cmp byte [r13], 0", "41807d0000"),
        ("cmp word [r12], 1000", "6641813c24e803"),
        ("lea r9, [r13 + rax*4 + 300]", "4d8d8c852c010000"),
        ("shl rax, 1", "48d1e0"),
        ("sar sil, 7", "40c0fe07"),
        ("ror r8d, 13", "41c1c80d"),
        ("bswap r9", "490fc9"),
        ("mul r10", "49f7e2"),
        ("imul rbx, qword [rsi]", "480faf1e"),
        ("cmovae rax, r15", "490f43c7"),
        ("sbb rax, 0", "4883d800"),
        ("push rbp", "55"),
        ("pop r12", "415c"),
        ("neg dil", "40f6df"),
        ("rep movsb", "f3a4"),
        ("rep stosb", "f3aa"),
    ] {
        assert_eq!(one(t), want, "{t}");
    }
}

/// `push`, `pop`, jumps and calls, decoded from a linked image.
#[test]
fn linked_code_decodes() {
    let mut body = String::new();
    for r in regs() {
        body += &format!("  push {0}\n  pop {0}\n", tenon::model::REGS[r as usize]);
    }
    let block = |n: &str, b: &str| format!("block {n}\n  clobber none\n  stack 0\n  give 0 == 0\n{{\n{b}  ret\n}}\n");
    let a = format!("  call c\n{body}  call b\n  jmp @end\n@end:\n  call c\n");
    let src = [block("a", &a), block("b", "  call c\n"), block("c", "  mov eax, 5\n")].join("\n");
    let all = parse(&src).unwrap();
    let callees = tenon::calls::callees(&all[0], &all).unwrap();
    let parts = tenon::encode::link(&all[0], &callees);
    let place: HashMap<&str, usize> = parts.iter().map(|p| (p.id.as_str(), p.at)).collect();
    assert_eq!(parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
    let code = tenon::encode::image(&parts);
    let mut d = Decoder::new(64, &code, DecoderOptions::NONE);
    let mut f = IntelFormatter::new();
    for p in &parts {
        let b = all.iter().find(|b| b.name == p.id).unwrap();
        assert_eq!(d.position(), p.at);
        for it in b.body.iter().filter(|i| !matches!(i.kind, Kind::Label(_))) {
            let x = d.decode();
            assert!(!x.is_invalid());
            let mut s = String::new();
            f.format(&x, &mut s);
            match &it.kind {
                Kind::Call(c) => assert_eq!((x.mnemonic(), x.near_branch64()), (iced_x86::Mnemonic::Call, place[c.as_str()] as u64)),
                Kind::Jmp(_) => assert_eq!((x.mnemonic(), x.near_branch64()), (iced_x86::Mnemonic::Jmp, x.next_ip())),
                k => assert_eq!(s.replace("mov eax,", "mov eax, "), print_kind(k)),
            }
        }
    }
    assert!(!d.can_decode());
}
