//! Text to tree and back. `print` gives the one canonical form (SPEC section 9).
//!
//! TRUSTED: what is checked is the tree, so a wrong parse would check the wrong program.
use crate::model::{log_of, port_of, Cond, Op, ALL_REGS, GHOSTS, LOGS, REGS, XMM0, YMM};
use crate::term::mask;
use crate::Diag;

pub type Reg = (u8, u8); // register number, width in bits

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    /// Rounded down.
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shr,
}
impl BinOp {
    pub fn compares(self) -> bool {
        matches!(self, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
    }
}
#[derive(Clone, PartialEq, Debug)]
pub enum Expr {
    Num(u64),
    /// A number from 2^64 on, in elements of 64 bits, the lowest first. The last one is not 0.
    Big(Vec<u64>),
    Max,
    Name(String),
    Reg(Reg),
    Elem { old: bool, region: String, ix: Box<Expr> },
    /// `n` elements of a region from `at` on as one number, the first element lowest.
    Wide { old: bool, region: String, at: Box<Expr>, n: u64 },
    Bin(BinOp, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    Implies(Box<Expr>, Box<Expr>),
    /// A `def` with parameters, and in `is` what it stands for here: its text with the arguments put in,
    /// and no `Call` inside.
    /// Everything but the spelling is read from `is`.
    Call { name: String, args: Vec<Expr>, is: Box<Expr> },
    /// `forall`, or `exists` where `some` is set.
    Forall { some: bool, var: String, lo: Box<Expr>, hi: Box<Expr>, body: Box<Expr> },
}

/// A `def`: its name, its meaning, and its parameters if it has any.
pub type Def = (String, Clause, Vec<String>);

#[derive(Clone, PartialEq, Debug)]
pub enum Len {
    Num(u64),
    Name(String),
}
#[derive(Clone, PartialEq, Debug)]
pub enum Ty {
    Int(u8),
    Region { mutable: bool, elem: u8, len: Len },
    /// `ptr REGION`: null, or the address of an element of that region. In contract lines
    /// it is a number: the element's index, or `MAX` for null.
    Ptr(String),
}
impl Ty {
    /// The width of the number that the name stands for in contract lines.
    pub fn number(&self) -> Option<u8> {
        match self {
            Ty::Int(w) => Some(*w),
            Ty::Ptr(_) => Some(64),
            Ty::Region { .. } => None,
        }
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Bind {
    pub reg: Reg,
    pub name: String,
    pub ty: Ty,
    pub line: usize,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Clause {
    pub e: Expr,
    pub line: usize,
}

/// Freedom the contract leaves on purpose: an output, a region, or some elements of one.
#[derive(Clone, PartialEq, Debug)]
pub struct Loose {
    pub name: String,
    pub range: Option<(Expr, Expr)>,
    pub line: usize,
}

/// `live region[var]: rule`. Element `var` may be read or written only while the rule holds.
#[derive(Clone, PartialEq, Debug)]
pub struct Live {
    pub region: String,
    pub var: String,
    pub rule: Expr,
    pub line: usize,
}

/// `seq name[0] = first, name[var + 1] = step, var < end`. In `step`, the element before is `name[var]`.
#[derive(Clone, PartialEq, Debug)]
pub struct Seq {
    pub name: String,
    pub var: String,
    pub first: Expr,
    pub step: Expr,
    pub end: Expr,
    /// How many elements of 64 bits each of its numbers has.
    pub size: u64,
    pub line: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mem {
    pub size: u8, // bytes
    pub base: u8,
    pub index: Option<(u8, u8)>, // register, scale
    pub disp: u32,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opnd {
    Reg(Reg),
    Mem(Mem),
    Imm(u64), // masked to the operand width
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ins {
    pub op: Op,
    pub dst: Opnd,
    pub src: Opnd,
}
impl Opnd {
    /// Width in bits; none for constants.
    pub fn width(&self) -> Option<u8> {
        match self {
            Opnd::Reg(r) => Some(r.1),
            Opnd::Mem(m) => Some(m.size * 8),
            Opnd::Imm(_) => None,
        }
    }
}
impl Vector {
    /// What it reads or writes in memory.
    pub fn mem(&self) -> Option<&Mem> {
        use Vector::*;
        match self {
            Load(_, m) | Store(m, _) | Vload(_, m) | Vstore(m, _) => Some(m),
            Movq(..) | Punpcklqdq(..) | Pcmpeqb(..) | Pmovmskb(..) | Four(..) | Shuffle(..) | Along(..) => None,
            Vpbroadcastb(..) | Vlanes(..) | Vwords(..) | Vhalves(..) | Vpmovmskb(..) | Vzeroupper => None,
        }
    }
    /// Does it write or read more than the lower half of a vector register?
    pub fn wide(&self) -> bool {
        use Vector::*;
        match self {
            Load(..) | Store(..) | Movq(..) | Punpcklqdq(..) | Pcmpeqb(..) | Pmovmskb(..) | Four(..) | Shuffle(..) | Along(..) => false,
            Vload(..) | Vstore(..) | Vpbroadcastb(..) | Vlanes(..) | Vwords(..) | Vhalves(..) | Vpmovmskb(..) | Vzeroupper => true,
        }
    }
    /// What the CPU must have for it, beyond what every x86-64 CPU has.
    pub fn needs(&self) -> Option<Cpu> {
        match self {
            Vector::Four(..) | Vector::Shuffle(..) | Vector::Along(..) => Some(Cpu::Sha),
            _ => self.wide().then_some(Cpu::Avx2),
        }
    }
}
impl Ins {
    /// Width of the operation, which is the destination's width.
    pub fn width(&self) -> u8 {
        self.dst.width().unwrap()
    }
}

/// What a `cpu` line says that the CPU has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cpu {
    Avx2,
    /// The SHA instructions, and the older ones of SSSE3 that every such CPU has.
    Sha,
}
impl Cpu {
    const ALL: [Cpu; 2] = [Cpu::Avx2, Cpu::Sha];
    /// The word after `cpu`.
    pub fn word(self) -> &'static str {
        match self {
            Cpu::Avx2 => "avx2",
            Cpu::Sha => "sha",
        }
    }
    pub fn here(self) -> bool {
        match self {
            Cpu::Avx2 => std::is_x86_feature_detected!("avx2"),
            Cpu::Sha => std::is_x86_feature_detected!("sha") && std::is_x86_feature_detected!("ssse3"),
        }
    }
}

/// What the instructions that `cpu sha` allows do with the four 32-bit numbers of two xmm registers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Four {
    Add,
    /// The bytes of the first, at the places that the second says.
    Bytes,
    /// Two rounds of SHA-256. Also reads xmm0, which the text names as the third.
    Rounds,
    Msg1,
    Msg2,
}
const FOURS: [(&str, Four); 5] = [("paddd", Four::Add), ("pshufb", Four::Bytes), ("sha256rnds2", Four::Rounds), ("sha256msg1", Four::Msg1), ("sha256msg2", Four::Msg2)];

/// What the instructions with three ymm registers do: most work on the bytes in the same place,
/// `vpaddd` on 32-bit numbers, and `vpshufb` takes the places from its last operand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lanes {
    Eq,
    Or,
    And,
    Xor,
    Add,
    Bytes,
}
const LANES: [(&str, Lanes); 6] = [
    ("vpcmpeqb", Lanes::Eq),
    ("vpor", Lanes::Or),
    ("vpand", Lanes::And),
    ("vpxor", Lanes::Xor),
    ("vpaddd", Lanes::Add),
    ("vpshufb", Lanes::Bytes),
];

/// What the instructions with two ymm registers and a number do with the 32-bit numbers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Words {
    Shl,
    Shr,
    Shuffle,
}
const WORDS: [(&str, Words); 3] = [("vpslld", Words::Shl), ("vpsrld", Words::Shr), ("vpshufd", Words::Shuffle)];

impl Vector {
    /// A register xor itself is 0, whatever it held.
    pub fn zeroing(&self) -> bool {
        matches!(self, Vector::Vlanes(Lanes::Xor, _, a, b) if a == b)
    }
}
/// Instructions on vector registers, the destination first. Every kind of register goes by number:
/// `ymm3` has the number of `xmm3`, which is its lower half.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Vector {
    /// `movdqu` from memory.
    Load(u8, Mem),
    /// `movdqu` to memory.
    Store(Mem, u8),
    /// From a 64-bit register.
    Movq(u8, u8),
    Punpcklqdq(u8, u8),
    Pcmpeqb(u8, u8),
    /// To a 32-bit register.
    Pmovmskb(u8, u8),
    // These three need `cpu sha`.
    Four(Four, u8, u8),
    /// `pshufd`: each number of the first is one of the second.
    Shuffle(u8, u8, u8),
    /// `palignr`: 16 bytes of the 32 that the second and then the first hold, from this one on.
    Along(u8, u8, u8),
    // The rest needs AVX2 and works on all 32 bytes.
    /// `vmovdqu` from memory.
    Vload(u8, Mem),
    /// `vmovdqu` to memory.
    Vstore(Mem, u8),
    /// From the lowest byte of an xmm register.
    Vpbroadcastb(u8, u8),
    Vlanes(Lanes, u8, u8, u8),
    Vwords(Words, u8, u8, u8),
    /// `vperm2i128`: each half of the result is one of the four halves of the two registers.
    Vhalves(u8, u8, u8, u8),
    /// To a 32-bit register.
    Vpmovmskb(u8, u8),
    Vzeroupper,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Ins(Ins),
    Vector(Vector),
    Jcc(Cond, String),
    Jmp(String),
    Push(u8),
    Pop(u8),
    /// `rep movsb` when true, `rep stosb` when false.
    Rep { copy: bool },
    /// `out dx, al` when `write`, else `in al, dx`. `log` belongs to the port that the `mov edx, PORT` on the line above names.
    Port { write: bool, log: u8 },
    Call(String),
    Ret,
    Label(String),
    Loop { name: String, inv: Vec<Clause>, dec: Clause },
    Ghost(Ghost),
}
/// `ghost REGION[IX] = VAL`, which changes one element of a ghost region, or `ghost forall VAR in LO..HI: REGION[VAR] = VAL`,
/// which changes all of them at once. `VAL` speaks of everything as it was before this line. No instruction comes from it.
#[derive(Clone, PartialEq, Debug)]
pub struct Ghost {
    pub all: Option<(String, Expr, Expr)>,
    pub region: String,
    pub ix: Clause,
    pub val: Clause,
}
impl Kind {
    /// What `in` and `out` do with the log of their port: move one byte between al and its next place.
    /// The place then moves on by one.
    pub fn logged(&self) -> Option<(Ins, u8)> {
        let Kind::Port { write, log } = *self else { return None };
        let (al, next) = (Opnd::Reg((crate::model::RAX, 8)), Opnd::Mem(Mem { size: 1, base: log, index: None, disp: 0 }));
        let (dst, src) = if write { (next, al) } else { (al, next) };
        Some((Ins { op: Op::Mov, dst, src }, log))
    }
}
/// The port that `in` and `out` use on the line below this one.
pub fn names_port(k: &Kind) -> Option<u64> {
    match k {
        Kind::Ins(Ins { op: Op::Mov, dst: Opnd::Reg((crate::model::RDX, 32)), src: Opnd::Imm(p) }) => Some(*p),
        _ => None,
    }
}
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub line: usize,
    pub kind: Kind,
}
/// `defs NAME`: definitions that several blocks use. They speak of nothing but their parameters and each other.
#[derive(Clone, Debug)]
pub struct Defs {
    pub name: String,
    pub line: usize,
    pub defs: Vec<Def>,
}
/// A whole file.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub sets: Vec<Defs>,
    pub blocks: Vec<Block>,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub name: String,
    pub line: usize,
    /// What a `trusted` block takes for granted about the device, in words, with the lines. Empty for any other block.
    pub assume: Vec<(String, usize)>,
    pub ins: Vec<Bind>,
    pub outs: Vec<Bind>,
    pub clobber: Vec<u8>,
    pub clobber_flags: bool,
    pub clobber_line: usize,
    pub stack: u64,
    pub stack_line: usize,
    /// The sets that its `use` lines name.
    pub uses: Vec<String>,
    /// What the contract needs from these sets, and then its own.
    pub defs: Vec<Def>,
    /// How many of `defs` come from sets.
    pub shared: usize,
    pub live: Vec<Live>,
    pub need: Vec<Clause>,
    pub seqs: Vec<Seq>,
    pub give: Vec<Clause>,
    pub loose: Vec<Loose>,
    /// `in` names whose contents may not show in the running time, with their lines.
    pub secret: Vec<(String, usize)>,
    /// Results that callers may treat as public although secrets went into them, with their lines.
    pub reveal: Vec<(String, usize)>,
    /// Line of `wipe`: nothing secret stays behind in registers, flags or old stack space.
    pub wipe: Option<usize>,
    /// What the CPU must have, and the line that says so.
    pub cpu: Option<(Cpu, usize)>,
    /// Is there a number longer than 64 bits in a contract line?
    pub long: bool,
    pub body: Vec<Item>,
}
impl Block {
    pub fn trusted(&self) -> bool {
        !self.assume.is_empty()
    }
    pub fn avx2(&self) -> bool {
        self.cpu.is_some_and(|c| c.0 == Cpu::Avx2)
    }
}

