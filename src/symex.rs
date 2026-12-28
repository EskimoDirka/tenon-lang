//! Walks every path of a block symbolically and lists what must be proved.
//!
//! TRUSTED. Loops are cut at their heads: each way in is followed separately,
//! everything the loop writes is forgotten, and only the `inv` lines are kept.
use crate::contract::*;
use crate::flow::{target, Flow, Know};
use crate::model::{self, Flags};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Val {
    Int(T),
    Ptr(usize, T), // region, byte offset
}
#[derive(Clone)]
pub struct Fact {
    pub f: Formula,
    /// Mentions memory contents, so it may not support an L0 claim.
    pub mem: bool,
}
impl Fact {
    pub fn new(f: Formula) -> Fact {
        Fact { mem: reads_memory(f.m), f }
    }
}
pub struct Ob {
    pub l0: bool,
    pub d: Diag,
    pub goal: Formula,
    pub facts: Vec<Fact>,
    pub cands: Vec<T>,
    /// Values worth showing in a counterexample.
    pub show: Vec<(String, T)>,
    pub access: Option<Access>,
}
#[derive(Clone)]
pub struct Access {
    pub region: usize,
    pub off: T,
    pub size: u8,
}

/// The state every run starts from.
pub struct Entry {
    pub regions: Vec<Region>,
    pub names: HashMap<String, T>,
    pub regs: [Val; 16],
    pub mem: Vec<T>,
    /// Region sizes in bytes.
    pub bytes: Vec<T>,
    pub facts: Vec<Fact>,
    /// `need` lines must be defined.
    pub defined: Vec<Ob>,
}

pub fn entry(b: &Block) -> Entry {
    let rs = regions(b);
    let mut regs = [Val::Int(bool(true)); 16].map(|_| Val::Int(var(64)));
    let mut names = HashMap::new();
    let mut nth = 0;
    for x in &b.ins {
        let r = &mut regs[x.reg.0 as usize];
        match (&x.ty, *r) {
            (Ty::Int(w), Val::Int(v)) => {
                names.insert(x.name.clone(), zx(64, ext(w - 1, 0, v)));
            }
            _ => {
                *r = Val::Ptr(nth, b64(0));
                nth += 1;
            }
        }
    }
    let mem: Vec<T> = rs.iter().map(|_| arr_var()).collect();
    let bytes = rs.iter().map(|r| elem_off(len_term(&r.len, &names), r.elem)).collect();
    // Regions do not wrap, so a length times its element size fits in 64 bits.
    let mut facts: Vec<Fact> = rs
        .iter()
        .map(|r| Fact::new(Formula::plain(ule(len_term(&r.len, &names), b64(u64::MAX / r.elem as u64)))))
        .collect();
    let mut defined = vec![];
    for c in &b.need {
        let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &mem, entry: &mem };
        let (f, def) = cx.formula(&c.e);
        defined.extend(def.into_iter().map(|g| undefined(c, g, &facts)));
        facts.push(Fact::new(f));
    }
    Entry { regions: rs, names, regs, mem, bytes, facts, defined }
}

pub fn undefined(c: &Clause, goal: Formula, facts: &[Fact]) -> Ob {
    let m = format!("`{}` can overflow or read outside a region", print_expr(&c.e));
    Ob {
        l0: false,
        d: Diag::new("C-UNDEF", c.line, m),
        goal,
        facts: facts.to_vec(),
        cands: vec![],
        show: vec![],
        access: None,
    }
}

#[derive(Clone)]
struct State {
    regs: [Val; 16],
    flags: Option<Flags>,
    mem: Vec<T>,
    facts: Vec<Fact>,
    cands: Vec<T>,
    /// Loops we are inside, with the measure at the head of this pass.
    active: Vec<(usize, T)>,
}

pub struct Exec<'a> {
    b: &'a Block,
    flow: &'a Flow,
    e: &'a Entry,
    pub obs: Vec<Ob>,
    /// Declared clobbers seen to differ at some `ret`.
    changed: [bool; 16],
    steps: usize,
}
const MAX_STEPS: usize = 20_000;

