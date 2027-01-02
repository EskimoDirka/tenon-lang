//! Control-flow shape, and what each register holds, without any solver.
//!
//! TRUSTED.
use crate::calls::{regs_written, Callees};
use crate::contract::{points_into, regions, regs_in, Region};
use crate::model::{is_log, log_of, Op, ALL_REGS, GHOSTS, LOGS, RAX, RCX, RDI, RDX, RSI, RSP, XMM0, YMM, ZF};
use crate::syntax::*;
use crate::Diag;
use std::collections::BTreeSet;

/// `Int(k)`: the low `k` bits are known; `Int(0)` is junk. A vector register is `Int(0)`,
/// `Int(128)` or `Int(YMM)`, which is all of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Know {
    Int(u8),
    Ptr(usize),
    /// Null, or a pointer into the region. Using it as an address needs a proof that it is not null.
    Near(usize),
}
impl Know {
    /// The region it points into, if it is a pointer.
    pub fn region(self) -> Option<usize> {
        match self {
            Know::Ptr(p) | Know::Near(p) => Some(p),
            Know::Int(_) => None,
        }
    }
}
/// The registers that this line uses as an address, or to work out one, so they may not be null.
pub fn followed(k: &Kinds, i: &Kind, callees: &Callees) -> Vec<u8> {
    let mut out = vec![];
    let mut mem = |o: &Opnd| if let Opnd::Mem(m) = o { out.push(m.base) };
    match i {
        Kind::Ins(x) => {
            mem(&x.dst);
            mem(&x.src);
            if let (Op::Add | Op::Sub, Opnd::Reg((d, 64))) = (x.op, x.dst) {
                out.push(d);
                if let Opnd::Reg((s, 64)) = x.src {
                    out.push(s);
                }
            }
        }
        Kind::Vector(v) => out.extend(v.mem().map(|m| m.base)),
        Kind::Rep { copy } => {
            out.push(RDI);
            out.extend(copy.then_some(RSI));
        }
        Kind::Call(n) => {
            let regions = callees.get(n).into_iter().flat_map(|c| &c.b.ins).filter(|x| matches!(x.ty, Ty::Region { .. }));
            out.extend(regions.map(|x| x.reg.0));
        }
        _ => {}
    }
    out.retain(|r| matches!(k.regs[*r as usize], Know::Near(_)));
    out.sort();
    out.dedup();
    out
}
#[derive(Clone, PartialEq, Debug)]
pub struct Kinds {
    pub regs: [Know; ALL_REGS],
    /// Flags that are known, as bits.
    pub flags: u8,
    /// What `push` has saved, oldest first.
    pub stack: Vec<Know>,
    /// A ymm register may have been written since the last `vzeroupper`.
    pub upper: bool,
}
impl Kinds {
    /// What is known on both of two ways in. None if they saved different amounts.
    fn meet(&self, o: &Kinds) -> Option<Kinds> {
        let both = |(a, b): (&Know, &Know)| match (*a, *b) {
            (a, b) if a == b => a,
            (Know::Int(a), Know::Int(b)) => Know::Int(a.min(b)),
            _ => Know::Int(0),
        };
        let mut r = self.clone();
        for i in 0..ALL_REGS {
            r.regs[i] = both((&self.regs[i], &o.regs[i]));
        }
        r.flags &= o.flags;
        r.upper |= o.upper;
        r.stack = self.stack.iter().zip(&o.stack).map(both).collect();
        (self.stack.len() == o.stack.len()).then_some(r)
    }
}

pub struct LoopInfo {
    /// Last item in the loop's range (its last jump back).
    pub end: usize,
    pub regs: BTreeSet<u8>,
    pub regions: BTreeSet<usize>,
    /// Positions on the stack that a `push` in the range fills.
    pub slots: BTreeSet<usize>,
}
pub struct Flow {
    /// What is known on arrival at each body item, whichever way it was reached.
    pub at: Vec<Kinds>,
    pub loops: Vec<Option<LoopInfo>>,
    pub callees: Callees,
}