const KEYWORDS: [&str; 27] = [
    "MAX", "block", "byte", "clobber", "dec", "def", "dword", "else", "exists", "flags", "forall", "give", "if", "in", "inv", "loop",
    "loose", "old", "qword", "reveal", "secret", "seq", "then", "wipe", "word", "xmmword",
    "ymmword",
];
const CONDS: [(&str, Cond); 10] = [
    ("e", Cond::E),
    ("ne", Cond::Ne),
    ("b", Cond::B),
    ("ae", Cond::Ae),
    ("be", Cond::Be),
    ("a", Cond::A),
    ("l", Cond::L),
    ("ge", Cond::Ge),
    ("le", Cond::Le),
    ("g", Cond::G),
];
const OPS: [(&str, Op); 28] = [
    ("mov", Op::Mov),
    ("movzx", Op::Movzx),
    ("lea", Op::Lea),
    ("bswap", Op::Bswap),
    ("neg", Op::Neg),
    ("not", Op::Not),
    ("add", Op::Add),
    ("sub", Op::Sub),
    ("cmp", Op::Cmp),
    ("adc", Op::Adc),
    ("sbb", Op::Sbb),
    ("and", Op::And),
    ("or", Op::Or),
    ("xor", Op::Xor),
    ("test", Op::Test),
    ("imul", Op::Imul),
    ("bsf", Op::Bsf),
    ("mul", Op::Mul),
    ("div", Op::Div),
    ("shl", Op::Shl),
    ("shr", Op::Shr),
    ("sar", Op::Sar),
    ("rol", Op::Rol),
    ("ror", Op::Ror),
    ("cmove", Op::Cmov(Cond::E)),
    ("cmovne", Op::Cmov(Cond::Ne)),
    ("cmovb", Op::Cmov(Cond::B)),
    ("cmovae", Op::Cmov(Cond::Ae)),
];

pub fn reg(name: &str) -> Option<Reg> {
    const OLD: [&str; 8] = ["ax", "cx", "dx", "bx", "sp", "bp", "si", "di"];
    if let Some(i) = REGS.iter().position(|r| *r == name) {
        return Some((i as u8, 64));
    }
    for (i, r) in OLD.iter().enumerate() {
        let low = if i < 4 { r.replace('x', "l") } else { format!("{r}l") };
        let hit = [(name == format!("e{r}"), 32), (name == *r, 16), (name == low, 8)];
        if let Some((_, w)) = hit.iter().find(|h| h.0) {
            return Some((i as u8, *w));
        }
    }
    for (kind, write) in [("rd", false), ("wr", true)] {
        if let Some(p) = name.strip_prefix(kind).filter(|p| p.len() == 3 && !p.contains(|c: char| c.is_ascii_uppercase() || c == '+')) {
            return Some((log_of(u64::from_str_radix(p, 16).ok()?, write)?, 64));
        }
    }
    if let Some(k) = (GHOSTS..ALL_REGS as u8).find(|r| name.strip_prefix("ghost") == Some((r - GHOSTS).to_string().as_str())) {
        return Some((k, 64));
    }
    for (kind, w) in [("xmm", 128), ("ymm", YMM)] {
        if let Some(n) = name.strip_prefix(kind) {
            let r = (XMM0..LOGS).find(|r| (r - XMM0).to_string() == n)?;
            return Some((r, w));
        }
    }
    let w = match name.chars().last()? {
        'd' => 32,
        'w' => 16,
        'b' => 8,
        _ => return None,
    };
    let i = REGS.iter().position(|r| *r == &name[..name.len() - 1])?;
    (i >= 8).then_some((i as u8, w))
}
pub fn reg_name((r, w): Reg) -> String {
    if r >= GHOSTS {
        return format!("ghost{}", r - GHOSTS);
    }
    if r >= LOGS {
        let (port, write) = port_of(r);
        return format!("{}{port:03x}", if write { "wr" } else { "rd" });
    }
    if r >= XMM0 {
        return format!("{}mm{}", if w == YMM { 'y' } else { 'x' }, r - XMM0);
    }
    let n = REGS[r as usize];
    match (r >= 8, w) {
        (_, 64) => n.into(),
        (true, 32) => format!("{n}d"),
        (true, 16) => format!("{n}w"),
        (true, _) => format!("{n}b"),
        (_, 32) => format!("e{}", &n[1..]),
        (_, 16) => n[1..].into(),
        _ if r < 4 => format!("{}l", &n[1..2]),
        _ => format!("{}l", &n[1..]),
    }
}

// ---- tokens ----

#[derive(Clone, PartialEq, Debug)]
enum Tok {
    Word(String),
    Num(u64),
    Big(Vec<u64>),
    Sym(&'static str),
    Text(String),
}
const SYMS: [&str; 31] = [
    ">>", "=>", "==", "!=", "<=", ">=", "&&", "||", "..", "=", "<", ">", "+", "-", "*", "!", "(", ")", "[", "]", "{", "}",
    ":", ";", ",", "@", "&", "|", "^", "/", "%",
];

struct Line {
    no: usize,
    toks: Vec<Tok>,
    at: usize,
}
type R<X> = Result<X, Diag>;

fn err<X>(line: usize, msg: impl Into<String>) -> R<X> {
    Err(Diag::new("E-PARSE", line, msg))
}

fn lex(no: usize, s: &str) -> R<Line> {
    let mut toks = vec![];
    let mut rest = s.trim_start_matches(' ');
    while let Some(c) = rest.chars().next() {
        let n = if c.is_ascii_alphanumeric() || c == '_' {
            let n = rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len());
            let w = &rest[..n];
            if c.is_ascii_digit() {
                let v = match w.strip_prefix("0x") {
                    Some(h) if !h.starts_with('+') => u64::from_str_radix(h, 16),
                    _ => w.parse(),
                };
                match (v, big(w)) {
                    (Ok(v), _) => toks.push(Tok::Num(v)),
                    (_, Some(v)) => toks.push(Tok::Big(v)),
                    _ => return err(no, format!("`{w}` is not a number; from 2^64 on, write it as `0x..`, with 512 digits at most")),
                }
            } else {
                toks.push(Tok::Word(w.into()));
            }
            n
        } else if c == '"' {
            let Some(n) = rest[1..].find('"') else { return err(no, "this text has no closing `\"`") };
            toks.push(Tok::Text(rest[1..1 + n].into()));
            n + 2
        } else if let Some(y) = SYMS.iter().find(|y| rest.starts_with(**y)) {
            toks.push(Tok::Sym(y));
            y.len()
        } else {
            return err(no, format!("unexpected character {c:?}; there are no comments"));
        };
        rest = rest[n..].trim_start_matches(' ');
    }
    Ok(Line { no, toks, at: 0 })
}

/// A long number in hexadecimal.
fn big(w: &str) -> Option<Vec<u64>> {
    let h = w.strip_prefix("0x")?.trim_start_matches('0').as_bytes();
    let part = |p: &[u8]| std::str::from_utf8(p).ok().filter(|p| !p.starts_with('+')).and_then(|p| u64::from_str_radix(p, 16).ok());
    (17..=512).contains(&h.len()).then(|| h.rchunks(16).map(part).collect())?
}

