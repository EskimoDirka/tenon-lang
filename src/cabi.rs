//! What `tenon build` writes: the exact bytes of every block as an assembler
//! file, and a C header for the blocks that C can call.
//!
//! TRUSTED. The assembler only wraps the bytes; it chooses nothing. The
//! calling convention is the System V one for x86-64.
use crate::contract::{points_into, regions};
use crate::encode::Placed;
use crate::syntax::*;

/// Registers of the integer arguments, in order: rdi, rsi, rdx, rcx, r8, r9.
const ARGS: [u8; 6] = [7, 6, 2, 1, 8, 9];
/// rbx, rbp and r12 to r15 belong to the caller.
const KEPT: [u8; 6] = [3, 5, 12, 13, 14, 15];
const C_WORDS: [&str; 45] = [
    "alignas", "alignof", "asm", "auto", "bool", "break", "case", "char", "const", "constexpr", "continue", "default", "do",
    "double", "else", "enum", "extern", "false", "float", "for", "goto", "if", "inline", "int", "long", "main", "nullptr",
    "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "true", "typedef", "typeof",
    "union", "unsigned", "void", "volatile", "while", "errno",
];
/// Functions that a C compiler calls on its own. A block of this name would take their
/// place in the whole C program, under a contract that the compiler does not know.
const C_CALLS: [&str; 6] = ["memcpy", "memmove", "memset", "memcmp", "bcmp", "strlen"];

/// The C declaration of a block, or why C cannot call it.
pub fn prototype(b: &Block) -> Result<String, String> {
    if C_WORDS.contains(&b.name.as_str()) {
        return Err(format!("`{}` is a word of C", b.name));
    }
    if C_CALLS.contains(&b.name.as_str()) {
        return Err(format!("C compilers call `{}` on their own and expect their library's", b.name));
    }
    let rs = regions(b);
    let used: Vec<u8> = b.ins.iter().map(|x| x.reg.0).collect();
    let order = ARGS.get(..used.len()).filter(|a| a.iter().all(|r| used.contains(r)));
    let Some(order) = order else {
        return Err("C passes arguments in rdi, rsi, rdx, rcx, r8, r9, in this order and without gaps".into());
    };
    let pointer = |t: &Ty| format!("uint{}_t *", 8 * points_into(&rs, t).map_or(1, |k| rs[k].elem));
    let ret = match &b.outs[..] {
        [] => "void ".into(),
        // Without `const`, as `strchr` does: whether C may write there is up to C.
        [o] if o.reg.0 == crate::model::RAX && matches!(o.ty, Ty::Ptr(_)) => pointer(&o.ty),
        [o] if o.reg.0 == crate::model::RAX => format!("uint{}_t ", o.reg.1),
        _ => return Err("C takes one result, in rax".into()),
    };
    if let Some(r) = b.clobber.iter().find(|r| KEPT.contains(r)) {
        return Err(format!("C needs {} back unchanged", reg_name((*r, 64))));
    }
    let arg = |r: &u8| {
        let x = b.ins.iter().find(|x| x.reg.0 == *r).unwrap();
        let name = if C_WORDS.contains(&x.name.as_str()) { format!("{}_", x.name) } else { x.name.clone() };
        match &x.ty {
            Ty::Int(w) => format!("uint{w}_t {name}"),
            Ty::Region { mutable: true, elem, .. } => {
                // Another argument may lead into the same region.
                let shared = b.ins.iter().any(|y| y.ty == Ty::Ptr(x.name.clone()));
                format!("uint{}_t *{}{name}", 8 * elem, if shared { "" } else { "restrict " })
            }
            Ty::Region { elem, .. } => format!("const uint{}_t *{name}", 8 * elem),
            Ty::Ptr(_) => format!("const {}{name}", pointer(&x.ty)),
        }
    };
    let args: Vec<String> = order.iter().map(arg).collect();
    Ok(format!("{ret}{}({});", b.name, if args.is_empty() { "void".into() } else { args.join(", ") }))
}

/// Every block, in the order of the file and with nothing in between.
pub fn assembly(blocks: &[Block], parts: &[Placed]) -> String {
    let mut out = String::from("\t.text\n");
    for (b, p) in blocks.iter().zip(parts) {
        if prototype(b).is_ok() {
            out += &format!("\t.globl\t{}\n", b.name);
        }
        out += &format!("\t.type\t{0}, @function\n{0}:\n", b.name);
        for (it, bytes) in b.body.iter().zip(&p.items).filter(|x| !x.1.is_empty()) {
            let hex: Vec<String> = bytes.iter().map(|x| format!("0x{x:02x}")).collect();
            out += &format!("\t.byte\t{}\t# {}\n", hex.join(", "), print_kind(&it.kind));
        }
        out += &format!("\t.size\t{0}, .-{0}\n", b.name);
    }
    out + "\t.section\t.note.GNU-stack,\"\",@progbits\n"
}

pub fn header(blocks: &[Block]) -> String {
    let mut out = String::from(
        "/* Written by `tenon build`. The caller must keep every `need` line and pass regions\n   \
         that are mapped, as long as the header says, and not changed by anyone else during\n   \
         the call. A `&mut` region overlaps no other region. A `ptr` argument is NULL or leads to\n   \
         the start of an element of its region. An element of a region with a `live` line is\n   \
         touched only while that line is true. */\n#pragma once\n#include <stdint.h>\n\
         #ifdef __cplusplus\n#define restrict __restrict\nextern \"C\" {\n#endif\n",
    );
    for b in blocks {
        if let Ok(p) = prototype(b) {
            out += &format!("\n/*\n{}*/\n{p}\n", print_header(b).replace("*/", "* /"));
        }
    }
    out + "\n#ifdef __cplusplus\n}\n#undef restrict\n#endif\n"
}
