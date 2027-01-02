//! Data that a header calls `secret` may not decide where a jump goes, which
//! address is used, or anything that a callee does not call secret too.
//! A result that the header `reveal`s counts as public for callers. After `wipe`, no secret
//! stays in a register that the block changes, in the flags or in stack space it has used.
//!
//! TRUSTED. This follows whole registers and whole regions, so it can refuse
//! code that leaks nothing. That each instruction takes the same time whatever
//! numbers it gets is an assumption about the CPU, listed in every report that
//! relies on it.
use crate::calls::Callees;
use crate::contract::Region;
use crate::flow::{target, Kinds};
use crate::model::{Op, ALL_FLAGS, ALL_REGS, LOGS, RAX, RCX, RDI, RDX, RSI, XMM0};
use crate::syntax::*;
use crate::Diag;

/// What may hold something that depends on a secret.
#[derive(Clone, PartialEq)]
struct Taint {
    regs: [bool; ALL_REGS],
    flags: bool,
    /// Contents, by region.
    mem: Vec<bool>,
    stack: Vec<bool>,
    /// The next ones are only kept for `wipe`. Registers that may hold, at least in part, what
    /// this block cannot know: what was there on entry and is not an input, or what a callee left.
    /// The caller's secrets or our own, for all we know.
    old: [bool; ALL_REGS],
    /// Stack slots by depth, whatever was in them last. Below the live ones nobody clears them.
    slots: Vec<bool>,
}
impl Taint {
    fn join(&mut self, o: &Taint) {
        self.regs.iter_mut().zip(o.regs).for_each(|(a, b)| *a |= b);
        self.flags |= o.flags;
        self.mem.iter_mut().zip(&o.mem).for_each(|(a, b)| *a |= b);
        self.stack.iter_mut().zip(&o.stack).for_each(|(a, b)| *a |= b);
        self.old.iter_mut().zip(o.old).for_each(|(a, b)| *a |= b);
        self.slots.iter_mut().zip(&o.slots).for_each(|(a, b)| *a |= b);
    }
}