impl Line {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }
    fn found(&self) -> String {
        match self.peek() {
            None => "end of line".into(),
            Some(Tok::Word(w)) => format!("`{w}`"),
            Some(Tok::Num(n)) => format!("`{n}`"),
            Some(Tok::Big(_)) => "a number from 2^64 on".into(),
            Some(Tok::Sym(s)) => format!("`{s}`"),
            Some(Tok::Text(_)) => "a text".into(),
        }
    }
    fn fail<X>(&self, want: &str) -> R<X> {
        err(self.no, format!("expected {want}, found {}", self.found()))
    }
    fn is(&self, s: &str) -> bool {
        match self.peek() {
            Some(Tok::Sym(x)) => *x == s,
            Some(Tok::Word(x)) => x == s,
            _ => false,
        }
    }
    fn eat(&mut self, s: &str) -> bool {
        let y = self.is(s);
        self.at += y as usize;
        y
    }
    fn want(&mut self, s: &str) -> R<()> {
        if self.eat(s) {
            Ok(())
        } else {
            self.fail(&format!("`{s}`"))
        }
    }
    fn word(&mut self, what: &str) -> R<String> {
        if let Some(Tok::Word(w)) = self.peek() {
            let w = w.clone();
            self.at += 1;
            return Ok(w);
        }
        self.fail(what)
    }
    fn name(&mut self) -> R<String> {
        let w = self.word("a name")?;
        if KEYWORDS.contains(&w.as_str()) || reg(&w).is_some() || w == "rip" {
            return err(self.no, format!("`{w}` is reserved and cannot be a name"));
        }
        Ok(w)
    }
    fn num(&mut self, what: &str) -> R<u64> {
        if let Some(Tok::Num(n)) = self.peek() {
            let n = *n;
            self.at += 1;
            return Ok(n);
        }
        self.fail(what)
    }
    /// A register that an instruction can name.
    fn reg(&mut self) -> R<Reg> {
        let no = self.no;
        match self.reg_or_log()? {
            r if r.0 >= GHOSTS => err(no, format!("`{0}` is no register of the CPU, it only names a ghost region in an `in` line; to change one, write `ghost NAME[i] = VALUE`", reg_name(r))),
            r if r.0 >= LOGS => err(no, format!("`{0}` stands for what went through a port; only `in`, `out`, `inv` and `dec` lines can name it", reg_name(r))),
            r => Ok(r),
        }
    }
    fn reg_or_log(&mut self) -> R<Reg> {
        let w = self.word("a register")?;
        match reg(&w) {
            Some(r) => Ok(r),
            None => err(self.no, format!("`{w}` is not a register")),
        }
    }
    fn end(&self) -> R<()> {
        if self.at == self.toks.len() {
            Ok(())
        } else {
            self.fail("end of line")
        }
    }

    /// After the word `ghost`.
    fn ghost(&mut self) -> R<Ghost> {
        let mut all = None;
        if self.eat("forall") {
            let var = self.name()?;
            self.want("in")?;
            let lo = self.bits()?;
            self.want("..")?;
            all = Some((var, lo, self.bits()?));
            self.want(":")?;
        }
        let region = self.name()?;
        self.want("[")?;
        let ix = Clause { e: self.bits()?, line: self.no };
        self.want("]")?;
        self.want("=")?;
        Ok(Ghost { all, region, ix, val: Clause { e: self.expr()?, line: self.no } })
    }

    // ---- contract expressions, SPEC section 6 ----

    fn expr(&mut self) -> R<Expr> {
        if self.toks.len() > 400 {
            return err(self.no, "line too long");
        }
        let some = self.eat("exists");
        if some || self.eat("forall") {
            let var = self.name()?;
            self.want("in")?;
            let lo = Box::new(self.bits()?);
            self.want("..")?;
            let hi = Box::new(self.bits()?);
            self.want(":")?;
            return Ok(Expr::Forall { some, var, lo, hi, body: Box::new(self.expr()?) });
        }
        if self.eat("if") {
            let c = Box::new(self.or()?);
            self.want("then")?;
            let a = Box::new(self.expr()?);
            self.want("else")?;
            return Ok(Expr::If(c, a, Box::new(self.expr()?)));
        }
        let a = self.or()?;
        if self.eat("=>") {
            return Ok(Expr::Implies(Box::new(a), Box::new(self.expr()?)));
        }
        Ok(a)
    }
    /// One or more, up to the closing bracket.
    fn list<X>(&mut self, one: fn(&mut Line) -> R<X>) -> R<Vec<X>> {
        let mut out = vec![one(self)?];
        while self.eat(",") {
            out.push(one(self)?);
        }
        self.want(")")?;
        Ok(out)
    }
    fn or(&mut self) -> R<Expr> {
        let mut a = self.and()?;
        while self.eat("||") {
            a = Expr::Bin(BinOp::Or, Box::new(a), Box::new(self.and()?));
        }
        Ok(a)
    }
    fn and(&mut self) -> R<Expr> {
        let mut a = self.cmp()?;
        while self.eat("&&") {
            a = Expr::Bin(BinOp::And, Box::new(a), Box::new(self.cmp()?));
        }
        Ok(a)
    }
    fn cmp(&mut self) -> R<Expr> {
        if self.eat("!") {
            return Ok(Expr::Not(Box::new(self.cmp()?)));
        }
        let a = self.bits()?;
        for (o, s) in RELS {
            if self.eat(s) {
                return Ok(Expr::Bin(o, Box::new(a), Box::new(self.bits()?)));
            }
        }
        Ok(a)
    }
    fn bits(&mut self) -> R<Expr> {
        let mut a = self.sum()?;
        let mut first = None;
        while let Some((o, s)) = BITS.iter().find(|b| self.is(b.1)) {
            if first.is_some_and(|f| f != *o) {
                return err(self.no, format!("put brackets around one side of `{s}`; `&`, `|`, `^` and `>>` do not mix without them"));
            }
            first = Some(*o);
            self.at += 1;
            a = Expr::Bin(*o, Box::new(a), Box::new(self.sum()?));
        }
        Ok(a)
    }
    fn sum(&mut self) -> R<Expr> {
        let mut a = self.mul()?;
        loop {
            let o = if self.eat("+") {
                BinOp::Add
            } else if self.eat("-") {
                BinOp::Sub
            } else {
                return Ok(a);
            };
            a = Expr::Bin(o, Box::new(a), Box::new(self.mul()?));
        }
    }
    fn mul(&mut self) -> R<Expr> {
        let mut a = self.atom()?;
        loop {
            let o = if self.eat("*") {
                BinOp::Mul
            } else if self.eat("/") {
                BinOp::Div
            } else if self.eat("%") {
                BinOp::Rem
            } else {
                return Ok(a);
            };
            a = Expr::Bin(o, Box::new(a), Box::new(self.atom()?));
        }
    }
    fn atom(&mut self) -> R<Expr> {
        if self.eat("(") {
            let e = self.expr()?;
            self.want(")")?;
            return Ok(e);
        }
        if let Some(Tok::Num(_)) = self.peek() {
            return Ok(Expr::Num(self.num("")?));
        }
        if let Some(Tok::Big(n)) = self.peek().cloned() {
            self.at += 1;
            return Ok(Expr::Big(n));
        }
        if self.eat("MAX") {
            return Ok(Expr::Max);
        }
        if self.is("if") {
            return err(self.no, "put brackets around `if .. then .. else ..` here");
        }
        let old = self.eat("old");
        if !old {
            if let Some(Tok::Word(w)) = self.peek() {
                if let Some(r) = reg(w) {
                    self.at += 1;
                    if (XMM0..LOGS).contains(&r.0) {
                        return err(self.no, "a contract line cannot name a vector register");
                    }
                    if r.0 >= GHOSTS {
                        return err(self.no, format!("a contract line names a ghost region and not `{}`: `NAME[i]`", reg_name(r)));
                    }
                    return Ok(Expr::Reg(r));
                }
            }
        }
        let n = self.name()?;
        if !old && self.eat("(") {
            return Ok(Expr::Call { name: n, args: self.list(Line::bits)?, is: Box::new(Expr::Max) });
        }
        if old || self.is("[") {
            self.want("[")?;
            let ix = self.bits()?;
            if self.eat("..") {
                let hi = self.bits()?;
                self.want("]")?;
                let count = match (&ix, &hi) {
                    (Expr::Num(lo), Expr::Num(hi)) => hi.saturating_sub(*lo),
                    (_, Expr::Bin(BinOp::Add, a, k)) if **a == ix && matches!(**k, Expr::Num(_)) => {
                        let Expr::Num(k) = **k else { unreachable!() };
                        k
                    }
                    _ => {
                        let at = at_level(&ix, 5);
                        return err(self.no, format!("the length of a range of elements is written out: `{n}[{at}..{at} + 2]`"));
                    }
                };
                return Ok(Expr::Wide { old, region: n, at: Box::new(ix), n: count });
            }
            self.want("]")?;
            return Ok(Expr::Elem { old, region: n, ix: Box::new(ix) });
        }
        Ok(Expr::Name(n))
    }

    // ---- header pieces ----

    fn ty(&mut self) -> R<Ty> {
        if self.eat("&") {
            let mutable = self.eat("mut");
            self.want("[")?;
            let elem = self.int_ty()?;
            self.want(";")?;
            let len = match self.peek() {
                Some(Tok::Num(_)) => Len::Num(self.num("")?),
                _ => Len::Name(self.name()?),
            };
            self.want("]")?;
            return Ok(Ty::Region { mutable, elem: elem / 8, len });
        }
        if self.eat("ptr") {
            return Ok(Ty::Ptr(self.name()?));
        }
        Ok(Ty::Int(self.int_ty()?))
    }
    fn int_ty(&mut self) -> R<u8> {
        let w = self.word("a type")?;
        match w.as_str() {
            "u8" => Ok(8),
            "u16" => Ok(16),
            "u32" => Ok(32),
            "u64" => Ok(64),
            _ => err(self.no, format!("`{w}` is not a type; use u8 u16 u32 u64, &[T; len], &mut [T; len] or ptr REGION")),
        }
    }
    fn seq(&mut self) -> R<Seq> {
        let line = self.no;
        let name = self.name()?;
        let again = |l: &Line, n: &str| if n == name { Ok(()) } else { l.fail(&format!("`{name}` again")) };
        self.want("[")?;
        if self.num("0")? != 0 {
            return err(line, "a sequence starts at index 0");
        }
        self.want("]")?;
        self.want("=")?;
        let first = self.expr()?;
        self.want(",")?;
        again(self, &self.toks.get(self.at).map_or(String::new(), |t| if let Tok::Word(w) = t { w.clone() } else { String::new() }))?;
        self.name()?;
        self.want("[")?;
        let var = self.name()?;
        self.want("+")?;
        if self.num("1")? != 1 {
            return err(line, "each element comes from the one before: `k + 1`");
        }
        self.want("]")?;
        self.want("=")?;
        let step = self.expr()?;
        self.want(",")?;
        if self.name()? != var {
            return err(line, format!("the last part gives the range: `{var} < END`"));
        }
        self.want("<")?;
        let end = self.bits()?;
        Ok(Seq { name, var, first, step, end, size: 1, line })
    }
    fn def(&mut self) -> R<Def> {
        let n = self.name()?;
        let mut params = vec![];
        if self.eat("(") {
            params = self.list(Line::name)?;
        }
        self.want("=")?;
        Ok((n, Clause { e: self.expr()?, line: self.no }, params))
    }
    fn bind(&mut self) -> R<Bind> {
        let reg = self.reg_or_log()?;
        self.want("=")?;
        let name = self.name()?;
        self.want(":")?;
        let ty = self.ty()?;
        Ok(Bind { reg, name, ty, line: self.no })
    }

    // ---- instructions ----

    fn operand(&mut self) -> R<Opnd> {
        let size = match self.peek() {
            Some(Tok::Word(w)) => match w.as_str() {
                "byte" => 1,
                "word" => 2,
                "dword" => 4,
                "qword" => 8,
                _ => 0,
            },
            Some(Tok::Num(_)) => return Ok(Opnd::Imm(self.num("")?)),
            Some(Tok::Sym("-")) => {
                self.at += 1;
                let n = self.num("a number")?;
                if n > 1 << 63 {
                    return err(self.no, "constant below -2^63");
                }
                return Ok(Opnd::Imm(n.wrapping_neg()));
            }
            Some(Tok::Sym("[")) => return err(self.no, "write the size: byte, word, dword or qword before `[`"),
            _ => 0,
        };
        if size == 0 {
            return Ok(Opnd::Reg(self.reg()?));
        }
        self.at += 1;
        self.address(size)
    }
    fn address(&mut self, size: u8) -> R<Opnd> {
        self.want("[")?;
        let base = self.reg64()?;
        let mut m = Mem { size, base, index: None, disp: 0 };
        if self.eat("+") && !matches!(self.peek(), Some(Tok::Num(_))) {
            let i = self.reg64()?;
            let mut s = 1;
            if self.eat("*") {
                s = self.num("2, 4 or 8")?;
                if ![2, 4, 8].contains(&s) {
                    return err(self.no, "scale must be 2, 4 or 8");
                }
            }
            if i == crate::model::RSP {
                return err(self.no, "rsp cannot be an index");
            }
            m.index = Some((i, s as u8));
            if self.is("]") {
                self.at += 1;
                return Ok(Opnd::Mem(m));
            }
            self.want("+")?;
        }
        if let Some(Tok::Num(_)) = self.peek() {
            let d = self.num("")?;
            if d > i32::MAX as u64 {
                return err(self.no, "displacement must be below 2^31");
            }
            m.disp = d as u32;
        }
        self.want("]")?;
        Ok(Opnd::Mem(m))
    }
    fn reg64(&mut self) -> R<u8> {
        let r = self.reg()?;
        if r.1 != 64 {
            return err(self.no, "addresses use 64-bit registers");
        }
        Ok(r.0)
    }
    fn label(&mut self) -> R<String> {
        self.want("@")?;
        self.word("a label name")
    }

    fn reg_or_vector_word(&mut self) -> R<Result<Reg, Mem>> {
        let size = if self.eat("xmmword") {
            16
        } else if self.eat("ymmword") {
            32
        } else {
            return Ok(Ok(self.reg()?));
        };
        match self.address(size)? {
            Opnd::Mem(m) => Ok(Err(m)),
            _ => unreachable!(),
        }
    }
    /// `None` if `m` is not a vector instruction.
    fn vector(&mut self, m: &str) -> R<Option<Vector>> {
        let form = match m {
            "movdqu" => "an xmm register and `xmmword [...]`, in either order",
            "movq" => "an xmm register, then a 64-bit register",
            "punpcklqdq" | "pcmpeqb" | "paddd" | "pshufb" | "sha256msg1" | "sha256msg2" => "two xmm registers",
            "sha256rnds2" => "two xmm registers and then always xmm0",
            "pshufd" => "two xmm registers, the result first, then a number from 0 to 255",
            "palignr" => "two xmm registers, then a number from 1 to 15",
            "pmovmskb" => "a 32-bit register, then an xmm register",
            "vmovdqu" => "a ymm register and `ymmword [...]`, in either order",
            "vpbroadcastb" => "a ymm register, then an xmm register",
            "vpcmpeqb" | "vpor" | "vpand" | "vpxor" | "vpaddd" | "vpshufb" => "three ymm registers, the result first",
            "vpslld" | "vpsrld" => "two ymm registers, the result first, then a number from 1 to 31",
            "vpshufd" => "two ymm registers, the result first, then a number from 0 to 255",
            "vperm2i128" => "three ymm registers, the result first, then `0x` and two digits from 0 to 3",
            "vpmovmskb" => "a 32-bit register, then a ymm register",
            "vzeroupper" => return Ok(Some(Vector::Vzeroupper)),
            _ => return Ok(None),
        };
        let bad = Err(Diag::new("E-INSTR", self.no, format!("`{m}` takes {form}")));
        let a = self.reg_or_vector_word()?;
        self.want(",")?;
        let b = self.reg_or_vector_word()?;
        if let Some((_, op)) = LANES.iter().find(|l| l.0 == m) {
            if !self.eat(",") {
                return bad;
            }
            let (Ok((d, YMM)), Ok((x, YMM)), Ok((y, YMM))) = (a, b, self.reg_or_vector_word()?) else { return bad };
            return Ok(Some(Vector::Vlanes(*op, d, x, y)));
        }
        if let Some((_, op)) = FOURS.iter().find(|l| l.0 == m) {
            let (Ok((d, 128)), Ok((x, 128))) = (a, b) else { return bad };
            if *op == Four::Rounds && !(self.eat(",") && self.reg()? == (XMM0, 128)) {
                return bad;
            }
            return Ok(Some(Vector::Four(*op, d, x)));
        }
        if m == "pshufd" || m == "palignr" {
            let (Ok((d, 128)), Ok((x, 128)), true) = (a, b, self.eat(",")) else { return bad };
            return Ok(Some(match (m, self.num("a number")?) {
                ("pshufd", n @ 0..=255) => Vector::Shuffle(d, x, n as u8),
                ("palignr", n @ 1..=15) => Vector::Along(d, x, n as u8),
                _ => return bad,
            }));
        }
        if let Some((_, op)) = WORDS.iter().find(|l| l.0 == m) {
            let (Ok((d, YMM)), Ok((x, YMM)), true) = (a, b, self.eat(",")) else { return bad };
            let n = self.num("a number")?;
            let fits = if *op == Words::Shuffle { n < 256 } else { 0 < n && n < 32 };
            return if fits { Ok(Some(Vector::Vwords(*op, d, x, n as u8))) } else { bad };
        }
        if m == "vperm2i128" {
            let (Ok((d, YMM)), Ok((x, YMM)), true) = (a, b, self.eat(",")) else { return bad };
            let (Ok((y, YMM)), true) = (self.reg_or_vector_word()?, self.eat(",")) else { return bad };
            // The other bits would clear a half or mean nothing.
            let n = self.num("a number")?;
            return if n & !0x33 == 0 { Ok(Some(Vector::Vhalves(d, x, y, n as u8))) } else { bad };
        }
        Ok(Some(match (m, a, b) {
            ("movdqu", Ok((x, 128)), Err(m)) if m.size == 16 => Vector::Load(x, m),
            ("movdqu", Err(m), Ok((x, 128))) if m.size == 16 => Vector::Store(m, x),
            ("vmovdqu", Ok((y, YMM)), Err(m)) if m.size == 32 => Vector::Vload(y, m),
            ("vmovdqu", Err(m), Ok((y, YMM))) if m.size == 32 => Vector::Vstore(m, y),
            ("vpbroadcastb", Ok((y, YMM)), Ok((x, 128))) => Vector::Vpbroadcastb(y, x),
            ("vpmovmskb", Ok((r, 32)), Ok((y, YMM))) if r != crate::model::RSP => Vector::Vpmovmskb(r, y),
            ("movq", Ok((x, 128)), Ok((r, 64))) if r != crate::model::RSP => Vector::Movq(x, r),
            ("punpcklqdq", Ok((x, 128)), Ok((y, 128))) => Vector::Punpcklqdq(x, y),
            ("pcmpeqb", Ok((x, 128)), Ok((y, 128))) => Vector::Pcmpeqb(x, y),
            ("pmovmskb", Ok((r, 32)), Ok((x, 128))) if r != crate::model::RSP => Vector::Pmovmskb(r, x),
            _ => return bad,
        }))
    }

    fn ins(&mut self) -> R<Kind> {
        let no = self.no;
        let bad = |m: String| Err(Diag::new("E-INSTR", no, m));
        let m = match self.toks.first() {
            Some(Tok::Word(m)) => m.clone(),
            _ => return self.fail("an instruction or label"),
        };
        self.at = 1;
        match m.as_str() {
            "ret" => return Ok(Kind::Ret),
            "jmp" => return Ok(Kind::Jmp(self.label()?)),
            "call" => return Ok(Kind::Call(self.name()?)),
            "push" | "pop" => {
                let r = self.reg()?;
                if r.1 != 64 || r.0 == crate::model::RSP {
                    return bad(format!("`{m}` takes a 64-bit register other than rsp"));
                }
                return Ok(if m == "push" { Kind::Push(r.0) } else { Kind::Pop(r.0) });
            }
            "in" | "out" => {
                let write = m == "out";
                let want = if write { ["dx", "al"] } else { ["al", "dx"] };
                if !(self.eat(want[0]) && self.eat(",") && self.eat(want[1])) {
                    return bad(format!("`{m}` has one form: `{m} {}, {}`", want[0], want[1]));
                }
                // `block` fills in the log, since the port is on the line above.
                return Ok(Kind::Port { write, log: LOGS });
            }
            "rep" => {
                let copy = match self.toks.get(1) {
                    Some(Tok::Word(w)) if w == "movsb" => true,
                    Some(Tok::Word(w)) if w == "stosb" => false,
                    _ => return bad("`rep` stands only before `movsb` or `stosb`".into()),
                };
                self.at = 2;
                return Ok(Kind::Rep { copy });
            }
            _ => {}
        }
        if let Some(c) = CONDS.iter().find(|c| m.strip_prefix('j') == Some(c.0)) {
            return Ok(Kind::Jcc(c.1, self.label()?));
        }
        if let Some(v) = self.vector(&m)? {
            return Ok(Kind::Vector(v));
        }
        let Some(op) = OPS.iter().find(|o| o.0 == m).map(|o| o.1) else {
            return bad(format!("`{m}` is not a Tenon instruction"));
        };
        if self.toks.iter().any(|t| matches!(t, Tok::Word(w) if reg(w).is_some_and(|r| (XMM0..LOGS).contains(&r.0)))) {
            return bad(format!("`{m}` does not take vector registers; see `tenon help vectors`"));
        }
        for t in &self.toks {
            if matches!(t, Tok::Word(w) if ["ah", "bh", "ch", "dh"].contains(&w.as_str())) {
                return bad("ah, bh, ch and dh do not exist in Tenon".into());
            }
        }
        if op.unary() || matches!(op, Op::Mul | Op::Div) {
            let r = self.reg()?;
            let wide = r.1 == 64 || (op == Op::Bswap && r.1 == 32) || matches!(op, Op::Neg | Op::Not);
            if !wide {
                return bad(format!("`{m}` takes a {}64-bit register", if op == Op::Bswap { "32- or " } else { "" }));
            }
            let dst = if matches!(op, Op::Mul | Op::Div) { (crate::model::RAX, 64) } else { r };
            return Ok(Kind::Ins(Ins { op, dst: Opnd::Reg(dst), src: Opnd::Reg(r) }));
        }
        if op == Op::Lea {
            let dst = Opnd::Reg(self.reg()?);
            self.want(",")?;
            let src = self.address(8)?;
            if dst.width() != Some(64) {
                return bad("lea takes a 64-bit register".into());
            }
            return Ok(Kind::Ins(Ins { op, dst, src }));
        }
        let dst = self.operand()?;
        self.want(",")?;
        let mut src = self.operand()?;
        let bad = |m: &str| Err(Diag::new("E-INSTR", no, m));
        let Some(w) = dst.width() else { return bad("the destination cannot be a constant") };
        if let (Opnd::Mem(_), Opnd::Mem(_)) = (dst, src) {
            return bad("at most one memory operand");
        }
        if op == Op::Movzx {
            return match (dst, src.width()) {
                (Opnd::Reg((_, 32)), Some(8 | 16)) => Ok(Kind::Ins(Ins { op, dst, src })),
                _ => bad("movzx takes a 32-bit register, then an 8- or 16-bit register or memory operand"),
            };
        }
        if op == Op::Test && matches!(src, Opnd::Mem(_)) {
            return bad("test has no `r, m` form; swap the operands");
        }
        if op == Op::Bsf {
            return match (dst, src) {
                (Opnd::Reg((_, w @ (32 | 64))), Opnd::Reg((_, v))) if v == w => Ok(Kind::Ins(Ins { op, dst, src })),
                _ => bad("bsf takes two 32-bit or two 64-bit registers"),
            };
        }
        if op.shifts() {
            return match (dst, src) {
                (Opnd::Reg(_), Opnd::Imm(k)) if 0 < k && k < w as u64 => Ok(Kind::Ins(Ins { op, dst, src })),
                _ => bad("shifts and rotates take a register and a constant from 1 to its width minus 1"),
            };
        }
        if matches!(op, Op::Adc | Op::Sbb | Op::Imul | Op::Cmov(_)) && matches!(dst, Opnd::Mem(_)) {
            return bad("this instruction has no form that writes memory");
        }
        if matches!(op, Op::Imul | Op::Cmov(_)) && (w != 64 || matches!(src, Opnd::Imm(_))) {
            return bad("this instruction takes 64-bit registers and no constant");
        }
        if matches!((op, src), (Op::Cmov(_), Opnd::Mem(_))) {
            return bad("cmov takes two registers; load the value first");
        }
        match &mut src {
            Opnd::Imm(v) => {
                let signed = *v as i64;
                let fits = match w {
                    64 if op == Op::Mov && matches!(dst, Opnd::Reg(_)) => true,
                    64 => i32::try_from(signed).is_ok(),
                    _ => *v <= mask(w) || (signed < 0 && signed >= -(1i64 << (w - 1))),
                };
                if !fits {
                    return bad("constant does not fit; 64-bit forms sign-extend 32 bits, only `mov r64, i` takes 64");
                }
                *v &= mask(w);
            }
            s => {
                if s.width() != Some(w) {
                    return bad("operands must have the same width");
                }
            }
        }
        Ok(Kind::Ins(Ins { op, dst, src }))
    }
}

