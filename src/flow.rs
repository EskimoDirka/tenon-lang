//! Control-flow shape, and what each register holds, without any solver.
//!
//! TRUSTED.
use crate::contract::{regions, regs_in, Region};
use crate::model::{Op, RSP};
use crate::syntax::*;
use crate::Diag;
use std::collections::BTreeSet;

/// `Int(k)`: the low `k` bits are known; `Int(0)` is junk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Know {
    Int(u8),
    Ptr(usize),
}
#[derive(Clone, PartialEq, Debug)]
pub struct Kinds {
    pub regs: [Know; 16],
    pub flags: bool,
}
impl Kinds {
    /// What is known on both of two ways in.
    fn meet(&self, o: &Kinds) -> Kinds {
        let mut r = self.clone();
        for i in 0..16 {
            r.regs[i] = match (self.regs[i], o.regs[i]) {
                (a, b) if a == b => a,
                (Know::Int(a), Know::Int(b)) => Know::Int(a.min(b)),
                _ => Know::Int(0),
            };
        }
        r.flags &= o.flags;
        r
    }
}

pub struct LoopInfo {
    /// Last item in the loop's range (its last jump back).
    pub end: usize,
    pub regs: BTreeSet<u8>,
    pub regions: BTreeSet<usize>,
}
pub struct Flow {
    /// What is known on arrival at each body item, whichever way it was reached.
    pub at: Vec<Kinds>,
    pub loops: Vec<Option<LoopInfo>>,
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
    if b.body[n - 1].kind != Kind::Ret {
        return bad(n - 1, "the last instruction must be `ret`".into());
    }
    let mut ends = vec![None; n];
    let mut jumps = vec![];
    let mut used = vec![false; n];
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Label(l) | Kind::Loop { name: l, .. } if target(b, l) != Some(i) => {
                return bad(i, format!("label `@{l}` is defined twice"));
            }
            Kind::Jcc(_, l) => {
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
        if i > 0 && b.body[i - 1].kind == Kind::Ret && !matches!(it.kind, Kind::Label(_) | Kind::Loop { .. }) {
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
    Ok(ends)
}

struct Step<'a> {
    rs: &'a [Region],
    line: usize,
    errs: Vec<Diag>,
}
impl Step<'_> {
    fn bad(&mut self, code: &'static str, m: String) {
        self.errs.push(Diag::new(code, self.line, m));
    }
    /// A register read as an integer.
    fn int(&mut self, k: &Kinds, r: Reg) {
        match k.regs[r.0 as usize] {
            _ if r.0 == RSP => self.bad("E-PTR", "rsp cannot be used as an operand".into()),
            Know::Ptr(p) => {
                let m = format!("{} points into `{}`; it cannot be used as a number", reg_name(r), self.rs[p].name);
                self.bad("E-PTR", m)
            }
            Know::Int(n) if n < r.1 => {
                let m = if n == 0 {
                    format!("{} holds an unknown value here", reg_name(r))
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
            Know::Ptr(p) if write && !self.rs[p].mutable => {
                self.bad("E-WRITE", format!("`{}` is read-only", self.rs[p].name))
            }
            Know::Ptr(_) => {}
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
                Know::Ptr(p) => Some(p),
                _ => None,
            },
            _ => None,
        };
        let zeroing = i.op == Op::Xor && i.dst == i.src && matches!(i.dst, Opnd::Reg((r, _)) if r != RSP);
        let mut result = None; // region, when the result is a pointer
        if i.op == Op::Mov && matches!(i.dst, Opnd::Reg(_)) && ptr(k, &i.src).is_some() {
            result = ptr(k, &i.src);
        } else if i.op == Op::Add && ptr(k, &i.dst).is_some() {
            result = ptr(k, &i.dst);
            self.read(k, &i.src);
        } else if !zeroing {
            self.read(k, &i.src);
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
        if i.op.sets_flags() {
            k.flags = result.is_none(); // flags of pointer arithmetic depend on the address
        }
        if let (Opnd::Reg((r, w)), true) = (i.dst, i.op.writes_dst()) {
            if r == RSP {
                return self.bad("E-PTR", "rsp changes only through push, pop, call and ret".into());
            }
            k.regs[r as usize] = match (result, k.regs[r as usize]) {
                (Some(p), _) => Know::Ptr(p),
                (_, Know::Int(n)) if w < 32 => Know::Int(n.max(w)),
                _ if w < 32 => Know::Int(w),
                _ => Know::Int(64),
            };
        }
    }
}

pub fn analyze(b: &Block) -> Result<Flow, Vec<Diag>> {
    let ends = shape(b).map_err(|e| vec![e])?;
    let rs = regions(b);
    let mut start = Kinds { regs: [Know::Int(0); 16], flags: false };
    let mut nth = 0;
    for x in &b.ins {
        start.regs[x.reg.0 as usize] = match x.ty {
            Ty::Int(w) => Know::Int(w),
            Ty::Region { .. } => {
                nth += 1;
                Know::Ptr(nth - 1)
            }
        };
    }
    let n = b.body.len();
    let mut at: Vec<Option<Kinds>> = vec![None; n];
    let mut errs = vec![];
    let mut todo = vec![(0, start)];
    // Knowledge only ever shrinks, so this ends.
    while let Some((i, k)) = todo.pop() {
        let new = match &at[i] {
            Some(old) => old.meet(&k),
            None => k,
        };
        if at[i].as_ref() == Some(&new) {
            continue;
        }
        at[i] = Some(new.clone());
        let mut k = new;
        let mut s = Step { rs: &rs, line: 0, errs: vec![] };
        match &b.body[i].kind {
            Kind::Ret => continue,
            Kind::Ins(x) => s.ins(&mut k, x),
            Kind::Loop { .. } => k.flags = false,
            Kind::Jcc(_, l) => todo.push((target(b, l).unwrap(), k.clone())),
            Kind::Label(_) => {}
        }
        todo.push((i + 1, k));
    }
    if let Some(i) = at.iter().position(|k| k.is_none()) {
        return Err(vec![Diag::new("E-FLOW", b.body[i].line, "unreachable code")]);
    }
    let at: Vec<Kinds> = at.into_iter().flatten().collect();
    // Second pass over the settled facts, so each problem is reported once.
    let mut wrote_flags = false;
    for (it, k) in b.body.iter().zip(&at) {
        let mut s = Step { rs: &rs, line: it.line, errs: vec![] };
        match &it.kind {
            Kind::Ins(x) => {
                wrote_flags |= x.op.sets_flags();
                s.ins(&mut k.clone(), x)
            }
            Kind::Jcc(..) if !k.flags => s.bad("E-FLAG", "the flags are unknown here".into()),
            Kind::Loop { inv, dec, .. } => {
                for c in inv.iter().chain([dec]) {
                    s.line = c.line;
                    let mut used = vec![];
                    regs_in(&c.e, &mut used);
                    used.into_iter().for_each(|r| s.int(k, r));
                }
            }
            Kind::Ret => {
                for o in &b.outs {
                    match k.regs[o.reg.0 as usize] {
                        Know::Ptr(_) => s.bad("E-PTR", format!("`{}` would return a pointer", o.name)),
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
    if b.stack != 0 {
        errs.push(Diag::new("E-STACK", b.stack_line, "this body uses 0 bytes of stack; write `stack 0`"));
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
    if !errs.is_empty() {
        return Err(errs);
    }
    let loops = ends.iter().enumerate().map(|(h, e)| e.map(|end| writes(b, &at, h, end))).collect();
    Ok(Flow { at, loops })
}

/// Everything a loop's range may write.
fn writes(b: &Block, at: &[Kinds], h: usize, end: usize) -> LoopInfo {
    let mut info = LoopInfo { end, regs: BTreeSet::new(), regions: BTreeSet::new() };
    for i in h..=end {
        if let Kind::Ins(x) = &b.body[i].kind {
            match x.dst {
                _ if !x.op.writes_dst() => {}
                Opnd::Reg((r, _)) => {
                    info.regs.insert(r);
                }
                Opnd::Mem(m) => match at[i].regs[m.base as usize] {
                    Know::Ptr(p) => {
                        info.regions.insert(p);
                    }
                    k => unreachable!("store through {k:?}"),
                },
                Opnd::Imm(_) => unreachable!(),
            }
        }
    }
    info
}
