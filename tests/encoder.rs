//! Decode our bytes with two decoders we did not write and compare the text.
mod common;
use common::*;
use iced_x86::{Decoder, DecoderOptions, Formatter, IntelFormatter};
use std::collections::HashMap;
use tenon::decode::{confirm, decode, Code};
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

fn bytes_of(k: &Kind) -> Vec<u8> {
    match k {
        Kind::Ins(i) => encode(i),
        Kind::Vector(v) => tenon::encode::vector(v),
        k => {
            let mut b = parse("block x\n  clobber none\n  stack 0\n  give 0 == 0\n{\n  ret\n}\n").unwrap().remove(0);
            b.body[0].kind = k.clone();
            tenon::encode::assemble(&b).concat()
        }
    }
}

/// Our own decoder shares nothing with the encoder. It must say the same about every form.
#[test]
fn our_decoder_agrees_on_every_form() {
    let mut kinds: Vec<Kind> = forms().into_iter().map(Kind::Ins).collect();
    let x = |r: u8| r + tenon::model::XMM0;
    for a in 0..16 {
        kinds.extend([Kind::Push(a), Kind::Pop(a)]);
        for b in 0..16 {
            kinds.extend([Vector::Movq(x(a), b), Vector::Punpcklqdq(x(a), x(b)), Vector::Pcmpeqb(x(a), x(b)), Vector::Pmovmskb(a, x(b))].map(Kind::Vector));
        }
        for (base, index, disp) in addresses() {
            let m = Mem { size: 16, base, index, disp };
            kinds.extend([Vector::Load(x(a), m), Vector::Store(m, x(a))].map(Kind::Vector));
        }
    }
    kinds.extend([Kind::Ret, Kind::Rep { copy: true }, Kind::Rep { copy: false }]);
    let mut flips = 0;
    for (n, k) in kinds.iter().enumerate() {
        let bytes = bytes_of(k);
        assert_eq!(decode(&bytes), Some((Code::Plain(k.clone()), bytes.len())), "{}: {bytes:02x?}", print_kind(k));
        // Cut short, it is nothing. With any bit changed, it is not this instruction.
        assert_eq!(decode(&bytes[..bytes.len() - 1]).filter(|d| d.0 == Code::Plain(k.clone())), None);
        if n % 7 == 0 {
            for bit in 0..8 * bytes.len() {
                let mut wrong = bytes.clone();
                wrong[bit / 8] ^= 1 << (bit % 8);
                assert!(decode(&wrong).is_none_or(|d| d.0 != Code::Plain(k.clone())), "{} also reads as {wrong:02x?}", print_kind(k));
                flips += 1;
            }
        }
    }
    println!("{} instructions, {flips} changed bits", kinds.len());
}

/// What our decoder accepts at all, iced reads the same way.
#[test]
fn our_decoder_reads_no_more_than_iced() {
    let mut f = IntelFormatter::new();
    let mut seed = 5u64;
    let mut read = 0;
    for n in 0..3_000_000u32 {
        seed = seed.wrapping_mul(0x5851f42d4c957f2d).wrapping_add(0x14057b7ef767814f);
        let mut bytes = (seed ^ seed >> 29).to_le_bytes().to_vec();
        bytes.extend((seed.rotate_left(23) ^ 0x9e3779b97f4a7c15).to_le_bytes());
        // Mostly start with the prefixes that Tenon uses.
        match n % 4 {
            0 => bytes[0] = 0x40 | bytes[0] & 15,
            1 => bytes[0] = 0x66,
            2 => (bytes[0], bytes[1]) = (0x0f, bytes[1]),
            _ => {}
        }
        let Some((code, len)) = decode(&bytes) else { continue };
        read += 1;
        let mut d = Decoder::new(64, &bytes, DecoderOptions::NONE);
        let x = d.decode();
        assert!(!x.is_invalid() && x.len() == len, "{code:?}: {bytes:02x?}");
        match code {
            // The encoder's own test already ties the text of a form to its bytes.
            Code::Plain(Kind::Ins(i)) => assert_eq!(encode(&i), bytes[..len], "{}", print_ins(&i)),
            Code::Plain(k) => assert_eq!(bytes_of(&k), bytes[..len], "{}", print_kind(&k)),
            Code::Port(out) => {
                let mut s = String::new();
                f.format(&x, &mut s);
                let want = if out { ("outdx,al", 0xee) } else { ("inal,dx", 0xec) };
                assert_eq!((s.replace(' ', "").as_str(), &bytes[..len]), (want.0, &[want.1][..]));
            }
            Code::Jcc(_, far) | Code::Jmp(far) | Code::Call(far) => {
                assert_eq!(x.near_branch64(), (len as i64 + far) as u64);
                let mut s = String::new();
                f.format(&x, &mut s);
                let want = match code {
                    Code::Jcc(c, _) => print_kind(&Kind::Jcc(c, "l".into())),
                    Code::Jmp(_) => print_kind(&Kind::Jmp("l".into())),
                    _ => print_kind(&Kind::Call("l".into())),
                };
                assert_eq!(s.split_whitespace().next(), want.split_whitespace().next(), "{bytes:02x?}");
            }
        }
    }
    assert!(read > 100_000, "{read}");
}

/// Nothing leaves `tenon build` unless its bytes read back as the program.
#[test]
fn changed_code_is_not_confirmed() {
    let block = |n: &str, b: &str| format!("block {n}\n  clobber none\n  stack 0\n  give 0 == 0\n{{\n{b}  ret\n}}\n");
    let far = "  mov rax, 0x123456789abcdef0\n".repeat(20);
    let a = format!("  call c\n  jne @end\n{far}@back:\n  call b\n  je @end\n  jmp @end\n@end:\n  ja @back\n  jb @end\n");
    let src = [block("a", &a), block("b", "  call c\n"), block("c", "  mov eax, 5\n")].join("\n");
    let all = parse(&src).unwrap();
    let callees = tenon::calls::callees(&all[0], &all).unwrap();
    let parts = || tenon::encode::link(&all[0], &callees);
    let mut blocks: Vec<&Block> = parts().iter().map(|p| all.iter().find(|b| b.name == p.id).unwrap()).collect();
    assert!(confirm(&blocks, &parts()).is_ok());
    let size: Vec<usize> = parts().iter().map(|p| p.items.concat().len()).collect();
    for (k, n) in size.iter().enumerate() {
        for bit in 0..8 * n {
            let mut p = parts();
            let mut code = p[k].items.concat();
            code[bit / 8] ^= 1 << (bit % 8);
            p[k].items = vec![code];
            assert_eq!(confirm(&blocks, &p).unwrap_err().code, "E-INTERNAL", "part {k}, bit {bit}");
        }
    }
    let mut p = parts();
    p.pop();
    assert!(confirm(&blocks, &p).is_err());
    let mut p = parts();
    p.last_mut().unwrap().items.push(vec![0xc3]);
    assert!(confirm(&blocks, &p).is_err());
    blocks.swap(1, 2);
    assert!(confirm(&blocks, &parts()).is_err());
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