const RELS: [(BinOp, &str); 6] = [
    (BinOp::Eq, "=="),
    (BinOp::Ne, "!="),
    (BinOp::Le, "<="),
    (BinOp::Ge, ">="),
    (BinOp::Lt, "<"),
    (BinOp::Gt, ">"),
];

const BITS: [(BinOp, &str); 4] = [(BinOp::BitAnd, "&"), (BinOp::BitOr, "|"), (BinOp::BitXor, "^"), (BinOp::Shr, ">>")];

/// The blocks of a file, each with its full meaning. Stops at the first error.
pub fn parse(src: &str) -> R<Vec<Block>> {
    match read(src, &[])?.blocks {
        b if b.is_empty() => err(1, "no blocks"),
        b => Ok(b),
    }
}
/// Read a file, or a part of one. `others` are the sets in the rest of the file.
pub fn read(src: &str, others: &[Defs]) -> R<Source> {
    let mut lines = vec![];
    for (i, l) in src.lines().enumerate() {
        let l = lex(i + 1, l)?;
        if !l.toks.is_empty() {
            lines.push(l);
        }
    }
    // The sets first, wherever they stand.
    let (mut sets, mut rest): (Vec<Defs>, Vec<Line>) = (vec![], vec![]);
    let mut it = lines.into_iter().peekable();
    while let Some(mut l) = it.next() {
        if !l.eat("defs") {
            rest.push(l);
            continue;
        }
        let mut set = Defs { name: l.name()?, line: l.no, defs: vec![] };
        l.end()?;
        while let Some(mut l) = it.next_if(|l| l.is("def")) {
            l.eat("def");
            set.defs.push(l.def()?);
            l.end()?;
        }
        if set.defs.is_empty() {
            return err(set.line, "a set needs at least one `def` line");
        }
        if sets.iter().any(|s| s.name == set.name) {
            return err(set.line, format!("`{}` is defined twice", set.name));
        }
        // A block that has nothing else shows whether they can stand alone.
        let mut alone = Block { defs: set.defs.clone(), ..Block::empty(set.name.clone(), set.line) };
        write_out(&mut alone)?;
        crate::contract::resolve(&alone)?;
        sets.push(set);
    }
    let known: Vec<&Defs> = sets.iter().chain(others.iter().filter(|o| !sets.iter().any(|s| s.name == o.name))).collect();
    let mut it = rest.into_iter().peekable();
    let mut blocks: Vec<Block> = vec![];
    while it.peek().is_some() {
        let b = block(&mut it, &known)?;
        if blocks.iter().any(|o| o.name == b.name) || known.iter().any(|s| s.name == b.name) {
            return err(b.line, format!("`{}` is defined twice", b.name));
        }
        blocks.push(b);
    }
    if sets.is_empty() && blocks.is_empty() {
        return err(1, "no blocks");
    }
    Ok(Source { sets, blocks })
}

