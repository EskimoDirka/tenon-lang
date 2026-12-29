//! Walks every path of a block symbolically and lists what must be proved.
//!
//! TRUSTED. Loops are cut at their heads: each way in is followed separately,
//! everything the loop writes is forgotten, and only the `inv` lines are kept.
use crate::contract::*;
use crate::calls::regs_written;
use crate::flow::{target, Flow, Know};
use crate::model::{self, Flags, Op};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Val {
    Int(T),
    Ptr(usize, T), // region, byte offset
    /// A vector register.
    Vec(model::Bytes),
}
/// Nothing is known about register `r`.
fn junk(r: usize) -> Val {
    if r < model::XMM0 as usize {
        Val::Int(var(64))
    } else {
        Val::Vec(std::array::from_fn(|_| var(8)))
    }
}
#[derive(Clone)]
pub struct Fact {
    pub f: Formula,
    /// Mentions memory contents, so it may not support an L0 claim.
    pub mem: bool,
    /// Promised by a callee, so it holds only if the callee is proven.
    pub promised: bool,
    /// How a callee's element numbers relate to ours.
    pub views: Vec<View>,
    /// This fact says that a number is below a small constant, so its values can be tried one by one.
    pub small: Option<(T, u8)>,
    /// Says what a vector load or `bsf` found.
    pub vector: bool,
}
impl Fact {
    pub fn new(f: Formula) -> Fact {
        Fact { mem: reads_memory(f.m), f, promised: false, views: vec![], small: None, vector: false }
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
    pub regs: [Val; model::ALL_REGS],
    pub mem: Vec<T>,
    /// Region sizes in bytes.
    pub bytes: Vec<T>,
    pub facts: Vec<Fact>,
    /// `need` lines must be defined.
    pub defined: Vec<Ob>,
}

pub fn entry(b: &Block) -> Entry {
    let rs = regions(b);
    let mut regs = std::array::from_fn(junk);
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
    // Regions lie in mapped memory, so a length times its element size stays far below 2^64.
    let mut facts: Vec<Fact> = rs
        .iter()
        .map(|r| Fact::new(Formula::plain(ule(len_term(&r.len, &names), b64(model::MAX_REGION / r.elem as u64)))))
        .collect();
    let mut defined = vec![];
    for c in &b.need {
        let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &mem, entry: &mem, view: &[] };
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
pub struct State {
    pub regs: [Val; model::ALL_REGS],
    pub flags: Flags,
    pub mem: Vec<T>,
    /// Registers saved by `push`, oldest first.
    pub stack: Vec<Val>,
    pub facts: Vec<Fact>,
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
    changed: [bool; model::ALL_REGS],
    steps: usize,
    /// Body item to watch, and the state of each path that arrives there.
    watch: Option<usize>,
    seen: Vec<State>,
    /// Where each unknown value came from, for people and agents to read.
    pub labels: HashMap<T, String>,
}
const MAX_STEPS: usize = 20_000;

type Res = Result<(), Diag>;

fn start<'a>(b: &'a Block, flow: &'a Flow, e: &'a Entry, watch: Option<usize>) -> (Exec<'a>, State) {
    let x = Exec { b, flow, e, obs: vec![], changed: [false; model::ALL_REGS], steps: 0, watch, seen: vec![], labels: HashMap::new() };
    let st = State {
        regs: e.regs,
        flags: Flags::default(),
        mem: e.mem.clone(),
        stack: vec![],
        facts: e.facts.clone(),
        cands: vec![],
        active: vec![],
    };
    (x, st)
}

/// Every state in which the walk arrives at body item `at`, and the names of unknown values.
pub fn arrivals(b: &Block, flow: &Flow, e: &Entry, at: usize) -> Result<(Vec<State>, HashMap<T, String>), Diag> {
    let (mut x, st) = start(b, flow, e, Some(at));
    x.walk(0, st)?;
    Ok((x.seen, x.labels))
}

pub fn run(b: &Block, flow: &Flow, e: &Entry) -> Result<Vec<Ob>, Diag> {
    let (mut x, st) = start(b, flow, e, None);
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
            _ => panic!("flow analysis let something else be read as a number"),
        }
    }
    fn bytes(&self, st: &State, r: u8) -> model::Bytes {
        match st.regs[r as usize] {
            Val::Vec(v) => v,
            _ => panic!("not a vector register"),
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
        Cx { b: self.b, regions: &self.e.regions, names, reg, now: &st.mem, entry: &self.e.mem, view: &[] }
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
            if self.watch == Some(i) {
                self.seen.push(st.clone());
            }
            match &b.body[i].kind {
                Kind::Label(_) => {}
                Kind::Jmp(l) => {
                    i = target(b, l).unwrap();
                    continue;
                }
                Kind::Push(r) => st.stack.push(st.regs[*r as usize]),
                Kind::Pop(r) => st.regs[*r as usize] = st.stack.pop().expect("flow analysis let an empty stack be popped"),
                Kind::Call(n) => self.call(&mut st, n, line),
                Kind::Rep { copy } => self.rep(&mut st, *copy, line),
                Kind::Loop { .. } => {
                    if !self.head(i, &mut st)? {
                        return Ok(());
                    }
                }
                Kind::Jcc(c, l) => {
                    let t = model::taken(*c, &st.flags);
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
                Kind::Vector(v) => self.vector(&mut st, v, line),
            }
            i += 1;
        }
    }

    fn ins(&mut self, st: &mut State, x: &Ins, line: usize) {
        let w = x.width();
        // Pointer results: copy, or offset by a number.
        if let (Opnd::Reg((d, 64)), true) = (x.dst, x.op.writes_dst()) {
            match (x.op, x.src, st.regs[d as usize]) {
                (Op::Mov, Opnd::Reg((s, 64)), _) if matches!(st.regs[s as usize], Val::Ptr(..)) => {
                    st.regs[d as usize] = st.regs[s as usize];
                    return;
                }
                (Op::Add | Op::Sub, _, Val::Ptr(r, off)) => {
                    let v = self.read(st, &x.src, 64, line);
                    st.regs[d as usize] = Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { sub(off, v) });
                    st.flags = Flags::default();
                    return;
                }
                (Op::Lea, Opnd::Mem(m), _) => {
                    let index = m.index.map(|(i, s)| (self.int(st, (i, 64)), s));
                    let at = |base| model::address(base, index, m.disp);
                    st.regs[d as usize] = match st.regs[m.base as usize] {
                        Val::Ptr(r, off) => Val::Ptr(r, at(off)),
                        Val::Int(v) => Val::Int(at(v)),
                        Val::Vec(_) => unreachable!("an address starts with a 64-bit register"),
                    };
                    return;
                }
                _ => {}
            }
        }
        // `xor r, r` is 0 whatever r held, so do not look at it.
        let zeroing = x.op == Op::Xor && x.dst == x.src;
        let zero = zeroing.then(|| bv(w, 0));
        let mut b = zero.unwrap_or_else(|| self.read(st, &x.src, w, line));
        if x.op == Op::Movzx {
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
        let mut first = None;
        if x.op == Op::Bsf {
            let (Opnd::Reg(r), goal) = (x.src, Formula::plain(not(eq(b, bv(w, 0))))) else { unreachable!() };
            let text = format!("{} can be 0 here, and `bsf` of 0 gives an unknown value", reg_name(r));
            self.ob(st, true, Diag::new("E-JUNK", line, text), goal.clone(), &[r]);
            st.facts.push(Fact::new(goal));
            let r = var(w);
            let n = self.labels.len();
            self.labels.insert(r, format!("bsf{n}"));
            for f in model::is_first_bit(r, b).into_iter().filter(|f| as_bool(*f) != Some(true)) {
                let small = (f == ult(r, bv(w, w as u64))).then_some((r, w));
                st.facts.push(Fact { small, vector: small.is_none(), ..Fact::new(Formula::plain(f)) });
            }
            first = Some(r);
        }
        let mut out = model::exec(x.op, a, b, &st.flags);
        out.val = first.or(out.val);
        st.flags = out.flags;
        if let Some(h) = out.high {
            st.regs[model::RDX as usize] = Val::Int(h);
        }
        match (out.val, place, x.dst) {
            (Some(v), Some((r, off)), _) => st.mem[r] = store_n(st.mem[r], off, v),
            (Some(v), None, Opnd::Reg((r, _))) => {
                let old = match st.regs[r as usize] {
                    Val::Int(o) => o,
                    _ => var(64), // the kept high bits come from an address
                };
                st.regs[r as usize] = Val::Int(model::write_reg(old, v));
            }
            _ => {}
        }
    }
    fn vector(&mut self, st: &mut State, v: &Vector, line: usize) {
        let (to, val) = match *v {
            Vector::Load(d, m) => {
                let (r, off) = self.access(st, &m, line);
                let at = |k: usize| add(off, b64(k as u64));
                let from = st.facts.len();
                let bytes = std::array::from_fn(|k| self.load(st, r, at(k), 1));
                st.facts[from..].iter_mut().for_each(|f| f.vector = true);
                (d, Val::Vec(bytes))
            }
            Vector::Store(m, s) => {
                let (r, off) = self.access(st, &m, line);
                let bytes = self.bytes(st, s).into_iter().enumerate();
                st.mem[r] = bytes.fold(st.mem[r], |mem, (k, b)| store(mem, add(off, b64(k as u64)), b));
                return;
            }
            Vector::Movq(d, s) => (d, Val::Vec(model::movq(self.int(st, (s, 64))))),
            Vector::Punpcklqdq(d, s) => (d, Val::Vec(model::punpcklqdq(self.bytes(st, d), self.bytes(st, s)))),
            Vector::Pcmpeqb(d, s) => (d, Val::Vec(model::pcmpeqb(self.bytes(st, d), self.bytes(st, s)))),
            Vector::Pmovmskb(d, s) => (d, Val::Int(model::write_reg(b64(0), model::pmovmskb(self.bytes(st, s))))),
        };
        st.regs[to as usize] = val;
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
        let is = Formula::plain(eq(v, load(st.mem[r], off, size)));
        st.facts.push(Fact { mem: true, ..Fact::new(is) });
        let n = self.labels.len();
        self.labels.insert(v, format!("load{n}"));
        v
    }

    /// `rep movsb` and `rep stosb`: all `rcx` bytes at once. What is read may not overlap
    /// what is written, else the CPU copies bytes that it has just written.
    fn rep(&mut self, st: &mut State, copy: bool, line: usize) {
        let count = (model::RCX, 64);
        let n = self.int(st, count);
        let mut part = |x: &mut Self, r: u8| {
            let Val::Ptr(p, off) = st.regs[r as usize] else { panic!("flow analysis let a number be an address") };
            let goal = Formula::plain(model::range_fits(off, n, x.e.bytes[p]));
            let text = format!("the rcx bytes from {} can leave `{}`", reg_name((r, 64)), x.e.regions[p].name);
            x.ob(st, true, Diag::new("E-BOUNDS", line, text), goal.clone(), &[count]);
            st.facts.push(Fact::new(goal));
            st.regs[r as usize] = Val::Ptr(p, add(off, n));
            (p, off)
        };
        let (to, at) = part(self, model::RDI);
        let new = if copy {
            let (from, src) = part(self, model::RSI);
            if from == to {
                let goal = Formula::plain(model::apart((at, n), (src, n)));
                let text = "the bytes that are read and written can overlap";
                self.ob(st, true, Diag::new("E-BOUNDS", line, text), goal.clone(), &[count]);
                st.facts.push(Fact::new(goal));
            }
            moved(st.mem[from], sub(src, at))
        } else {
            filled(self.int(st, (model::RAX, 8)))
        };
        st.mem[to] = splice(st.mem[to], at, n, new);
        st.regs[model::RCX as usize] = Val::Int(b64(0));
    }

    /// Require what the callee's header asks for, forget what it may change,
    /// and rely on what it gives. Its body is never looked at.
    fn call(&mut self, st: &mut State, name: &str, line: usize) {
        let c = &self.flow.callees[name].b;
        let rs = regions(c);
        let bad = |m: String| Diag::new("E-CALL", line, m);
        let mut names = HashMap::new();
        let mut at = vec![];
        for x in &c.ins {
            match (&x.ty, st.regs[x.reg.0 as usize]) {
                (Ty::Int(_), _) => {
                    names.insert(x.name.clone(), zx(64, self.int(st, x.reg)));
                }
                (Ty::Region { .. }, Val::Ptr(r, off)) => at.push((r, off)),
                (Ty::Region { .. }, _) => panic!("flow analysis let a number be passed as a region"),
            }
        }
        let show: Vec<Reg> = c.ins.iter().filter(|x| matches!(x.ty, Ty::Int(_))).map(|x| x.reg).collect();

        // Each region lies inside one of ours, and no other region overlaps a writable one.
        let mut parts = vec![];
        for (r, (p, off)) in rs.iter().zip(&at) {
            let n = len_term(&r.len, &names);
            let len = elem_off(n, r.elem);
            let goal = conj(ule(n, b64(model::MAX_REGION / r.elem as u64)), model::range_fits(*off, len, self.e.bytes[*p]));
            let m = format!("the bytes that `{name}` takes as `{}` can leave `{}`", r.name, self.e.regions[*p].name);
            self.ob(st, true, bad(m), Formula::plain(goal), &show);
            st.facts.push(Fact::new(Formula::plain(goal)));
            parts.push((*off, len));
        }
        for i in 0..rs.len() {
            for j in 0..i {
                if at[i].0 != at[j].0 || !(rs[i].mutable || rs[j].mutable) {
                    continue;
                }
                let goal = Formula::plain(model::apart(parts[i], parts[j]));
                let m = format!("the bytes that `{name}` takes as `{}` and `{}` can overlap", rs[j].name, rs[i].name);
                self.ob(st, true, bad(m), goal.clone(), &show);
                st.facts.push(Fact::new(goal));
            }
        }

        let views: Vec<View> = rs
            .iter()
            .zip(&at)
            .map(|(r, (p, off))| View { off: *off, outer: self.e.regions[*p].elem, inner: r.elem })
            .collect();
        let before: Vec<T> = at.iter().map(|(p, _)| st.mem[*p]).collect();
        let none = |_| unreachable!("a header line names no register");
        // L0 does not check a `need` about memory, so it cannot use what follows from one.
        let mut firm = true;
        for l in &c.need {
            let cx = Cx { b: c, regions: &rs, names: &names, reg: &none, now: &before, entry: &before, view: &views };
            let (f, _) = cx.formula(&l.e);
            let m = format!("`{name}` needs `{}`, which can be false here", print_expr(&l.e));
            firm &= !reads_memory(f.m);
            self.ob(st, !reads_memory(f.m), bad(m), f.clone(), &show);
            st.facts.push(Fact { views: views.clone(), ..Fact::new(f) });
        }

        for r in &c.clobber {
            st.regs[*r as usize] = junk(*r as usize);
        }
        for o in &c.outs {
            let v = var(64);
            st.regs[o.reg.0 as usize] = Val::Int(v);
            names.insert(o.name.clone(), zx(64, low(v, o.reg.1)));
            self.labels.insert(v, format!("{name}.{}@{line}", o.name));
        }
        st.flags = Flags::default();
        let mut now = before.clone();
        for (k, r) in rs.iter().enumerate().filter(|(_, r)| r.mutable) {
            now[k] = arr_var();
            self.labels.insert(now[k], format!("{name}.{}@{line}", r.name));
            let p = at[k].0;
            st.mem[p] = splice(st.mem[p], parts[k].0, parts[k].1, now[k]);
        }
        for l in &c.give {
            let cx = Cx { b: c, regions: &rs, names: &names, reg: &none, now: &now, entry: &before, view: &views };
            let (f, _) = cx.formula(&l.e);
            let is = Fact::new(f);
            st.facts.push(Fact { promised: true, mem: is.mem || !firm, views: views.clone(), ..is });
        }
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
        let Kind::Loop { name, .. } = &b.body[i].kind else { unreachable!() };
        let kinds = &self.flow.at[i];
        let mut forget = |k: Know, what: String| {
            let v = var(64);
            self.labels.insert(v, format!("{what}@{name}"));
            match k {
                Know::Ptr(p) => Val::Ptr(p, v),
                Know::Int(_) => Val::Int(v),
            }
        };
        for r in &info.regs {
            st.regs[*r as usize] = match junk(*r as usize) {
                v @ Val::Vec(_) => v,
                _ => forget(kinds.regs[*r as usize], reg_name((*r, 64))),
            };
        }
        let depth = st.stack.len();
        for s in info.slots.iter().filter(|s| **s < depth) {
            st.stack[*s] = forget(kinds.stack[*s], format!("saved{s}"));
        }
        for r in &info.regions {
            st.mem[*r] = arr_var();
            self.labels.insert(st.mem[*r], format!("{}@{name}", self.e.regions[*r].name));
        }
        st.flags = Flags::default();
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
                (Val::Vec(x), Val::Vec(y)) => (0..16).fold(bool(true), |all, k| conj(all, eq(x[k], y[k]))),
                _ => bool(false),
            };
            let first = b.body.iter().find(|i| regs_written(&i.kind, &self.flow.callees).contains(&r));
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