type Res = Result<(), Diag>;

pub fn run(b: &Block, flow: &Flow, e: &Entry) -> Result<Vec<Ob>, Diag> {
    let mut x = Exec { b, flow, e, obs: vec![], changed: [false; 16], steps: 0 };
    let st = State {
        regs: e.regs,
        flags: None,
        mem: e.mem.clone(),
        facts: e.facts.clone(),
        cands: vec![],
        active: vec![],
    };
    x.walk(0, st)?;
    for r in &b.clobber {
        if !x.changed[*r as usize] {
            let m = format!("{} always keeps its entry value; do not list it", reg_name((*r, 64)));
            return Err(Diag::new("E-CLOBBER", b.clobber_line, m));
        }
    }
    Ok(x.obs)
}

fn low(v: T, w: u8) -> T {
    ext(w - 1, 0, v)
}

impl Exec<'_> {
    fn int(&self, st: &State, r: Reg) -> T {
        match st.regs[r.0 as usize] {
            Val::Int(v) => low(v, r.1),
            Val::Ptr(..) => panic!("flow analysis let a pointer be read as a number"),
        }
    }
    fn show(&self, st: &State, regs: &[Reg]) -> Vec<(String, T)> {
        let known = regs.iter().filter(|r| matches!(st.regs[r.0 as usize], Val::Int(_)));
        known.map(|r| (reg_name(*r), zx(64, self.int(st, *r)))).collect()
    }
    fn ob(&mut self, st: &State, l0: bool, d: Diag, goal: Formula, show: &[Reg]) {
        let show = self.show(st, show);
        self.obs.push(Ob { l0, d, goal, facts: st.facts.clone(), cands: st.cands.clone(), show, access: None });
    }

    /// Resolve an address, require it to be in bounds, then rely on that.
    fn access(&mut self, st: &mut State, m: &Mem, line: usize) -> (usize, T) {
        let Val::Ptr(r, base) = st.regs[m.base as usize] else { panic!("flow analysis let a number be an address") };
        let index = m.index.map(|(i, s)| (self.int(st, (i, 64)), s));
        let off = model::address(base, index, m.disp);
        let goal = Formula::plain(model::in_bounds(off, m.size, self.e.bytes[r]));
        let text = format!("this access can leave `{}`", self.e.regions[r].name);
        let regs: Vec<Reg> = m.index.iter().map(|i| (i.0, 64)).collect();
        self.ob(st, true, Diag::new("E-BOUNDS", line, text), goal.clone(), &regs);
        self.obs.last_mut().unwrap().access = Some(Access { region: r, off, size: m.size });
        st.facts.push(Fact::new(goal));
        let lg = self.e.regions[r].elem.trailing_zeros() as u8;
        for k in 0..m.size {
            let c = shr(add(off, b64(k as u64)), lg);
            if !st.cands.contains(&c) {
                st.cands.push(c);
            }
        }
        (r, off)
    }

    /// Contract-line context at this point. Names may be extended with outputs.
    fn formula(&self, st: &State, names: &HashMap<String, T>, e: &Expr) -> (Formula, Vec<Formula>) {
        let reg = |r| zx(64, self.int(st, r));
        self.cx(st, names, &reg).formula(e)
    }
    fn cx<'a>(&'a self, st: &'a State, names: &'a HashMap<String, T>, reg: &'a dyn Fn(Reg) -> T) -> Cx<'a> {
        Cx { b: self.b, regions: &self.e.regions, names, reg, now: &st.mem, entry: &self.e.mem }
    }
    fn measure(&self, st: &State, e: &Expr) -> (T, Vec<Formula>) {
        let reg = |r| zx(64, self.int(st, r));
        self.cx(st, &self.e.names, &reg).int(e)
    }

    fn walk(&mut self, mut i: usize, mut st: State) -> Res {
        let b = self.b;
        loop {
            self.steps += 1;
            if self.steps > MAX_STEPS {
                return Err(Diag::new("E-UNKNOWN", b.line, "too many paths through this block; split it"));
            }
            let line = b.body[i].line;
            match &b.body[i].kind {
                Kind::Label(_) => {}
                Kind::Loop { .. } => {
                    if !self.head(i, &mut st)? {
                        return Ok(());
                    }
                }
                Kind::Jcc(c, l) => {
                    let f = st.flags.expect("flow analysis let unknown flags be read");
                    let t = model::taken(*c, &f);
                    let mut yes = st.clone();
                    yes.facts.push(Fact::new(Formula::plain(t)));
                    st.facts.push(Fact::new(Formula::plain(not(t))));
                    if as_bool(t) != Some(false) {
                        self.walk(target(b, l).unwrap(), yes)?;
                    }
                    if as_bool(t) == Some(true) {
                        return Ok(());
                    }
                }
                Kind::Ret => {
                    self.ret(st, line);
                    return Ok(());
                }
                Kind::Ins(x) => self.ins(&mut st, x, line),
            }
            i += 1;
        }
    }

    fn ins(&mut self, st: &mut State, x: &Ins, line: usize) {
        let w = x.width();
        // Pointer results: copy, or offset by a number.
        if let (Opnd::Reg((d, 64)), true) = (x.dst, x.op.writes_dst()) {
            if let (model::Op::Mov, Opnd::Reg((s, 64))) = (x.op, x.src) {
                if let v @ Val::Ptr(..) = st.regs[s as usize] {
                    st.regs[d as usize] = v;
                    return;
                }
            }
            if let (model::Op::Add, Val::Ptr(r, off)) = (x.op, st.regs[d as usize]) {
                let v = self.read(st, &x.src, 64, line);
                st.regs[d as usize] = Val::Ptr(r, add(off, v));
                st.flags = None;
                return;
            }
        }
        // `xor r, r` is 0 whatever r held, so do not look at it.
        let zeroing = x.op == model::Op::Xor && x.dst == x.src;
        let zero = zeroing.then(|| bv(w, 0));
        let mut b = zero.unwrap_or_else(|| self.read(st, &x.src, w, line));
        if x.op == model::Op::Movzx {
            b = zx(32, b);
        }
        let mut place = None;
        let a = match (&x.dst, zero) {
            (_, Some(z)) => Some(z),
            (Opnd::Mem(m), _) => {
                let (r, off) = self.access(st, m, line);
                place = Some((r, off));
                x.op.reads_dst().then(|| self.load(st, r, off, m.size))
            }
            (Opnd::Reg(r), _) => x.op.reads_dst().then(|| self.int(st, *r)),
            (Opnd::Imm(_), _) => unreachable!(),
        };
        let (result, flags) = model::exec(x.op, a, b);
        if flags.is_some() {
            st.flags = flags;
        }
        match (result, place, x.dst) {
            (Some(v), Some((r, off)), _) => st.mem[r] = store_n(st.mem[r], off, v),
            (Some(v), None, Opnd::Reg((r, _))) => {
                let old = match st.regs[r as usize] {
                    Val::Int(o) => o,
                    Val::Ptr(..) => var(64), // the kept high bits come from an address
                };
                st.regs[r as usize] = Val::Int(model::write_reg(old, v));
            }
            _ => {}
        }
    }
    fn read(&mut self, st: &mut State, o: &Opnd, w: u8, line: usize) -> T {
        match o {
            Opnd::Reg(r) => self.int(st, *r),
            Opnd::Imm(v) => bv(w, *v),
            Opnd::Mem(m) => {
                let (r, off) = self.access(st, m, line);
                self.load(st, r, off, m.size)
            }
        }
    }
    /// The loaded value gets a name, so L0 can use it without its contents.
    fn load(&mut self, st: &mut State, r: usize, off: T, size: u8) -> T {
        let v = var(8 * size);
        st.facts.push(Fact { f: Formula::plain(eq(v, load(st.mem[r], off, size))), mem: true });
        v
    }

    /// Arrive at a loop head. Returns false when this path ends here.
    fn head(&mut self, i: usize, st: &mut State) -> Result<bool, Diag> {
        let b = self.b;
        let Kind::Loop { inv, dec, .. } = &b.body[i].kind else { unreachable!() };
        let info = self.flow.loops[i].as_ref().unwrap();
        let back = st.active.iter().find(|a| a.0 == i).copied();
        let when = if back.is_some() { "after a pass through the loop" } else { "when the loop is first reached" };
        for c in inv {
            let (f, def) = self.formula(st, &self.e.names, &c.e);
            let l0 = !reads_memory(f.m);
            for g in def.into_iter().filter(|_| l0) {
                self.obs.push(Ob { l0, ..undefined(c, g, &st.facts) });
            }
            let mut regs = vec![];
            regs_in(&c.e, &mut regs);
            let m = format!("`{}` can be false {when}", print_expr(&c.e));
            self.ob(st, l0, Diag::new("E-INV", c.line, m), f.clone(), &regs);
            st.facts.push(Fact::new(f));
        }
        if let Some((_, before)) = back {
            let (now, _) = self.measure(st, &dec.e);
            let mut regs = vec![];
            regs_in(&dec.e, &mut regs);
            let m = format!("`{}` may not get smaller on a pass through the loop", print_expr(&dec.e));
            self.ob(st, false, Diag::new("E-DEC", dec.line, m), Formula::plain(ult(now, before)), &regs);
            return Ok(false);
        }
        for r in &info.regs {
            st.regs[*r as usize] = match self.flow.at[i].regs[*r as usize] {
                Know::Ptr(p) => Val::Ptr(p, var(64)),
                Know::Int(_) => Val::Int(var(64)),
            };
        }
        for r in &info.regions {
            st.mem[*r] = arr_var();
        }
        st.flags = None;
        for c in inv {
            let (f, def) = self.formula(st, &self.e.names, &c.e);
            self.obs.extend(def.into_iter().map(|g| undefined(c, g, &st.facts)));
            st.facts.push(Fact::new(f));
        }
        let (d, def) = self.measure(st, &dec.e);
        self.obs.extend(def.into_iter().map(|g| undefined(dec, g, &st.facts)));
        st.active.push((i, d));
        Ok(true)
    }

    fn ret(&mut self, mut st: State, line: usize) {
        let b = self.b;
        for r in LISTED {
            if b.outs.iter().any(|o| o.reg.0 == r) || st.regs[r as usize] == self.e.regs[r as usize] {
                continue;
            }
            self.changed[r as usize] = true;
            if b.clobber.contains(&r) {
                continue;
            }
            let goal = match (st.regs[r as usize], self.e.regs[r as usize]) {
                (Val::Int(x), Val::Int(y)) => eq(x, y),
                (Val::Ptr(p, x), Val::Ptr(q, y)) if p == q => eq(x, y),
                _ => bool(false),
            };
            let first = b.body.iter().find(|i| match &i.kind {
                Kind::Ins(x) => x.op.writes_dst() && matches!(x.dst, Opnd::Reg((d, _)) if d == r),
                _ => false,
            });
            let n = reg_name((r, 64));
            let m = format!("{n} may differ from its entry value at the `ret` on line {line}, but `clobber` does not list it");
            let d = Diag::new("E-CLOBBER", first.map_or(line, |i| i.line), m);
            self.ob(&st, true, d, Formula::plain(goal), &[]);
        }
        let mut names = self.e.names.clone();
        for o in &b.outs {
            names.insert(o.name.clone(), zx(64, self.int(&st, o.reg)));
        }
        let outs: Vec<Reg> = b.outs.iter().map(|o| o.reg).collect();
        for c in &b.give {
            // Being defined is a property of the header, checked with the contract.
            let (f, _) = self.formula(&st, &names, &c.e);
            let m = format!("`{}` can be false at the `ret` on line {line}", print_expr(&c.e));
            self.ob(&st, false, Diag::new("E-GIVE", c.line, m), f.clone(), &outs);
            st.facts.push(Fact::new(f));
        }
    }
}
