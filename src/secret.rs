//! Data that a header calls `secret` may not decide where a jump goes, which
//! address is used, or anything that a callee does not call secret too.
//!
//! TRUSTED. This follows whole registers and whole regions, so it can refuse
//! code that leaks nothing. That each instruction takes the same time whatever
//! numbers it gets is an assumption about the CPU, listed in every report that
//! relies on it.
use crate::calls::Callees;
use crate::contract::Region;
use crate::flow::{target, Kinds, Know};
use crate::model::{Op, ALL_FLAGS, ALL_REGS, RAX, RCX, RDI, RDX, RSI};
use crate::syntax::*;
use crate::Diag;

/// What may hold something that depends on a secret.
#[derive(Clone, PartialEq, Default)]
struct Taint {
    regs: [bool; ALL_REGS],
    flags: bool,
    /// Contents, by region.
    mem: Vec<bool>,
    stack: Vec<bool>,
}
impl Taint {
    fn join(&mut self, o: &Taint) {
        self.regs.iter_mut().zip(o.regs).for_each(|(a, b)| *a |= b);
        self.flags |= o.flags;
        self.mem.iter_mut().zip(&o.mem).for_each(|(a, b)| *a |= b);
        self.stack.iter_mut().zip(&o.stack).for_each(|(a, b)| *a |= b);
    }
}

struct Walk<'a> {
    callees: &'a Callees,
    line: usize,
    errs: Vec<Diag>,
}
impl Walk<'_> {
    fn bad(&mut self, m: String) {
        self.errs.push(Diag::new("E-SECRET", self.line, m));
    }
    /// The region that an address leads into. The address itself may not depend on a secret.
    fn region(&mut self, k: &Kinds, t: &Taint, m: &Mem) -> Option<usize> {
        let regs = [Some(m.base), m.index.map(|x| x.0)];
        if let Some(r) = regs.into_iter().flatten().find(|r| t.regs[*r as usize]) {
            self.bad(format!("this address depends on a secret, through {}", reg_name((r, 64))));
        }
        match k.regs[m.base as usize] {
            Know::Ptr(p) => Some(p),
            _ => None,
        }
    }
    fn read(&mut self, k: &Kinds, t: &Taint, o: &Opnd) -> bool {
        match o {
            Opnd::Reg((r, _)) => t.regs[*r as usize],
            // Without a region, `flow` has already refused the line.
            Opnd::Mem(m) => self.region(k, t, m).is_none_or(|p| t.mem[p]),
            Opnd::Imm(_) => false,
        }
    }
    fn ins(&mut self, k: &Kinds, t: &mut Taint, i: &Ins) {
        let mut out = match (&i.src, i.op) {
            // Only the address is used, as a number.
            (Opnd::Mem(m), Op::Lea) => t.regs[m.base as usize] || m.index.is_some_and(|x| t.regs[x.0 as usize]),
            _ if i.op == Op::Xor && i.dst == i.src => false,
            _ => {
                let src = self.read(k, t, &i.src);
                // The address of a store is looked at below.
                let dst = match &i.dst {
                    Opnd::Mem(_) if i.op.writes_dst() => false,
                    d => (i.op.reads_dst() || i.op.unary()) && self.read(k, t, d),
                };
                src || dst
            }
        };
        out |= i.op.reads_flags() != 0 && t.flags;
        if i.op == Op::Bsf && out {
            self.bad("`bsf` of a secret: its time can depend on the value".into());
        }
        if let (Opnd::Mem(m), true) = (&i.dst, i.op.writes_dst()) {
            if let Some(p) = self.region(k, t, m) {
                out |= i.op.reads_dst() && t.mem[p];
                t.mem[p] |= out;
            }
        }
        if i.op.sets_flags() {
            let keeps_some = i.op.flags_after(ALL_FLAGS) != i.op.flags_after(0);
            t.flags = out || keeps_some && t.flags;
        }
        if i.op == Op::Mul {
            (t.regs[RAX as usize], t.regs[RDX as usize]) = (out, out);
        } else if let (Opnd::Reg((r, w)), true) = (&i.dst, i.op.writes_dst()) {
            // A narrow write leaves the upper part as it was.
            t.regs[*r as usize] = out || *w < 32 && t.regs[*r as usize];
        }
    }
    fn call(&mut self, k: &Kinds, t: &mut Taint, name: &str) {
        let Some(c) = self.callees.get(name) else { return };
        let mut any = false;
        let mut written = vec![];
        for x in &c.b.ins {
            let r = x.reg.0 as usize;
            let mut hot = t.regs[r];
            if let (Ty::Region { mutable, .. }, Know::Ptr(p)) = (&x.ty, k.regs[r]) {
                if hot {
                    self.bad(format!("where `{}` of `{name}` points depends on a secret", x.name));
                }
                hot = t.mem[p];
                if *mutable {
                    written.push(p);
                }
            }
            if hot && !c.b.secret.iter().any(|s| s.0 == x.name) {
                self.bad(format!("`{}` of `{name}` gets a secret here, but its header does not list it as `secret`", x.name));
            }
            any |= hot;
        }
        for r in c.b.clobber.iter().copied().chain(c.b.outs.iter().map(|o| o.reg.0)) {
            t.regs[r as usize] = any;
        }
        written.into_iter().for_each(|p| t.mem[p] |= any);
        t.flags = any;
    }
    /// How many bytes, and where, shows in the time. The bytes themselves do not.
    fn rep(&mut self, k: &Kinds, t: &mut Taint, copy: bool) {
        let at = |base| Mem { size: 1, base, index: None, disp: 0 };
        if t.regs[RCX as usize] {
            self.bad("the number of bytes in rcx depends on a secret".into());
        }
        let to = self.region(k, t, &at(RDI));
        let hot = if copy { self.region(k, t, &at(RSI)).is_none_or(|p| t.mem[p]) } else { t.regs[RAX as usize] };
        if let Some(p) = to {
            t.mem[p] |= hot;
        }
        t.regs[RCX as usize] = false;
    }
    fn vector(&mut self, k: &Kinds, t: &mut Taint, v: &Vector) {
        let (to, hot) = match *v {
            Vector::Load(d, m) => (d, self.region(k, t, &m).is_none_or(|p| t.mem[p])),
            Vector::Store(m, s) => {
                if let Some(p) = self.region(k, t, &m) {
                    t.mem[p] |= t.regs[s as usize];
                }
                return;
            }
            Vector::Movq(d, s) | Vector::Pmovmskb(d, s) => (d, t.regs[s as usize]),
            Vector::Punpcklqdq(d, s) | Vector::Pcmpeqb(d, s) => (d, t.regs[d as usize] || t.regs[s as usize]),
        };
        t.regs[to as usize] = hot;
    }
    fn item(&mut self, k: &Kinds, t: &mut Taint, i: &Kind) {
        match i {
            Kind::Vector(v) => self.vector(k, t, v),
            Kind::Ins(x) => self.ins(k, t, x),
            Kind::Call(n) => self.call(k, t, n),
            Kind::Push(r) => t.stack.push(t.regs[*r as usize]),
            Kind::Pop(r) => t.regs[*r as usize] = t.stack.pop().unwrap_or(true),
            Kind::Rep { copy } => self.rep(k, t, *copy),
            Kind::Jcc(..) if t.flags => self.bad("this jump depends on a secret".into()),
            Kind::Label(_) | Kind::Loop { .. } | Kind::Jcc(..) | Kind::Jmp(_) | Kind::Ret => {}
        }
    }
}