impl Block {
    fn empty(name: String, line: usize) -> Block {
        Block {
            name,
            line,
            assume: vec![],
            ins: vec![],
            outs: vec![],
            clobber: vec![],
            clobber_flags: false,
            clobber_line: 0,
            stack: 0,
            stack_line: 0,
            uses: vec![],
            defs: vec![],
            shared: 0,
            live: vec![],
            need: vec![],
            seqs: vec![],
            give: vec![],
            loose: vec![],
            secret: vec![],
            reveal: vec![],
            wipe: None,
            long: false,
            cpu: None,
            body: vec![],
        }
    }
}

fn block(it: &mut std::iter::Peekable<std::vec::IntoIter<Line>>, sets: &[&Defs]) -> R<Block> {
    let mut l = it.next().unwrap();
    let trusted = l.eat("trusted");
    l.want("block")?;
    let mut b = Block::empty(l.name()?, l.no);
    l.end()?;
    let (mut last, mut uses) = (l.no, vec![]);
    let eof = |last| Diag::new("E-PARSE", last, format!("block `{}` is not finished", b.name.clone()));
    let eof_err = eof(last);
    loop {
        let mut l = it.next().ok_or(eof_err.clone())?;
        last = l.no;
        if l.eat("{") {
            l.end()?;
            break;
        }
        let k = l.word("a header line or `{`")?;
        match k.as_str() {
            "assume" => {
                let Some(Tok::Text(t)) = l.peek().cloned() else { return l.fail("a text in quotes") };
                l.at += 1;
                if t.trim() != t || t.len() < 10 || !t.chars().all(|c| (' '..='~').contains(&c)) || b.assume.iter().any(|a| a.0 == t) {
                    return err(l.no, "say in a few plain words what is taken for granted about the device, each thing once");
                }
                b.assume.push((t, l.no));
            }
            "in" => b.ins.push(l.bind()?),
            "out" => b.outs.push(l.bind()?),
            "clobber" => {
                if b.clobber_line != 0 {
                    return err(l.no, "second `clobber` line");
                }
                b.clobber_line = l.no;
                if !l.eat("none") {
                    loop {
                        if l.eat("flags") {
                            b.clobber_flags = true;
                        } else {
                            let r = l.reg()?;
                            if r.1 == YMM {
                                let m = format!("clobber lists `{}`, which stands for all of `{}`", reg_name((r.0, 128)), reg_name(r));
                                return err(l.no, m);
                            }
                            if r.1 < 64 {
                                return err(l.no, format!("clobber uses 64-bit names: `{}`", reg_name((r.0, 64))));
                            }
                            if r.0 == crate::model::RSP || b.clobber.contains(&r.0) {
                                return err(l.no, format!("`{}` cannot be listed here", reg_name(r)));
                            }
                            b.clobber.push(r.0);
                        }
                        if !l.eat(",") {
                            break;
                        }
                    }
                }
            }
            "stack" => {
                if b.stack_line != 0 {
                    return err(l.no, "second `stack` line");
                }
                b.stack_line = l.no;
                b.stack = l.num("a number of bytes")?;
            }
            "cpu" if b.cpu.is_none() => {
                let Some(c) = Cpu::ALL.into_iter().find(|c| l.eat(c.word())) else {
                    return l.fail("`avx2` or `sha`");
                };
                b.cpu = Some((c, l.no));
            }
            "def" => b.defs.push(l.def()?),
            "use" => {
                let n = l.name()?;
                if !sets.iter().any(|s| s.name == n) {
                    return err(l.no, format!("there is no `defs {n}` in this file"));
                }
                if b.uses.contains(&n) {
                    return err(l.no, format!("second `use {n}`"));
                }
                b.uses.push(n);
                uses.push(l.no);
            }
            "live" => {
                let region = l.name()?;
                l.want("[")?;
                let var = l.name()?;
                l.want("]")?;
                l.want(":")?;
                b.live.push(Live { region, var, rule: l.expr()?, line: l.no });
            }
            "need" => b.need.push(Clause { e: l.expr()?, line: l.no }),
            "seq" => b.seqs.push(l.seq()?),
            "give" => b.give.push(Clause { e: l.expr()?, line: l.no }),
            "secret" => b.secret.push((l.name()?, l.no)),
            "reveal" => b.reveal.push((l.name()?, l.no)),
            "wipe" if b.wipe.is_none() => b.wipe = Some(l.no),
            "loose" => {
                let name = l.name()?;
                let mut range = None;
                if l.eat("[") {
                    let lo = l.bits()?;
                    l.want("..")?;
                    range = Some((lo, l.bits()?));
                    l.want("]")?;
                }
                b.loose.push(Loose { name, range, line: l.no });
            }
            _ => return err(l.no, format!("`{k}` does not start a header line")),
        }
        l.end()?;
    }
    if b.clobber_line == 0 || b.stack_line == 0 || b.give.is_empty() {
        return err(last, "the header needs `clobber`, `stack` and at least one `give`");
    }
    if trusted && b.assume.is_empty() {
        return Err(Diag::new("E-TRUSTED", b.line, "a trusted block must say what it takes for granted about the device: `assume \"..\"`"));
    }
    if let (false, Some((_, line))) = (trusted, b.assume.first()) {
        return Err(Diag::new("E-TRUSTED", *line, "only a `trusted block` can take something for granted"));
    }
    loop {
        let mut l = it.next().ok_or(eof_err.clone())?;
        let line = l.no;
        if l.eat("}") {
            l.end()?;
            share(&mut b, sets, &uses)?;
            write_out(&mut b)?;
            return Ok(b);
        }
        let kind = if l.is("@") {
            let n = l.label()?;
            l.want(":")?;
            Kind::Label(n)
        } else if l.eat("loop") {
            let name = l.label()?;
            l.end()?;
            let mut inv = vec![];
            loop {
                l = it.next().ok_or(eof_err.clone())?;
                if l.eat("inv") {
                    inv.push(Clause { e: l.expr()?, line: l.no });
                    l.end()?;
                } else if l.eat("dec") {
                    break;
                } else {
                    return l.fail("`inv` or `dec` after `loop`");
                }
            }
            if inv.is_empty() {
                return err(l.no, "a loop needs at least one `inv`");
            }
            Kind::Loop { name, inv, dec: Clause { e: l.expr()?, line: l.no } }
        } else if l.eat("ghost") {
            Kind::Ghost(l.ghost()?)
        } else {
            match l.ins()? {
                Kind::Port { write, .. } => {
                    let port = b.body.last().and_then(|i: &Item| names_port(&i.kind));
                    let Some(log) = port.and_then(|p| log_of(p, write)) else {
                        let (a, z) = (crate::model::PORTS.start, crate::model::PORTS.end - 1);
                        let m = format!("the line above must be `mov edx, PORT` with a port from {a:#x} to {z:#x}, written as a number");
                        return Err(Diag::new("E-PORT", line, m));
                    };
                    Kind::Port { write, log }
                }
                k => k,
            }
        };
        l.end()?;
        b.body.push(Item { line, kind });
    }
}