pub fn target(b: &Block, name: &str) -> Option<usize> {
    b.body.iter().position(|i| match &i.kind {
        Kind::Label(n) | Kind::Loop { name: n, .. } => n == name,
        _ => false,
    })
}

/// Jump rules, SPEC section 5. Returns the end of each loop's range.
fn shape(b: &Block) -> Result<Vec<Option<usize>>, Diag> {
    let bad = |i: usize, m: String| Err(Diag::new("E-FLOW", b.body[i].line, m));
    let n = b.body.len();
    if n == 0 {
        return Err(Diag::new("E-FLOW", b.line, "the body is empty"));
    }
    if !matches!(b.body[n - 1].kind, Kind::Ret | Kind::Jmp(_)) {
        return bad(n - 1, "the last instruction must be `ret` or `jmp`".into());
    }
    let mut ends = vec![None; n];
    let mut jumps = vec![];
    let mut used = vec![false; n];
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Label(l) | Kind::Loop { name: l, .. } if target(b, l) != Some(i) => {
                return bad(i, format!("label `@{l}` is defined twice"));
            }
            Kind::Jcc(_, l) | Kind::Jmp(l) => {
                let Some(t) = target(b, l) else { return bad(i, format!("no label `@{l}`")) };
                if t < i {
                    if !matches!(b.body[t].kind, Kind::Loop { .. }) {
                        return bad(i, format!("backward jump to `@{l}`; only `loop` heads can be jumped back to"));
                    }
                    ends[t] = Some(i);
                }
                used[t] = true;
                jumps.push((i, t));
            }
            _ => {}
        }
        if i > 0 && matches!(b.body[i - 1].kind, Kind::Ret | Kind::Jmp(_)) && !matches!(it.kind, Kind::Label(_) | Kind::Loop { .. }) {
            return bad(i, "unreachable code".into());
        }
    }
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Label(l) if !used[i] => return bad(i, format!("nothing jumps to `@{l}`")),
            Kind::Loop { name, .. } if ends[i].is_none() => return bad(i, format!("nothing jumps back to `@{name}`")),
            _ => {}
        }
    }
    for (h, e) in ends.iter().enumerate().filter_map(|(h, e)| e.map(|e| (h, e))) {
        for &(from, to) in &jumps {
            let inside = |x: usize| h <= x && x <= e;
            if inside(to) && to != h && !inside(from) {
                return bad(from, "this jump enters the middle of a loop; enter at its head".into());
            }
        }
    }
    // `parse` has seen to this. Code that is made otherwise gets no further than this.
    for (i, it) in b.body.iter().enumerate() {
        if let Kind::Port { write, log } = it.kind {
            let above = i.checked_sub(1).and_then(|j| names_port(&b.body[j].kind));
            if above.and_then(|p| log_of(p, write)) != Some(log) {
                return Err(Diag::new("E-PORT", it.line, "the line above must be `mov edx, PORT`"));
            }
        }
    }
    Ok(ends)
}