/// `at` is what `flow` knows on arrival at each line.
pub fn check(b: &Block, rs: &[Region], callees: &Callees, at: &[Kinds]) -> Vec<Diag> {
    if b.secret.is_empty() {
        return vec![];
    }
    let is = |n: &str| b.secret.iter().any(|s| s.0 == n);
    let mut start = Taint { mem: rs.iter().map(|r| is(&r.name)).collect(), ..Taint::default() };
    for x in b.ins.iter().filter(|x| matches!(x.ty, Ty::Int(_))) {
        start.regs[x.reg.0 as usize] = is(&x.name);
    }
    let mut seen: Vec<Option<Taint>> = vec![None; b.body.len()];
    let mut todo = vec![(0, start)];
    // Taint only ever grows, so this ends.
    while let Some((i, t)) = todo.pop() {
        let mut new = seen[i].clone().unwrap_or(t.clone());
        new.join(&t);
        if seen[i].as_ref() == Some(&new) {
            continue;
        }
        seen[i] = Some(new.clone());
        let kind = &b.body[i].kind;
        Walk { callees, line: 0, errs: vec![] }.item(&at[i], &mut new, kind);
        if let Kind::Jcc(_, l) | Kind::Jmp(l) = kind {
            todo.push((target(b, l).unwrap(), new.clone()));
        }
        if !matches!(kind, Kind::Jmp(_) | Kind::Ret) {
            todo.push((i + 1, new));
        }
    }
    // Once more over the settled facts, so that each problem is reported once.
    let mut w = Walk { callees, line: 0, errs: vec![] };
    for (i, it) in b.body.iter().enumerate() {
        w.line = it.line;
        if let Some(mut t) = seen[i].clone() {
            w.item(&at[i], &mut t, &it.kind);
        }
    }
    w.errs
}