// ---- `use` ----

/// Put before the block's own `def`s what its lines need from the sets, in the order of the sets. What they do not need
/// stays out, so that a set can grow without a change to any contract. `lines` are those of the `use` lines.
fn share(b: &mut Block, sets: &[&Defs], lines: &[usize]) -> R<()> {
    let mut needed: Vec<String> = vec![];
    b.defs.iter_mut().for_each(|d| needs(&mut d.1.e, &d.2, &mut needed));
    let mut seqs = std::mem::take(&mut b.seqs);
    for q in &mut seqs {
        let var = [q.var.clone()];
        [&mut q.first, &mut q.step, &mut q.end].into_iter().for_each(|e| needs(e, &var, &mut needed));
    }
    contract_lines(b).into_iter().for_each(|l| needs(l.0, &[], &mut needed));
    b.seqs = seqs;
    let used: Vec<(&&Defs, usize)> = sets.iter().filter_map(|s| Some((s, lines[b.uses.iter().position(|u| *u == s.name)?]))).collect();
    b.uses = used.iter().map(|s| s.0.name.clone()).collect();
    let own: Vec<String> = b.ins.iter().chain(&b.outs).map(|x| &x.name).chain(b.defs.iter().map(|d| &d.0)).chain(b.seqs.iter().map(|q| &q.name)).cloned().collect();
    let mut found: Vec<Def> = vec![];
    for (set, line) in used.into_iter().rev() {
        let before = found.len();
        // Each can need the ones above it.
        for (n, c, params) in set.defs.iter().rev() {
            if own.contains(n) || found.iter().any(|d| d.0 == *n) {
                return err(line, format!("`{n}` of `{}` is also defined elsewhere in what this block sees", set.name));
            }
            if needed.contains(n) {
                let mut e = c.e.clone();
                needs(&mut e, params, &mut needed);
                found.push((n.clone(), Clause { e, line }, params.clone()));
            }
        }
        if found.len() == before {
            return err(line, format!("no line here needs `{}`; leave this line out", set.name));
        }
    }
    found.reverse();
    let taken: Vec<String> = found.iter().map(|d| d.0.clone()).chain(own).collect();
    found.iter_mut().for_each(|d| aside(&mut d.1.e, &mut d.2, &taken));
    b.shared = found.len();
    b.defs.splice(0..0, found);
    Ok(())
}
/// The names that the line speaks of and does not make itself: not its parameters, and not the variable of a `forall`.
fn needs(e: &mut Expr, own: &[String], out: &mut Vec<String>) {
    match e {
        Expr::Name(n) if own.contains(n) => {}
        Expr::Name(n) | Expr::Call { name: n, .. } => out.push(n.clone()),
        Expr::Forall { var, lo, hi, body, .. } => {
            let inside = [own, &[var.clone()]].concat();
            [(lo, own), (hi, own), (body, &inside)].into_iter().for_each(|(x, own)| needs(x, own, out));
            return;
        }
        _ => {}
    }
    parts(e).into_iter().for_each(|x| needs(x, own, out));
}
/// All names in the line.
fn names(e: &mut Expr, out: &mut Vec<String>) {
    if let Expr::Name(n) | Expr::Call { name: n, .. } = e {
        out.push(n.clone());
    }
    parts(e).into_iter().for_each(|x| names(x, out));
}
/// Give parameters another name where the block has one that is the same.
fn aside(e: &mut Expr, params: &mut [String], own: &[String]) {
    let mut seen = params.to_vec();
    names(e, &mut seen);
    for p in params.iter_mut().filter(|p| own.contains(p)) {
        let new = (2..).map(|k| format!("{p}{k}")).find(|n| !own.contains(n) && !seen.contains(n) && reg(n).is_none()).unwrap();
        seen.push(new.clone());
        rename(e, p, &new);
        *p = new;
    }
}
fn rename(e: &mut Expr, old: &str, new: &str) {
    match e {
        Expr::Name(n) if n == old => *n = new.into(),
        _ => parts(e).into_iter().for_each(|x| rename(x, old, new)),
    }
}

// ---- `def` with parameters ----

/// The most pieces that one line may have once every `def` in it is written out.
const PIECES: usize = 4000;