struct Walk<'a> {
    b: &'a Block,
    callees: &'a Callees,
    rs: &'a [Region],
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
        k.regs[m.base as usize].region()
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
        if i.op == Op::Div && (out || t.regs[RDX as usize]) {
            self.bad("`div` of a secret: its time depends on the values".into());
        }
        if matches!(i.op, Op::Mul | Op::Div) {
            (t.regs[RAX as usize], t.regs[RDX as usize]) = (out, out);
            (t.old[RAX as usize], t.old[RDX as usize]) = (false, false);
        } else if let (Opnd::Reg((r, w)), true) = (&i.dst, i.op.writes_dst()) {
            // A narrow write leaves the upper part as it was.
            t.regs[*r as usize] = out || *w < 32 && t.regs[*r as usize];
            t.old[*r as usize] &= *w < 32;
        }
    }
    fn call(&mut self, k: &Kinds, t: &mut Taint, name: &str) {
        let Some(c) = self.callees.get(name) else { return };
        let mut any = false;
        let mut written = vec![];
        for x in &c.b.ins {
            // A ghost is no data of the code. What goes through a port is never secret, nor is how much: the callee was refused otherwise.
            if x.reg.0 >= LOGS {
                continue;
            }
            let r = x.reg.0 as usize;
            let mut hot = t.regs[r];
            if let (Ty::Region { mutable, .. }, Some(p)) = (&x.ty, k.regs[r].region()) {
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
        for r in c.b.clobber.iter().copied().chain(c.b.outs.iter().map(|o| o.reg.0)).filter(|r| *r < LOGS) {
            t.regs[r as usize] = any;
            // Without `wipe`, a callee may have left a register of its `clobber` list as it was, or
            // moved any other there, given to it or not. Of an `out` it sets the named part.
            t.old[r as usize] = c.b.wipe.is_none() && !c.b.outs.iter().any(|o| o.reg == (r, 64));
        }
        written.into_iter().for_each(|p| t.mem[p] |= any);
        if c.b.wipe.is_some() {
            c.b.clobber.iter().for_each(|r| t.regs[*r as usize] = false);
        }
        if c.b.clobber_flags {
            t.flags = c.b.wipe.is_none();
        }
        // What the callee says may be known.
        for (n, _) in &c.b.reveal {
            if let Some(o) = c.b.outs.iter().find(|o| o.name == *n) {
                t.regs[o.reg.0 as usize] = false;
            }
            let Some(x) = c.b.ins.iter().find(|x| x.name == *n) else { continue };
            let (Some(p), Ty::Region { elem, len: Len::Num(len), .. }) = (k.regs[x.reg.0 as usize].region(), &x.ty) else { continue };
            // The callee may have got a part of our region. Of the same length, it is all of it.
            if self.rs[p].len == Len::Num(*len) && self.rs[p].elem == *elem {
                t.mem[p] = false;
            }
        }
        // The address to come back to, and then whatever the callee pushed: that can be any
        // register of ours, also one that it was not given. With `wipe` it leaves nothing there,
        // but it need not have used the space either.
        let depth = t.stack.len();
        for (n, s) in t.slots.iter_mut().skip(depth).take(1 + c.b.stack as usize / 8).enumerate() {
            *s = n > 0 && (*s || c.b.wipe.is_none());
        }
    }
    /// What `wipe` promises, at a `ret`.
    fn wiped(&mut self, t: &Taint) {
        if self.b.wipe.is_none() {
            return;
        }
        for r in self.b.clobber.iter().filter(|r| t.regs[**r as usize] || t.old[**r as usize]) {
            self.bad(format!("{} may still hold a secret, or a register of the caller, at this `ret`; clear it", reg_name((*r, if *r < XMM0 { 64 } else { 128 }))));
        }
        if t.flags && self.b.clobber_flags {
            self.bad("the flags may still depend on a secret at this `ret`; `xor` a register with itself last".into());
        }
        if let Some(n) = t.slots.iter().position(|s| *s) {
            self.bad(format!("the stack {} bytes below `rsp` may still hold a secret, or a register of the caller; push 0 over it", 8 * (n + 1)));
        }
    }
    /// How many bytes, and where, shows in the time. The bytes themselves do not.
    fn rep(&mut self, k: &Kinds, t: &mut Taint, copy: bool) {
        let at = |base| Mem { size: 1, base, index: None, disp: 0 };
        if t.regs[RCX as usize] {
            self.bad("the number of bytes in rcx depends on a secret".into());
        }
        if !copy && t.regs[RAX as usize] {
            self.bad("`rep stosb` of a secret byte: Intel takes it off the list of instructions whose time does not depend on their data; store it in a loop".into());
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
            Vector::Load(d, m) | Vector::Vload(d, m) => (d, self.region(k, t, &m).is_none_or(|p| t.mem[p])),
            Vector::Store(m, s) | Vector::Vstore(m, s) => {
                if let Some(p) = self.region(k, t, &m) {
                    t.mem[p] |= t.regs[s as usize];
                }
                return;
            }
            Vector::Movq(d, s) | Vector::Pmovmskb(d, s) | Vector::Vpbroadcastb(d, s) | Vector::Vpmovmskb(d, s) | Vector::Vwords(_, d, s, _) => (d, t.regs[s as usize]),
            Vector::Shuffle(d, s, _) => (d, t.regs[s as usize]),
            Vector::Four(Four::Rounds, d, s) => (d, [d, s, crate::model::XMM0].iter().any(|r| t.regs[*r as usize])),
            Vector::Punpcklqdq(d, s) | Vector::Pcmpeqb(d, s) | Vector::Four(_, d, s) | Vector::Along(d, s, _) => (d, t.regs[d as usize] || t.regs[s as usize]),
            Vector::Vlanes(_, d, ..) if v.zeroing() => (d, false),
            Vector::Vlanes(_, d, a, b) | Vector::Vhalves(d, a, b, _) => (d, t.regs[a as usize] || t.regs[b as usize]),
            // The lower halves stay as they are. A `ret` comes only after this, so no upper half keeps a secret.
            Vector::Vzeroupper => return,
        };
        t.regs[to as usize] = hot;
        t.old[to as usize] = false;
    }
    fn item(&mut self, k: &Kinds, t: &mut Taint, i: &Kind) {
        match i {
            Kind::Vector(v) => self.vector(k, t, v),
            Kind::Ins(x) => self.ins(k, t, x),
            Kind::Call(n) => self.call(k, t, n),
            Kind::Push(r) => {
                if let Some(s) = t.slots.get_mut(t.stack.len()) {
                    *s = t.regs[*r as usize] || t.old[*r as usize];
                }
                t.stack.push(t.regs[*r as usize]);
            }
            Kind::Pop(r) => {
                t.regs[*r as usize] = t.stack.pop().unwrap_or(true);
                t.old[*r as usize] = t.slots.get(t.stack.len()).is_some_and(|s| *s);
            }
            Kind::Rep { copy } => self.rep(k, t, *copy),
            Kind::Port { write, .. } => {
                if *write && t.regs[RAX as usize] {
                    self.bad("this sends a secret to a device".into());
                }
                self.ins(k, t, &i.logged().unwrap().0);
            }
            Kind::Jcc(..) if t.flags => self.bad("this jump depends on a secret".into()),
            Kind::Ret => self.wiped(t),
            Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_) | Kind::Jcc(..) | Kind::Jmp(_) => {}
        }
    }
}

/// `at` is what `flow` knows on arrival at each line.
pub fn check(b: &Block, rs: &[Region], callees: &Callees, at: &[Kinds]) -> Vec<Diag> {
    if b.secret.is_empty() {
        return vec![];
    }
    let is = |n: &str| b.secret.iter().any(|s| s.0 == n);
    let none = [false; ALL_REGS];
    let mut start = Taint { regs: none, flags: false, mem: rs.iter().map(|r| is(&r.name)).collect(), stack: vec![], old: none, slots: vec![] };
    for x in b.ins.iter().filter(|x| matches!(x.ty, Ty::Int(_))) {
        start.regs[x.reg.0 as usize] = is(&x.name);
    }
    if b.wipe.is_some() {
        // Of an input of 8 bits the other 56 are unknown.
        start.old = std::array::from_fn(|r| !b.ins.iter().any(|x| x.reg == (r as u8, 64)));
        start.flags = true;
        start.slots = vec![false; b.stack as usize / 8];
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
        Walk { b, callees, rs, line: 0, errs: vec![] }.item(&at[i], &mut new, kind);
        if let Kind::Jcc(_, l) | Kind::Jmp(l) = kind {
            todo.push((target(b, l).unwrap(), new.clone()));
        }
        if !matches!(kind, Kind::Jmp(_) | Kind::Ret) {
            todo.push((i + 1, new));
        }
    }
    // Once more over the settled facts, so that each problem is reported once.
    let mut w = Walk { b, callees, rs, line: 0, errs: vec![] };
    for (i, it) in b.body.iter().enumerate() {
        w.line = it.line;
        if let Some(mut t) = seen[i].clone() {
            w.item(&at[i], &mut t, &it.kind);
        }
    }
    w.errs
}
