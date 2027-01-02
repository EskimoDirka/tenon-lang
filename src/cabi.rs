//! What `tenon build` writes: the exact bytes of every block as an assembler
//! file, and a C header for the blocks that C can call.
//!
//! TRUSTED. The assembler only wraps the bytes; it chooses nothing. The
//! calling convention is the System V one for x86-64.
use crate::contract::{points_into, regions};
use crate::encode::Placed;
use crate::model::LOGS;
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

/// The name in C. An added `_` keeps it apart from words of C, what the header uses and its own
/// variables, which start with `tenon_` and do not end in `_`. No two names become the same one.
fn c_name(n: &str) -> String {
    let used = ["UINT64_C", "UINT64_MAX", "TENON_FAIL", "stderr", "fprintf", "abort"];
    let word = n.trim_end_matches('_');
    if C_WORDS.contains(&word) || used.contains(&word) || word.ends_with("_t") || n.starts_with("tenon_") { format!("{n}_") } else { n.into() }
}

/// The C declaration of a block, or why C cannot call it.
pub fn prototype(b: &Block) -> Result<String, String> {
    if C_WORDS.contains(&b.name.as_str()) {
        return Err(format!("`{}` is a word of C", b.name));
    }
    if C_CALLS.contains(&b.name.as_str()) {
        return Err(format!("C compilers call `{}` on their own and expect their library's", b.name));
    }
    let rs = regions(b);
    // What goes through a port is no argument and no result of the code.
    let used: Vec<u8> = b.ins.iter().map(|x| x.reg.0).filter(|r| *r < LOGS).collect();
    let outs: Vec<&Bind> = b.outs.iter().filter(|o| o.reg.0 < LOGS).collect();
    let order = ARGS.get(..used.len()).filter(|a| a.iter().all(|r| used.contains(r)));
    let Some(order) = order else {
        return Err("C passes arguments in rdi, rsi, rdx, rcx, r8, r9, in this order and without gaps".into());
    };
    let pointer = |t: &Ty| format!("uint{}_t *", 8 * points_into(&rs, t).map_or(1, |k| rs[k].elem));
    let ret = match outs[..] {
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
        let name = c_name(&x.name);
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

/// What a C caller has to do in place of the `need` lines that it cannot check.
const GHOSTLY: &str = "\nghost0 to ghost7 exist only in the proof and are no arguments. The `need` lines about\n\
    them are assumed for every call from C. Nothing checks that they follow from the calls before:\n\
    to have that proven, make the calls from one block.\n";
pub fn header(blocks: &[Block]) -> String {
    let mut out = String::from(
        "/* Written by `tenon build`. The caller must keep every `need` line and pass regions\n   \
         that are mapped, as long as the header says, and not changed by anyone else during\n   \
         the call. A `&mut` region overlaps no other region. A `ptr` argument is NULL or leads to\n   \
         the start of an element of its region. An element of a region with a `live` line is\n   \
         touched only while that line is true. A block with `cpu avx2` runs only on CPUs that have\n   \
         AVX2, one with `cpu sha` only on those with the SHA instructions.\n\n   \
         With `#define TENON_CHECK` before this header, each call from C first checks what C can\n   \
         see of this, and stops the program with the line that does not hold. */\n\
         #pragma once\n#include <stdint.h>\n#if defined(TENON_CHECK) && !defined(TENON_FAIL)\n\
         #include <stdio.h>\n#include <stdlib.h>\n\
         #define TENON_FAIL(block, line) (fprintf(stderr, \"%s: the caller breaks `%s`\\n\", block, line), abort())\n#endif\n\
         #ifdef __cplusplus\n#define restrict __restrict\nextern \"C\" {\n#endif\n",
    );
    for b in blocks {
        if let Ok(p) = prototype(b) {
            let taken: String = crate::check::granted(b, blocks).iter().map(|g| format!("\nProven only if this holds, which Tenon cannot check: {g}\n")).collect();
            let ghosts = if regions(b).iter().any(|r| r.ghost) { GHOSTLY } else { "" };
            out += &format!("\n/*\n{}{}{ghosts}*/\n{p}\n", print_header(b).replace("*/", "* /"), taken.replace("*/", "* /"));
        }
    }
    out += "\n#ifdef TENON_CHECK\n";
    let callable = || blocks.iter().filter(|b| prototype(b).is_ok());
    if callable().any(|b| b.cpu.is_some_and(|c| c.0 == Cpu::Sha)) {
        // `__builtin_cpu_supports` does not know "sha" in every compiler.
        out += "#include <cpuid.h>\nstatic inline int tenon_cpu_sha(void)\n{\n    unsigned a, b, c, d;\n    \
                if (!__get_cpuid_count(7, 0, &a, &b, &c, &d) || !(b >> 29 & 1)) return 0;\n    \
                return __get_cpuid(1, &a, &b, &c, &d) && (c >> 9 & 1);\n}\n";
    }
    callable().for_each(|b| out += &checked(b));
    // Last, since the functions above call the blocks themselves.
    callable().for_each(|b| out += &format!("#define {0}(...) tenon_checked_{0}(__VA_ARGS__)\n", b.name));
    out += "#endif\n";
    out + "\n#ifdef __cplusplus\n}\n#undef restrict\n#endif\n"
}

/// Contract expressions as C. All numbers are `uint64_t`, and `&&`, `||` and `?:` skip in C what Tenon skips.
struct Values<'a> {
    b: &'a Block,
    /// Variables of `forall` around the expression.
    vars: Vec<String>,
}
impl Values<'_> {
    /// `None` for numbers of more than 64 bits, which C has no plain words for.
    fn expr(&self, e: &Expr) -> Option<String> {
        let x = |e: &Expr| self.expr(e);
        Some(match e {
            Expr::Num(n) => format!("UINT64_C({n})"),
            Expr::Max => "UINT64_MAX".into(),
            Expr::Name(n) if self.vars.contains(n) => c_name(n),
            Expr::Name(n) => match (self.b.defs.iter().find(|d| d.0 == *n), self.b.ins.iter().find(|i| i.name == *n).map(|i| &i.ty)) {
                (Some(d), _) => format!("({})", x(&d.1.e)?),
                (_, Some(Ty::Ptr(r))) => format!("({0} ? (uint64_t)({0} - {1}) : UINT64_MAX)", c_name(n), c_name(r)),
                _ => format!("(uint64_t){}", c_name(n)),
            },
            Expr::Call { is, .. } => x(is)?,
            // On entry, `old` is now.
            Expr::Elem { region, .. } if self.b.ins.iter().any(|i| i.name == *region && i.reg.0 >= LOGS) => return None,
            Expr::Elem { region, ix, .. } => format!("(uint64_t){}[{}]", c_name(region), x(ix)?),
            Expr::Bin(op, a, b) => {
                let (a, b) = (x(a)?, x(b)?);
                let op = match op {
                    BinOp::Or => "||",
                    BinOp::And => "&&",
                    BinOp::Eq => "==",
                    BinOp::Ne => "!=",
                    BinOp::Lt => "<",
                    BinOp::Le => "<=",
                    BinOp::Gt => ">",
                    BinOp::Ge => ">=",
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    BinOp::Rem => "%",
                    BinOp::BitAnd => "&",
                    BinOp::BitOr => "|",
                    BinOp::BitXor => "^",
                    BinOp::Shr => return Some(format!("({b} > 63 ? 0 : {a} >> {b})")),
                };
                format!("({a} {op} {b})")
            }
            Expr::If(c, a, b) => format!("({} ? {} : {})", x(c)?, x(a)?, x(b)?),
            Expr::Not(a) => format!("!({})", x(a)?),
            Expr::Implies(a, b) => format!("(!({}) || {})", x(a)?, x(b)?),
            Expr::Reg(_) | Expr::Big(_) | Expr::Wide { .. } | Expr::Forall { .. } => return None,
        })
    }
    /// Statements that run `bad` if the line does not hold.
    fn line(&mut self, e: &Expr, bad: &str) -> Option<String> {
        Some(match e {
            Expr::Implies(a, b) => format!("if ({}) {{ {} }}", self.expr(a)?, self.line(b, bad)?),
            Expr::Forall { some, var, lo, hi, body } => {
                let (lo, hi, v) = (self.expr(lo)?, self.expr(hi)?, c_name(var));
                let end = format!("tenon_end_{}", self.vars.len());
                self.vars.push(var.clone());
                let inner = if *some { self.expr(body) } else { self.line(body, bad) };
                self.vars.pop();
                let each = format!("for (uint64_t {v} = {lo}, {end} = {hi}; {v} < {end}; {v}++)");
                match (some, inner?) {
                    (false, s) => format!("{each} {{ {s} }}"),
                    (true, s) => format!("{{ int tenon_met = 0; {each} if ({s}) {{ tenon_met = 1; break; }} if (!tenon_met) {bad}; }}"),
                }
            }
            e => format!("if (!({})) {bad};", self.expr(e)?),
        })
    }
}