/// Every contract line but the `def`s.
fn contract_lines(b: &mut Block) -> Vec<(&mut Expr, usize)> {
    let mut all: Vec<(&mut Expr, usize)> = b.live.iter_mut().map(|l| (&mut l.rule, l.line)).collect();
    all.extend(b.seqs.iter_mut().flat_map(|q| [(&mut q.first, q.line), (&mut q.step, q.line), (&mut q.end, q.line)]));
    all.extend(b.loose.iter_mut().flat_map(|l| l.range.iter_mut().flat_map(|(lo, hi)| [lo, hi]).map(|e| (e, l.line))));
    let loops = b.body.iter_mut().map(|i| match &mut i.kind {
        Kind::Loop { inv, dec, .. } => inv.iter_mut().chain([dec]).collect(),
        Kind::Ghost(g) => vec![&mut g.ix, &mut g.val],
        _ => vec![],
    });
    all.extend(b.need.iter_mut().chain(&mut b.give).chain(loops.flatten()).map(|c| (&mut c.e, c.line)));
    all
}
/// Write out each use of a `def` with parameters. After this, no line is read without its meaning.
fn write_out(b: &mut Block) -> R<()> {
    // Each with its size.
    let mut defs = vec![];
    for (n, mut c, params) in std::mem::take(&mut b.defs) {
        let size = fill(&mut c.e, &defs, c.line)?;
        defs.push(((n, c, params), size));
    }
    for (e, line) in contract_lines(b) {
        fill(e, &defs, line)?;
    }
    b.defs = defs.into_iter().map(|d| d.0).collect();
    b.long = b.defs.iter_mut().any(|d| has_long(&mut d.1.e)) || contract_lines(b).into_iter().any(|l| has_long(l.0));
    // An element is as long as the longest of its two definitions, and the second may speak of elements themselves.
    for k in 0..b.seqs.len() {
        for last in [false, false, true] {
            let q = &b.seqs[k];
            let n = [&q.first, &q.step].map(|e| crate::contract::length(b, e)).into_iter().max().unwrap();
            if n == q.size {
                break;
            }
            if last {
                return err(q.line, format!("each element of `{0}` would be longer than the one before; end the step with `% P`", q.name));
            }
            b.seqs[k].size = n;
        }
    }
    Ok(())
}
fn fill(e: &mut Expr, defs: &[(Def, usize)], line: usize) -> R<usize> {
    fill_in(e, defs, line)?;
    match size(e, defs) {
        n if n <= PIECES => Ok(n),
        _ => too_long(line),
    }
}
fn too_long<X>(line: usize) -> R<X> {
    err(line, format!("with every `def` written out, this line has more than {PIECES} pieces"))
}
fn fill_in(e: &mut Expr, defs: &[(Def, usize)], line: usize) -> R<()> {
    let Expr::Call { name, args, is } = e else {
        return parts(e).into_iter().try_for_each(|x| fill_in(x, defs, line));
    };
    args.iter_mut().try_for_each(|a| fill_in(a, defs, line))?;
    let Some(((_, c, params), _)) = defs.iter().find(|d| d.0 .0 == *name) else {
        return err(line, format!("`{name}(..)`: no `def` above has this name"));
    };
    if params.len() != args.len() {
        return err(line, format!("`{name}` takes {} arguments, not {}", params.len(), args.len()));
    }
    // Straight from what the arguments mean: copying the uses inside them first would double the work at each level.
    let mut left = PIECES;
    let mean = |e: &Expr, with: &[(&String, Expr)], left: &mut usize| meaning(e, with, left).map_or_else(|| too_long(line), Ok);
    let args = args.iter().map(|a| mean(a, &[], &mut left)).collect::<R<Vec<Expr>>>()?;
    let with: Vec<(&String, Expr)> = params.iter().zip(args).collect();
    **is = mean(&c.e, &with, &mut PIECES.clone())?;
    Ok(())
}
/// The text with every use written out, and the arguments in place of the parameters. None if that takes too many pieces.
fn meaning(e: &Expr, with: &[(&String, Expr)], left: &mut usize) -> Option<Expr> {
    if let Expr::Call { is, .. } = e {
        return meaning(is, with, left);
    }
    if let Some((_, a)) = with.iter().find(|w| matches!(e, Expr::Name(n) if n == w.0)) {
        return meaning(a, &[], left);
    }
    *left = left.checked_sub(1)?;
    let mut m = |x: &Expr| meaning(x, with, left).map(Box::new);
    Some(match e {
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Name(_) | Expr::Reg(_) | Expr::Call { .. } => e.clone(),
        Expr::Wide { old, region, at, n } => Expr::Wide { old: *old, region: region.clone(), at: m(at)?, n: *n },
        Expr::Elem { old, region, ix } => Expr::Elem { old: *old, region: region.clone(), ix: m(ix)? },
        Expr::Not(x) => Expr::Not(m(x)?),
        Expr::Bin(o, x, y) => Expr::Bin(*o, m(x)?, m(y)?),
        Expr::Implies(x, y) => Expr::Implies(m(x)?, m(y)?),
        Expr::If(x, y, z) => Expr::If(m(x)?, m(y)?, m(z)?),
        Expr::Forall { some, var, lo, hi, body } => Expr::Forall { some: *some, var: var.clone(), lo: m(lo)?, hi: m(hi)?, body: m(body)? },
    })
}
/// How many names, numbers and operators the line has, with the `def`s in it written out.
fn size(e: &mut Expr, defs: &[(Def, usize)]) -> usize {
    match e {
        Expr::Name(n) => defs.iter().find(|d| d.0 .0 == *n).map_or(1, |d| d.1),
        Expr::Call { is, .. } => size(is, defs),
        _ => parts(e).into_iter().fold(1, |n, x| n.saturating_add(size(x, defs))),
    }
}
fn has_long(e: &mut Expr) -> bool {
    matches!(e, Expr::Big(_) | Expr::Wide { .. }) || parts(e).into_iter().any(has_long)
}
fn parts(e: &mut Expr) -> Vec<&mut Expr> {
    match e {
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Name(_) | Expr::Reg(_) => vec![],
        Expr::Elem { ix: x, .. } | Expr::Wide { at: x, .. } | Expr::Not(x) => vec![x],
        Expr::Bin(_, x, y) | Expr::Implies(x, y) => vec![x, y],
        Expr::If(x, y, z) => vec![x, y, z],
        Expr::Forall { lo, hi, body, .. } => vec![lo, hi, body],
        Expr::Call { args, is, .. } => args.iter_mut().chain([&mut **is]).collect(),
    }
}

// ---- canonical text ----

fn num(v: u64) -> String {
    if v < 65536 {
        v.to_string()
    } else {
        format!("{v:#x}")
    }
}