struct Step<'a> {
    rs: &'a [Region],
    callees: &'a Callees,
    line: usize,
    /// What the header says that the CPU has.
    cpu: Option<Cpu>,
    trusted: bool,
    errs: Vec<Diag>,
}
impl Step<'_> {
    fn bad(&mut self, code: &'static str, m: String) {
        self.errs.push(Diag::new(code, self.line, m));
    }
    /// A register read as an integer.
    fn int(&mut self, k: &Kinds, r: Reg) {
        match k.regs[r.0 as usize] {
            // As a number, how many bytes went through the port so far.
            Know::Ptr(_) if r.0 >= LOGS => {}
            _ if r.0 >= LOGS => self.bad("E-PORT", format!("the header has no line `in {}`", reg_name(r))),
            _ if r.0 == RSP => self.bad("E-PTR", "rsp cannot be used as an operand".into()),
            Know::Near(p) => {
                let n = reg_name((r.0, 64));
                let m = format!("{n} is a pointer into `{}` or null; to find out which, write `test {n}, {n}`", self.rs[p].name);
                self.bad("E-PTR", m)
            }
            Know::Ptr(p) => {
                let m = format!("{} points into `{}`; it cannot be used as a number", reg_name(r), self.rs[p].name);
                self.bad("E-PTR", m)
            }
            Know::Int(n) if n < r.1 => {
                let m = if n == 0 {
                    format!("{} holds an unknown value here", reg_name(r))
                } else if r.1 == YMM {
                    format!("only the lower half of {}, which is {}, is known here", reg_name(r), reg_name((r.0, 128)))
                } else {
                    format!("only the low {n} bits of {} are known here", reg_name((r.0, 64)))
                };
                self.bad("E-JUNK", m)
            }
            _ => {}
        }
    }
    fn mem(&mut self, k: &Kinds, m: &Mem, write: bool) {
        match k.regs[m.base as usize] {
            _ if m.base == RSP => self.bad("E-PTR", "rsp does not point into a region".into()),
            Know::Ptr(p) | Know::Near(p) if write && !self.rs[p].mutable => {
                self.bad("E-WRITE", format!("`{}` is read-only", self.rs[p].name))
            }
            Know::Ptr(_) | Know::Near(_) => {}
            Know::Int(0) => self.bad("E-JUNK", format!("{} holds an unknown value here", reg_name((m.base, 64)))),
            Know::Int(_) => self.bad(
                "E-PTR",
                format!("{} is a number, not a pointer; the pointer comes first in an address", reg_name((m.base, 64))),
            ),
        }
        if let Some((i, _)) = m.index {
            self.int(k, (i, 64));
        }
    }
    fn read(&mut self, k: &Kinds, o: &Opnd) {
        match o {
            Opnd::Reg(r) => self.int(k, *r),
            Opnd::Mem(m) => self.mem(k, m, false),
            Opnd::Imm(_) => {}
        }
    }
    fn ins(&mut self, k: &mut Kinds, i: &Ins) {
        let ptr = |k: &Kinds, o: &Opnd| match o {
            Opnd::Reg((r, 64)) if *r != RSP => match k.regs[*r as usize] {
                k => k.region(),
            },
            _ => None,
        };
        // Is it null? Nothing else about the number shows.
        if let (Op::Test, Opnd::Reg((r, 64)), true) = (i.op, i.dst, i.dst == i.src) {
            if matches!(k.regs[r as usize], Know::Near(_)) {
                k.flags = ZF;
                return;
            }
        }
        // How far one pointer is from another into the same region.
        if let (Op::Sub, Some(a), Some(b), Opnd::Reg((d, _))) = (i.op, ptr(k, &i.dst), ptr(k, &i.src), i.dst) {
            if a == b {
                k.regs[d as usize] = Know::Int(64);
                k.flags = 0;
                return;
            }
        }
        let zeroing = i.op == Op::Xor && i.dst == i.src && matches!(i.dst, Opnd::Reg((r, _)) if r != RSP);
        let mut result = None; // what the result is, when it is a pointer
        if i.op == Op::Mov && matches!(i.dst, Opnd::Reg(_)) && ptr(k, &i.src).is_some() {
            result = ptr(k, &i.src).and(if let Opnd::Reg((s, _)) = i.src { Some(k.regs[s as usize]) } else { None });
        } else if matches!(i.op, Op::Add | Op::Sub) && ptr(k, &i.dst).is_some() {
            result = ptr(k, &i.dst).map(Know::Ptr);
            self.read(k, &i.src);
        } else if let (Op::Lea, Opnd::Mem(m)) = (i.op, &i.src) {
            let base = Opnd::Reg((m.base, 64));
            result = ptr(k, &base).map(Know::Ptr);
            if result.is_none() {
                self.read(k, &base);
            }
            if let Some((x, _)) = m.index {
                self.int(k, (x, 64));
            }
        } else if !zeroing {
            self.read(k, &i.src);
            if i.op == Op::Div {
                self.int(k, (RDX, 64));
            }
            if i.op.reads_dst() {
                self.read(k, &i.dst);
            }
        }
        if let (Opnd::Mem(m), true) = (&i.dst, i.op.writes_dst()) {
            let before = self.errs.len();
            self.mem(k, m, true);
            // `add m, r` already reported anything the read found.
            if i.op.reads_dst() {
                let new = self.errs.split_off(before);
                self.errs.extend(new.into_iter().filter(|d| d.code == "E-WRITE"));
            }
        }
        self.flags(k, i.op.reads_flags());
        k.flags = match result {
            Some(_) if i.op.sets_flags() => 0, // they depend on the address
            _ => i.op.flags_after(k.flags),
        };
        if matches!(i.op, Op::Mul | Op::Div) {
            (k.regs[RAX as usize], k.regs[RDX as usize]) = (Know::Int(64), Know::Int(64));
            return;
        }
        if let (Opnd::Reg((r, w)), true) = (i.dst, i.op.writes_dst()) {
            if r == RSP {
                return self.bad("E-PTR", "rsp changes only through push, pop, call and ret".into());
            }
            k.regs[r as usize] = match (result, k.regs[r as usize]) {
                (Some(p), _) => p,
                (_, Know::Int(n)) if w < 32 => Know::Int(n.max(w)),
                _ if w < 32 => Know::Int(w),
                _ => Know::Int(64),
            };
        }
    }
    fn flags(&mut self, k: &Kinds, need: u8) {
        if need & !k.flags != 0 {
            let names: Vec<&str> = ["cf", "zf", "sf", "of"].into_iter().enumerate().filter(|(i, _)| need & !k.flags & 1 << i != 0).map(|x| x.1).collect();
            self.bad("E-FLAG", format!("{} unknown here", names.join(", ") + if names.len() == 1 { " is" } else { " are" }));
        }
    }
    /// The rest of the program expects the upper halves of the ymm registers to be 0. The 16-byte
    /// instructions here are the old forms, which some CPUs run very slowly before that.
    fn upper(&mut self, k: &Kinds, what: &str) {
        if k.upper {
            self.bad("E-UPPER", format!("ymm registers may still be in use at this {what}; run `vzeroupper` first"));
        }
    }
    fn cpu(&mut self, what: &str, needs: Option<Cpu>) {
        if let Some(c) = needs.filter(|_| needs != self.cpu) {
            let with = if c == Cpu::Avx2 { "AVX2" } else { "the SHA instructions" };
            let but = self.cpu.map_or(String::new(), |c| format!(" and not `cpu {}`; give it a block of its own", c.word()));
            self.bad("E-CPU", format!("{what} needs a CPU with {with}; the header must say `cpu {}`{but}", c.word()));
        }
    }
    fn call(&mut self, k: &mut Kinds, name: &str) {
        let Some(c) = self.callees.get(name) else {
            return self.bad("E-CALL", format!("there is no block `{name}` to call"));
        };
        self.upper(k, "`call`");
        self.cpu(&format!("`{name}`"), c.b.cpu.map(|c| c.0));
        // The region of ours that the callee's `ptr` names lead into.
        let into = |k: &Kinds, x: &Bind| {
            let Ty::Ptr(to) = &x.ty else { return None };
            k.regs[c.b.ins.iter().find(|y| y.name == *to)?.reg.0 as usize].region()
        };
        for x in &c.b.ins {
            let r = reg_name(x.reg);
            match (&x.ty, k.regs[x.reg.0 as usize]) {
                (_, Know::Int(_)) if x.reg.0 >= GHOSTS => {
                    self.bad("E-CALL", format!("`{name}` takes the ghost `{}` in {r}, and this block has to have one there too: `in {r} = NAME: &mut [u64; N]`", x.name))
                }
                (_, Know::Int(_)) if x.reg.0 >= LOGS => {
                    self.bad("E-PORT", format!("`{name}` uses a port, and this block has to say so too: `in {r}` and `out {r}`"))
                }
                (Ty::Int(_), _) => self.int(k, x.reg),
                (Ty::Ptr(to), at) if at.region().is_some() => {
                    let home = into(k, x);
                    if home.is_some() && home != at.region() {
                        let m = format!("`{name}` takes a pointer into its `{to}` in {r}, but this one leads into another region");
                        self.bad("E-PTR", m)
                    }
                }
                (Ty::Region { mutable: true, .. }, Know::Ptr(p) | Know::Near(p)) if !self.rs[p].mutable => {
                    let m = format!("`{name}` writes to `{}`, but `{}` in {r} is read-only", x.name, self.rs[p].name);
                    self.bad("E-WRITE", m)
                }
                (_, Know::Ptr(_) | Know::Near(_)) => {}
                (_, Know::Int(0)) => self.bad("E-JUNK", format!("{r} holds an unknown value here, but `{name}` takes `{}` in it", x.name)),
                (_, Know::Int(_)) => self.bad("E-PTR", format!("{r} is a number here, but `{name}` takes the pointer `{}` in it", x.name)),
            }
        }
        let outs: Vec<Know> = c.b.outs.iter().map(|o| if o.reg.0 >= LOGS { k.regs[o.reg.0 as usize] } else { into(k, o).map_or(Know::Int(o.reg.1), Know::Near) }).collect();
        for r in &c.b.clobber {
            k.regs[*r as usize] = Know::Int(0);
        }
        for (o, v) in c.b.outs.iter().zip(outs) {
            k.regs[o.reg.0 as usize] = v;
        }
        k.flags = 0;
    }
    /// The registers are fixed: rdi to write to, rsi to read from or al to fill with, rcx to count.
    fn rep(&mut self, k: &mut Kinds, copy: bool) {
        let at = |base| Mem { size: 1, base, index: None, disp: 0 };
        self.mem(k, &at(RDI), true);
        if copy {
            self.mem(k, &at(RSI), false);
        } else {
            self.int(k, (RAX, 8));
        }
        self.int(k, (RCX, 64));
        k.regs[RCX as usize] = Know::Int(64);
        // They have moved, so they can be the end of their region and are no longer asked for null.
        for r in [Some(RDI), copy.then_some(RSI)].into_iter().flatten() {
            if let Some(p) = k.regs[r as usize].region() {
                k.regs[r as usize] = Know::Ptr(p);
            }
        }
    }
    fn port(&mut self, k: &mut Kinds, i: &Kind, log: u8) {
        let name = reg_name((log, 64));
        if !self.trusted {
            self.bad("E-TRUSTED", "only a `trusted block` can talk to a device; call one".into());
        }
        if k.regs[log as usize].region().is_none() {
            return self.bad("E-PORT", format!("the header does not name this port: it needs `in {name}` and `out {name}`"));
        }
        // Moving the place on is not looked at here: it stays a pointer into the log.
        self.ins(k, &i.logged().unwrap().0);
    }
    fn vector(&mut self, k: &mut Kinds, v: &Vector) {
        self.cpu("this instruction", v.needs());
        if !v.wide() {
            self.upper(k, "16-byte instruction");
        }
        let (to, what) = match *v {
            Vector::Load(d, m) => {
                self.mem(k, &m, false);
                (d, 128)
            }
            Vector::Store(m, s) => {
                self.int(k, (s, 128));
                return self.mem(k, &m, true);
            }
            Vector::Movq(d, s) => {
                self.int(k, (s, 64));
                (d, 128)
            }
            Vector::Shuffle(d, s, _) => {
                self.int(k, (s, 128));
                (d, 128)
            }
            Vector::Punpcklqdq(d, s) | Vector::Pcmpeqb(d, s) | Vector::Four(_, d, s) | Vector::Along(d, s, _) => {
                if matches!(v, Vector::Four(Four::Rounds, ..)) && ![d, s].contains(&crate::model::XMM0) {
                    self.int(k, (crate::model::XMM0, 128));
                }
                self.int(k, (d, 128));
                if s != d {
                    self.int(k, (s, 128));
                }
                (d, 128)
            }
            Vector::Pmovmskb(d, s) => {
                self.int(k, (s, 128));
                (d, 64)
            }
            Vector::Vload(d, m) => {
                self.mem(k, &m, false);
                (d, YMM)
            }
            Vector::Vstore(m, s) => {
                self.int(k, (s, YMM));
                return self.mem(k, &m, true);
            }
            Vector::Vpbroadcastb(d, s) => {
                self.int(k, (s, 128));
                (d, YMM)
            }
            Vector::Vlanes(_, d, ..) if v.zeroing() => (d, YMM),
            Vector::Vwords(_, d, a, _) => {
                self.int(k, (a, YMM));
                (d, YMM)
            }
            Vector::Vhalves(d, a, b, n) => {
                // A half that it does not pick may be junk, but not a whole register.
                let (upper_a, upper_b) = crate::model::upper_halves(n);
                let all = |upper: bool| if upper { YMM } else { 128 };
                self.int(k, (a, all(upper_a || a == b && upper_b)));
                if b != a {
                    self.int(k, (b, all(upper_b)));
                }
                (d, YMM)
            }
            Vector::Vlanes(_, d, a, b) => {
                self.int(k, (a, YMM));
                if b != a {
                    self.int(k, (b, YMM));
                }
                (d, YMM)
            }
            Vector::Vpmovmskb(d, s) => {
                self.int(k, (s, YMM));
                (d, 64)
            }
            Vector::Vzeroupper => {
                k.upper = false;
                for r in k.regs[XMM0 as usize..].iter_mut().filter(|r| **r == Know::Int(YMM)) {
                    *r = Know::Int(128);
                }
                return;
            }
        };
        k.upper |= what == YMM;
        k.regs[to as usize] = Know::Int(what);
    }
    /// Anything but a jump or `ret`.
    fn item(&mut self, k: &mut Kinds, i: &Kind) {
        match i {
            Kind::Ins(x) => self.ins(k, x),
            Kind::Vector(v) => self.vector(k, v),
            Kind::Call(n) => self.call(k, n),
            // Saving a register does not look at it, so any content will do.
            Kind::Push(r) => k.stack.push(k.regs[*r as usize]),
            Kind::Pop(r) => match k.stack.pop() {
                Some(v) => k.regs[*r as usize] = v,
                None => self.bad("E-STACK", "nothing has been pushed here".into()),
            },
            Kind::Rep { copy } => self.rep(k, *copy),
            Kind::Port { log, .. } => self.port(k, i, *log),
            Kind::Loop { .. } => k.flags = 0,
            Kind::Label(_) | Kind::Jcc(..) | Kind::Jmp(_) | Kind::Ret | Kind::Ghost(_) => {}
        }
    }
}