/// A function that checks what it can and then calls the block.
fn checked(b: &Block) -> String {
    let p = prototype(b).unwrap();
    // Without `restrict`, or the compiler could take it for certain that nothing overlaps.
    let p = p.trim_end_matches(';').replace("restrict ", "");
    let mut out = format!("static inline {}\n{{\n", p.replacen(&format!("{}(", b.name), &format!("tenon_checked_{}(", b.name), 1));
    let fail = |what: &str| format!("TENON_FAIL(\"{}\", \"{what}\")", b.name);
    let mut need = |test: String, what: &str| out += &format!("    if (!({test})) {};\n", fail(what));
    let all = regions(b);
    let (logs, rs): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| b.ins.iter().any(|x| x.name == r.name && x.reg.0 >= LOGS));
    let len = |l: &Len| match l {
        Len::Num(n) => format!("UINT64_C({n})"),
        Len::Name(n) => format!("(uint64_t){}", c_name(n)),
    };
    // First and last byte, as numbers: C may not compare pointers into different objects.
    let start = |k: usize| format!("(uint64_t)(uintptr_t){}", c_name(&rs[k].name));
    let bytes = |k: usize| format!("{} * {}", len(&rs[k].len), rs[k].elem);
    if let Some((c, _)) = b.cpu {
        let test = match c {
            Cpu::Avx2 => "__builtin_cpu_supports(\"avx2\")",
            Cpu::Sha => "tenon_cpu_sha()",
        };
        need(test.into(), &format!("cpu {}", c.word()));
    }
    // The room for what goes through a port: no memory, but the proof counts on its length.
    for r in logs.iter().filter(|r| !r.ghost) {
        need(format!("{} <= UINT64_C({})", len(&r.len), crate::model::MAX_REGION), &format!("{} has at most 2^56 elements", r.name));
    }
    for (k, r) in rs.iter().enumerate() {
        let (n, most) = (len(&r.len), (1u64 << 56) / r.elem as u64);
        need(format!("{n} == 0 || ({0} && {n} <= UINT64_C({most}) && {1} <= UINT64_MAX - {2})", c_name(&r.name), start(k), bytes(k)), &format!("{} is a region of this length", r.name));
        for (j, s) in rs.iter().enumerate().filter(|(j, s)| r.mutable && (*j > k || !s.mutable)) {
            let apart = |a: usize, b: usize| format!("{} + {} <= {}", start(a), bytes(a), start(b));
            need(format!("{n} == 0 || {} == 0 || {} || {}", len(&s.len), apart(k, j), apart(j, k)), &format!("{} and {} do not overlap", r.name, s.name));
        }
    }
    for x in &b.ins {
        let Some(k) = points_into(&rs, &x.ty) else { continue };
        let off = format!("((uint64_t)(uintptr_t){} - {})", c_name(&x.name), start(k));
        need(format!("!{} || ({off} % {} == 0 && {off} < {})", c_name(&x.name), rs[k].elem, bytes(k)), &format!("{} is NULL or leads to an element of {}", x.name, rs[k].name));
    }
    for l in &b.need {
        let text = print_expr(&l.e);
        out += &match (Values { b, vars: vec![] }).line(&l.e, &fail(&text)) {
            Some(s) => format!("    {s}\n"),
            None => format!("    /* Not checked: {text} */\n"),
        };
    }
    let names: Vec<String> = ARGS[..b.ins.iter().filter(|x| x.reg.0 < LOGS).count()].iter().map(|r| c_name(&b.ins.iter().find(|x| x.reg.0 == *r).unwrap().name)).collect();
    let back = if b.outs.iter().all(|o| o.reg.0 >= LOGS) { "" } else { "return " };
    out + &format!("    {back}{}({});\n}}\n", b.name, names.join(", "))
}