fn level(e: &Expr) -> u8 {
    match e {
        Expr::Forall { .. } | Expr::Implies(..) | Expr::If(..) => 0,
        Expr::Not(_) => 3,
        Expr::Bin(o, ..) => match o {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shr => 4,
            BinOp::Add | BinOp::Sub => 5,
            BinOp::Mul | BinOp::Div | BinOp::Rem => 6,
            _ => 3,
        },
        _ => 7,
    }
}
fn at_level(e: &Expr, min: u8) -> String {
    if level(e) < min {
        format!("({})", print_expr(e))
    } else {
        print_expr(e)
    }
}
pub fn print_expr(e: &Expr) -> String {
    match e {
        Expr::Num(n) => num(*n),
        Expr::Big(n) => {
            let (last, rest) = n.split_last().unwrap();
            rest.iter().rev().fold(format!("{last:#x}"), |s, d| s + &format!("{d:016x}"))
        }
        Expr::Max => "MAX".into(),
        Expr::Name(n) => n.clone(),
        Expr::Reg(r) => reg_name(*r),
        Expr::Call { name, args, .. } => {
            format!("{name}({})", args.iter().map(|a| at_level(a, 4)).collect::<Vec<_>>().join(", "))
        }
        Expr::Elem { old, region, ix } => {
            format!("{}{region}[{}]", if *old { "old " } else { "" }, at_level(ix, 4))
        }
        Expr::Wide { old, region, at, n } => {
            let end = match **at {
                Expr::Num(lo) => num(lo.saturating_add(*n)),
                _ => format!("{} + {}", at_level(at, 5), num(*n)),
            };
            format!("{}{region}[{}..{end}]", if *old { "old " } else { "" }, at_level(at, 4))
        }
        Expr::If(c, a, b) => format!("if {} then {} else {}", at_level(c, 1), at_level(a, 1), print_expr(b)),
        Expr::Not(a) => format!("!{}", at_level(a, 3)),
        Expr::Implies(a, b) => format!("{} => {}", at_level(a, 1), print_expr(b)),
        Expr::Forall { some, var, lo, hi, body } => {
            let word = if *some { "exists" } else { "forall" };
            format!("{word} {var} in {}..{}: {}", at_level(lo, 4), at_level(hi, 4), print_expr(body))
        }
        Expr::Bin(o, a, b) => {
            let (s, l, r) = match o {
                BinOp::Or => ("||", 1, 2),
                BinOp::And => ("&&", 2, 3),
                BinOp::Add => ("+", 5, 6),
                BinOp::Sub => ("-", 5, 6),
                BinOp::Mul => ("*", 6, 7),
                BinOp::Div => ("/", 6, 7),
                BinOp::Rem => ("%", 6, 7),
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shr => {
                    let chain = matches!(&**a, Expr::Bin(p, ..) if p == o);
                    (BITS.iter().find(|r| r.0 == *o).unwrap().1, if chain { 4 } else { 5 }, 5)
                }
                o => (RELS.iter().find(|r| r.0 == *o).unwrap().1, 4, 4),
            };
            format!("{} {s} {}", at_level(a, l), at_level(b, r))
        }
    }
}
fn print_opnd(o: &Opnd, w: u8) -> String {
    match o {
        Opnd::Reg(r) => reg_name(*r),
        Opnd::Imm(v) => {
            let neg = (mask(w) - v).wrapping_add(1);
            if w >= 32 && neg != 0 && neg <= 32768 {
                format!("-{neg}")
            } else {
                num(*v)
            }
        }
        Opnd::Mem(m) => {
            let size = ["byte", "word", "dword", "qword"][m.size.trailing_zeros() as usize];
            format!("{size} {}", print_address(m))
        }
    }
}
fn print_address(m: &Mem) -> String {
    let mut s = format!("[{}", REGS[m.base as usize]);
    if let Some((i, k)) = m.index {
        s += &format!(" + {}", REGS[i as usize]);
        if k > 1 {
            s += &format!("*{k}");
        }
    }
    if m.disp > 0 {
        s += &format!(" + {}", num(m.disp as u64));
    }
    s + "]"
}
pub fn print_ins(i: &Ins) -> String {
    let m = OPS.iter().find(|o| o.1 == i.op).unwrap().0;
    let w = i.width();
    match (i.op, &i.src) {
        (Op::Lea, Opnd::Mem(a)) => format!("{m} {}, {}", print_opnd(&i.dst, w), print_address(a)),
        (op, src) if op.unary() || matches!(op, Op::Mul | Op::Div) => format!("{m} {}", print_opnd(src, w)),
        (_, src) => format!("{m} {}, {}", print_opnd(&i.dst, w), print_opnd(src, w)),
    }
}
fn print_vector(v: &Vector) -> String {
    let x = |r: &u8| reg_name((*r, 128));
    let y = |r: &u8| reg_name((*r, YMM));
    match v {
        Vector::Load(d, m) => format!("movdqu {}, xmmword {}", x(d), print_address(m)),
        Vector::Store(m, s) => format!("movdqu xmmword {}, {}", print_address(m), x(s)),
        Vector::Movq(d, s) => format!("movq {}, {}", x(d), reg_name((*s, 64))),
        Vector::Punpcklqdq(d, s) => format!("punpcklqdq {}, {}", x(d), x(s)),
        Vector::Pcmpeqb(d, s) => format!("pcmpeqb {}, {}", x(d), x(s)),
        Vector::Pmovmskb(d, s) => format!("pmovmskb {}, {}", reg_name((*d, 32)), x(s)),
        Vector::Four(op, d, s) => {
            let m = FOURS.iter().find(|l| l.1 == *op).unwrap().0;
            format!("{m} {}, {}{}", x(d), x(s), if *op == Four::Rounds { ", xmm0" } else { "" })
        }
        Vector::Shuffle(d, s, n) => format!("pshufd {}, {}, 0x{n:02x}", x(d), x(s)),
        Vector::Along(d, s, n) => format!("palignr {}, {}, {n}", x(d), x(s)),
        Vector::Vload(d, m) => format!("vmovdqu {}, ymmword {}", y(d), print_address(m)),
        Vector::Vstore(m, s) => format!("vmovdqu ymmword {}, {}", print_address(m), y(s)),
        Vector::Vpbroadcastb(d, s) => format!("vpbroadcastb {}, {}", y(d), x(s)),
        Vector::Vlanes(op, d, a, b) => {
            let m = LANES.iter().find(|l| l.1 == *op).unwrap().0;
            format!("{m} {}, {}, {}", y(d), y(a), y(b))
        }
        Vector::Vwords(op, d, a, n) => {
            let m = WORDS.iter().find(|l| l.1 == *op).unwrap().0;
            let n = if *op == Words::Shuffle { format!("0x{n:02x}") } else { n.to_string() };
            format!("{m} {}, {}, {n}", y(d), y(a))
        }
        Vector::Vhalves(d, a, b, n) => format!("vperm2i128 {}, {}, {}, 0x{n:02x}", y(d), y(a), y(b)),
        Vector::Vpmovmskb(d, s) => format!("vpmovmskb {}, {}", reg_name((*d, 32)), y(s)),
        Vector::Vzeroupper => "vzeroupper".into(),
    }
}
pub fn print_kind(k: &Kind) -> String {
    match k {
        Kind::Vector(v) => print_vector(v),
        Kind::Ins(i) => print_ins(i),
        Kind::Jcc(c, l) => format!("j{} @{l}", CONDS.iter().find(|x| x.1 == *c).unwrap().0),
        Kind::Jmp(l) => format!("jmp @{l}"),
        Kind::Push(r) => format!("push {}", REGS[*r as usize]),
        Kind::Pop(r) => format!("pop {}", REGS[*r as usize]),
        Kind::Rep { copy } => format!("rep {}", if *copy { "movsb" } else { "stosb" }),
        Kind::Port { write, .. } => (if *write { "out dx, al" } else { "in al, dx" }).into(),
        Kind::Call(n) => format!("call {n}"),
        Kind::Ret => "ret".into(),
        Kind::Label(n) => format!("@{n}:"),
        Kind::Loop { name, .. } => format!("loop @{name}"),
        Kind::Ghost(g) => print_ghost(g),
    }
}
fn print_ghost(g: &Ghost) -> String {
    let all = g.all.as_ref().map_or(String::new(), |(v, lo, hi)| format!("forall {v} in {}..{}: ", at_level(lo, 4), at_level(hi, 4)));
    format!("ghost {all}{}[{}] = {}", g.region, at_level(&g.ix.e, 4), print_expr(&g.val.e))
}
fn print_bind(k: &str, b: &Bind) -> String {
    let int = |w: u8| format!("u{w}");
    let ty = match &b.ty {
        Ty::Int(w) => int(*w),
        Ty::Ptr(r) => format!("ptr {r}"),
        Ty::Region { mutable, elem, len } => {
            let len = match len {
                Len::Num(n) => num(*n),
                Len::Name(n) => n.clone(),
            };
            format!("&{}[{}; {len}]", if *mutable { "mut " } else { "" }, int(elem * 8))
        }
    };
    format!("  {k} {} = {}: {ty}\n", reg_name(b.reg), b.name)
}
pub fn print_live(l: &Live) -> String {
    format!("live {}[{}]: {}", l.region, l.var, print_expr(&l.rule))
}
pub fn print_loose(l: &Loose) -> String {
    match &l.range {
        None => format!("loose {}", l.name),
        Some((a, b)) => format!("loose {}[{}..{}]", l.name, at_level(a, 4), at_level(b, 4)),
    }
}
pub fn print_seq(q: &Seq) -> String {
    // At level 1, so that no comma or `=>` is left bare.
    let e = |e: &Expr| if let Expr::If(..) = e { print_expr(e) } else { at_level(e, 1) };
    format!("seq {n}[0] = {}, {n}[{v} + 1] = {}, {v} < {}", e(&q.first), e(&q.step), at_level(&q.end, 4), n = q.name, v = q.var)
}
pub fn print_def((n, c, params): &Def) -> String {
    let params = if params.is_empty() { String::new() } else { format!("({})", params.join(", ")) };
    format!("  def {n}{params} = {}\n", print_expr(&c.e))
}
/// Registers in the order the spec lists them.
pub const LISTED: [u8; 31] = [
    0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
];

/// With all that the contract means, also what comes from sets: what callers rely on, and what gets approved.
/// Of a trusted block this is the whole block: no change to one goes without another agent's approval.
pub fn print_header(b: &Block) -> String {
    header(b, true) + &if b.trusted() { body(b) } else { String::new() }
}
/// What the block promises, without its code, also of a trusted block.
pub fn print_contract(b: &Block) -> String {
    header(b, true)
}
fn header(b: &Block, full: bool) -> String {
    let mut s = format!("{}block {}\n", if b.trusted() { "trusted " } else { "" }, b.name);
    b.assume.iter().for_each(|a| s += &format!("  assume \"{}\"\n", a.0));
    b.ins.iter().for_each(|x| s += &print_bind("in", x));
    b.outs.iter().for_each(|x| s += &print_bind("out", x));
    let mut c: Vec<String> = LISTED.iter().filter(|r| b.clobber.contains(r)).map(|r| reg_name((*r, 64))).collect();
    if b.clobber_flags {
        c.push("flags".into());
    }
    if c.is_empty() {
        c.push("none".into());
    }
    s += &format!("  clobber {}\n  stack {}\n", c.join(", "), num(b.stack));
    if let Some((c, _)) = b.cpu {
        s += &format!("  cpu {}\n", c.word());
    }
    if !full {
        b.uses.iter().for_each(|n| s += &format!("  use {n}\n"));
    }
    b.defs[if full { 0 } else { b.shared }..].iter().for_each(|d| s += &print_def(d));
    b.live.iter().for_each(|l| s += &format!("  {}\n", print_live(l)));
    b.need.iter().for_each(|c| s += &format!("  need {}\n", print_expr(&c.e)));
    b.seqs.iter().for_each(|q| s += &format!("  {}\n", print_seq(q)));
    b.give.iter().for_each(|c| s += &format!("  give {}\n", print_expr(&c.e)));
    b.loose.iter().for_each(|l| s += &format!("  {}\n", print_loose(l)));
    b.secret.iter().for_each(|x| s += &format!("  secret {}\n", x.0));
    b.reveal.iter().for_each(|x| s += &format!("  reveal {}\n", x.0));
    if b.wipe.is_some() {
        s += "  wipe\n";
    }
    s
}
/// The first line that gives something up and so needs another agent's yes even in a new block.
pub fn gives_up(b: &Block) -> Option<(usize, &'static str)> {
    let loose = b.loose.first().map(|l| (l.line, "loose"));
    let trusted = b.trusted().then_some((b.line, "trusted"));
    trusted.or(loose).or(b.reveal.first().map(|x| (x.1, "reveal")))
}
/// The block with all that it means, which can be read without the rest of the file.
pub fn print_block(b: &Block) -> String {
    header(b, true) + &body(b)
}
/// The block as the file has it, with its `use` lines.
pub fn print_short(b: &Block) -> String {
    header(b, false) + &body(b)
}
fn body(b: &Block) -> String {
    let mut s = String::from("{\n");
    for (n, i) in b.body.iter().enumerate() {
        s += match i.kind {
            Kind::Label(_) | Kind::Loop { .. } => "",
            _ => "  ",
        };
        // A port in hexadecimal, as in the name of its log.
        s += &match (names_port(&i.kind), b.body.get(n + 1).map(|i| &i.kind)) {
            (Some(p), Some(Kind::Port { .. })) => format!("mov edx, {p:#x}"),
            _ => print_kind(&i.kind),
        };
        s += "\n";
        if let Kind::Loop { inv, dec, .. } = &i.kind {
            inv.iter().for_each(|c| s += &format!("  inv {}\n", print_expr(&c.e)));
            s += &format!("  dec {}\n", print_expr(&dec.e));
        }
    }
    s + "}\n"
}
/// Blocks with all that they mean, separated by one empty line.
pub fn print(bs: &[Block]) -> String {
    bs.iter().map(print_block).collect::<Vec<_>>().join("\n")
}
pub fn print_set(s: &Defs) -> String {
    format!("defs {}\n{}", s.name, s.defs.iter().map(print_def).collect::<String>())
}
/// The text of a file: first the sets, then the blocks, separated by one empty line.
pub fn print_source(s: &Source) -> String {
    s.sets.iter().map(print_set).chain(s.blocks.iter().map(print_short)).collect::<Vec<_>>().join("\n")
}