/// `callees` must hold every block that `b` calls.
pub fn analyze(b: &Block, callees: &Callees) -> Result<Flow, Vec<Diag>> {
    let ends = shape(b).map_err(|e| vec![e])?;
    let rs = regions(b);
    let mut start = Kinds { regs: [Know::Int(0); ALL_REGS], flags: 0, stack: vec![], upper: false };
    let mut nth = 0;
    for x in &b.ins {
        start.regs[x.reg.0 as usize] = match x.ty {
            Ty::Int(w) => Know::Int(w),
            Ty::Region { .. } => {
                nth += 1;
                Know::Ptr(nth - 1)
            }
            Ty::Ptr(_) => Know::Near(points_into(&rs, &x.ty).expect("`resolve` finds the region")),
        };
    }
    let n = b.body.len();
    let mut at: Vec<Option<Kinds>> = vec![None; n];
    let mut errs = vec![];
    let mut todo = vec![(0, start)];
    // Knowledge only ever shrinks, so this ends.
    while let Some((i, k)) = todo.pop() {
        let new = match &at[i] {
            Some(old) => match old.meet(&k) {
                Some(m) => m,
                None => {
                    let m = "the ways to this line have pushed different numbers of registers";
                    return Err(vec![Diag::new("E-STACK", b.body[i].line, m)]);
                }
            },
            None => k,
        };
        if at[i].as_ref() == Some(&new) {
            continue;
        }
        at[i] = Some(new.clone());
        let mut k = new;
        let mut s = Step { rs: &rs, callees, line: 0, cpu: b.cpu.map(|c| c.0), trusted: b.trusted(), errs: vec![] };
        s.item(&mut k, &b.body[i].kind);
        match &b.body[i].kind {
            Kind::Ret => continue,
            Kind::Jcc(_, l) | Kind::Jmp(l) => todo.push((target(b, l).unwrap(), k.clone())),
            _ => {}
        }
        if matches!(b.body[i].kind, Kind::Jmp(_)) {
            continue;
        }
        todo.push((i + 1, k));
    }
    if let Some(i) = at.iter().position(|k| k.is_none()) {
        return Err(vec![Diag::new("E-FLOW", b.body[i].line, "unreachable code")]);
    }
    let at: Vec<Kinds> = at.into_iter().flatten().collect();
    // Second pass over the settled facts, so each problem is reported once.
    let mut wrote_flags = false;
    let mut needed = false;
    let mut deepest = 0u64;
    for (it, k) in b.body.iter().zip(&at) {
        let mut s = Step { rs: &rs, callees, line: it.line, cpu: b.cpu.map(|c| c.0), trusted: b.trusted(), errs: vec![] };
        s.item(&mut k.clone(), &it.kind);
        let saved = 8 * k.stack.len() as u64;
        match &it.kind {
            Kind::Ins(x) => wrote_flags |= x.op.sets_flags(),
            Kind::Vector(v) => needed |= v.needs().is_some(),
            Kind::Push(_) => deepest = deepest.max(saved + 8),
            Kind::Call(n) => {
                if let Some(c) = callees.get(n) {
                    wrote_flags |= c.b.clobber_flags;
                    needed |= c.b.cpu.is_some();
                    deepest = deepest.max(c.b.stack.saturating_add(saved + 8));
                }
            }
            Kind::Jcc(c, _) => s.flags(k, c.reads()),
            Kind::Ghost(g) => {
                let mut used = vec![];
                [&g.ix, &g.val].into_iter().for_each(|c| regs_in(&c.e, &mut used));
                used.into_iter().for_each(|r| s.int(k, r));
            }
            Kind::Loop { inv, dec, .. } => {
                for c in inv.iter().chain([dec]) {
                    s.line = c.line;
                    let mut used = vec![];
                    regs_in(&c.e, &mut used);
                    used.into_iter().for_each(|r| s.int(k, r));
                }
            }
            Kind::Ret => {
                s.upper(k, "`ret`");
                if saved > 0 {
                    s.bad("E-STACK", format!("{} pushed registers are still on the stack at this `ret`", k.stack.len()));
                }
                for o in &b.outs {
                    let to = points_into(&rs, &o.ty);
                    match k.regs[o.reg.0 as usize] {
                        _ if o.reg.0 >= LOGS => {}
                        at if to.is_some() && at.region() == to => {}
                        at if to.is_some() && at.region().is_some() => {
                            s.bad("E-PTR", format!("`{}` would lead into another region", o.name))
                        }
                        Know::Ptr(_) | Know::Near(_) => s.bad("E-PTR", format!("`{}` would return a pointer", o.name)),
                        Know::Int(n) if n < o.reg.1 => {
                            s.bad("E-OUT", format!("{} is not set here, but `{}` returns it", reg_name(o.reg), o.name))
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        errs.extend(s.errs);
    }
    if b.stack != deepest && !errs.iter().any(|d| ["E-STACK", "E-CALL"].contains(&d.code)) {
        let m = format!("this body uses {deepest} bytes of stack; the header must say `stack {deepest}`");
        errs.push(Diag::new("E-STACK", b.stack_line, m));
    }
    if let (Some((_, line)), false) = (b.cpu, needed) {
        errs.push(Diag::new("E-CPU", line, "nothing in this block needs this; leave the line out, or every caller needs it too"));
    }
    if b.trusted() && !b.body.iter().any(|i| matches!(i.kind, Kind::Port { .. })) {
        errs.push(Diag::new("E-TRUSTED", b.line, "nothing in this block needs trust; make it a plain `block`"));
    }
    for x in b.ins.iter().filter(|x| is_log(x.reg.0)) {
        // What a missing callee uses is not known, and `E-CALL` has been said about it.
        let uses = |k: &Kind| match k {
            Kind::Call(n) if !callees.contains_key(n) => true,
            _ => regs_written(k, callees).contains(&x.reg.0),
        };
        if !b.body.iter().any(|i| uses(&i.kind)) {
            errs.push(Diag::new("E-PORT", x.line, "nothing in this block uses this port; leave out its `in` and `out` lines"));
        }
    }
    if wrote_flags != b.clobber_flags {
        let m = if wrote_flags { "the body changes the flags; add `flags`" } else { "the body never changes the flags" };
        errs.push(Diag::new("E-CLOBBER", b.clobber_line, m));
    }
    for o in &b.outs {
        if b.clobber.contains(&o.reg.0) {
            let m = format!("{} is an `out` register, so it is not listed here", reg_name((o.reg.0, 64)));
            errs.push(Diag::new("E-CLOBBER", b.clobber_line, m));
        }
    }
    errs.extend(crate::secret::check(b, &rs, callees, &at));
    if !errs.is_empty() {
        return Err(errs);
    }
    let loops = ends.iter().enumerate().map(|(h, e)| e.map(|end| writes(b, callees, &at, h, end))).collect();
    Ok(Flow { at, loops, callees: callees.clone() })
}

/// Everything a loop's range may write.
fn writes(b: &Block, callees: &Callees, at: &[Kinds], h: usize, end: usize) -> LoopInfo {
    let mut info = LoopInfo { end, regs: BTreeSet::new(), regions: BTreeSet::new(), slots: BTreeSet::new() };
    for i in h..=end {
        let mut through = |r: u8| match at[i].regs[r as usize] {
            Know::Ptr(p) | Know::Near(p) => {
                info.regions.insert(p);
            }
            k => unreachable!("store through {k:?}"),
        };
        match &b.body[i].kind {
            Kind::Ins(Ins { op, dst: Opnd::Mem(m), .. }) if op.writes_dst() => through(m.base),
            Kind::Call(n) => {
                let mutable = |x: &&Bind| matches!(x.ty, Ty::Region { mutable: true, .. });
                callees[n].b.ins.iter().filter(mutable).for_each(|x| through(x.reg.0));
            }
            Kind::Rep { .. } => through(RDI),
            Kind::Port { write: true, log } => through(*log),
            Kind::Ghost(g) => through(b.ins.iter().find(|x| x.name == g.region).expect("`resolve` finds the region").reg.0),
            Kind::Vector(Vector::Store(m, _) | Vector::Vstore(m, _)) => through(m.base),
            Kind::Push(_) => {
                info.slots.insert(at[i].stack.len());
            }
            _ => {}
        }
        info.regs.extend(regs_written(&b.body[i].kind, callees));
    }
    info
}
