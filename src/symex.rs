//! Walks every path of a block symbolically and lists what must be proved.
//!
//! TRUSTED. Loops are cut at their heads: each way in is followed separately,
//! everything the loop writes is forgotten, and only the `inv` lines are kept.
use crate::contract::*;
use crate::calls::regs_written;
use crate::flow::{followed, target, Flow, Know};
use crate::model::{self, Flags, Op, LOGS};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Val {
    Int(T),
    Ptr(usize, T), // region, byte offset
    /// Null if the condition holds, else a pointer: region, condition, byte offset.
    Near(usize, T, T),
    /// A vector register.
    Vec(model::Bytes),
    /// All of a ymm register. After `vzeroupper` it is a `Vec` again.
    Wide(model::Wide),
}
/// Nothing is known about register `r`.
fn junk(r: usize) -> Val {
    if r < model::XMM0 as usize || r >= LOGS as usize {
        Val::Int(var(64))
    } else {
        Val::Vec(std::array::from_fn(|_| var(8)))
    }
}
/// The pointer that contract lines call `p`: null, or element `p` of a region that starts at byte `from` of region `k`.
fn near(k: usize, p: T, elem: u8, from: T) -> Val {
    Val::Near(k, eq(p, b64(u64::MAX)), add(from, elem_off(p, elem)))
}
/// Does this offset lead to the first byte of an element?
fn at_element(off: T, bytes: T, elem: u8) -> T {
    conj(eq(and(off, b64(elem as u64 - 1)), b64(0)), ult(off, bytes))
}
/// The number of the element of 2^k bytes at this offset, as `i + 14` if the offset is written `4 * i + 56`.
/// Only for places to look at: the two differ where `4 * i` passes 2^64.
pub fn element_at(off: T, k: u8) -> T {
    if let (Some(b), c) = base_plus(off) {
        if let N::Cat(high, none) = node(b) {
            match node(high) {
                N::Ext(_, 0, i) if width(i) == 64 && width(none) == k && as_const(none) == Some(0) => return add(i, b64((c as i64 >> k) as u64)),
                _ => {}
            }
        }
    }
    shr(off, k)
}
/// The inverse of `near`, for a pointer that is null or passes `at_element`.
fn element(null: T, off: T, elem: u8) -> T {
    ite(null, b64(u64::MAX), shr(off, elem.trailing_zeros() as u8))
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
    let mut pointers = vec![];
    for x in &b.ins {
        let r = &mut regs[x.reg.0 as usize];
        match (&x.ty, *r) {
            (Ty::Ptr(_), _) => {
                let (k, v) = (points_into(&rs, &x.ty).expect("`resolve` finds the region"), var(64));
                names.insert(x.name.clone(), v);
                *r = near(k, v, rs[k].elem, b64(0));
                pointers.push((k, v));
            }
            (Ty::Int(w), Val::Int(v)) => {
                names.insert(x.name.clone(), zx(64, ext(w - 1, 0, v)));
            }
            _ => {
                *r = Val::Ptr(nth, b64(0));
                nth += 1;
            }
        }
    }
    // What a block writes to a port starts out as all zeros, so that what it did not use is the same each time.
    let mem: Vec<T> = rs.iter().map(|r| if r.sent { filled(bv(8, 0)) } else { arr_var() }).collect();
    let bytes = rs.iter().map(|r| elem_off(len_term(&r.len, &names), r.elem)).collect();
    // Regions lie in mapped memory, so a length times its element size stays far below 2^64.
    let mut facts: Vec<Fact> = rs
        .iter()
        // A ghost lies nowhere, so its length says nothing.
        .filter(|r| !r.ghost)
        .map(|r| Fact::new(Formula::plain(ule(len_term(&r.len, &names), b64(model::MAX_REGION / r.elem as u64)))))
        .collect();
    facts.extend(pointers.into_iter().map(|(k, v)| Fact::new(Formula::plain(pointer_fits(v, len_term(&rs[k].len, &names))))));
    let mut defined = vec![];
    for c in &b.need {
        let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &mem, entry: &mem, view: &[] };
        let (f, def) = cx.formula(&c.e);
        defined.extend(def.into_iter().map(|g| undefined(c, g, &facts)));
        facts.push(Fact::new(f));
    }
    // A `live` line must make sense for each element, whatever memory has become by then.
    for l in &b.live {
        let k = rs.iter().position(|r| r.name == l.region).expect("`resolve` finds the region");
        let (i, later) = (var(64), rs.iter().map(|_| arr_var()).collect::<Vec<T>>());
        let cx = Cx { b, regions: &rs, names: &names, reg: &|_| unreachable!(), now: &later, entry: &mem, view: &[] };
        let mut given = facts.clone();
        given.push(Fact::new(Formula::plain(ult(i, len_term(&rs[k].len, &names)))));
        let d = Diag::new("C-UNDEF", l.line, format!("`{}` can overflow or read outside a region", print_live(l)));
        let c = Clause { e: l.rule.clone(), line: l.line };
        defined.extend(cx.live(l, i).1.into_iter().map(|g| Ob { d: d.clone(), ..undefined(&c, g, &given) }));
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
            // How many bytes went through the port since entry.
            Val::Ptr(_, at) if model::is_log(r.0) => at,
            _ => panic!("flow analysis let something else be read as a number"),
        }
    }
    fn bytes(&self, st: &State, r: u8) -> model::Bytes {
        match st.regs[r as usize] {
            Val::Vec(v) => v,
            Val::Wide(v) => model::lower(v),
            _ => panic!("not a vector register"),
        }
    }
    fn wide(&self, st: &State, r: u8) -> model::Wide {
        match st.regs[r as usize] {
            Val::Wide(v) => v,
            _ => panic!("flow analysis let an unknown upper half be read"),
        }
    }
    /// The same where nothing reads the upper half: it is any bytes if it is not known.
    fn some_wide(&self, st: &State, r: u8) -> model::Wide {
        match st.regs[r as usize] {
            Val::Vec(v) => model::with_upper(v, std::array::from_fn(|_| var(8))),
            _ => self.wide(st, r),
        }
    }
    /// Region and offset of a pointer that has been shown not to be null, or never could be.
    fn at(&self, st: &State, r: u8) -> (usize, T) {
        match st.regs[r as usize] {
            Val::Ptr(p, off) | Val::Near(p, _, off) => (p, off),
            _ => panic!("flow analysis let a number be an address"),
        }
    }
    /// Require that no pointer this line follows is null, then rely on that.
    fn not_null(&mut self, i: usize, st: &mut State) {
        let it = &self.b.body[i];
        for r in followed(&self.flow.at[i], &it.kind, &self.flow.callees) {
            let Val::Near(p, null, _) = st.regs[r as usize] else { panic!("flow analysis and this walk disagree about a pointer") };
            let n = reg_name((r, 64));
            let m = format!("{n} can be null here; first `test {n}, {n}` and jump away with `je`, or prove from the contract that `{}` has room", self.e.regions[p].name);
            let goal = Formula::plain(not(null));
            self.ob(st, true, Diag::new("E-NULL", it.line, m), goal.clone(), &[]);
            st.facts.push(Fact::new(goal));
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

    /// Require a contract line.
    fn line(&mut self, st: &State, l0: bool, d: Diag, c: Claim, show: &[Reg]) {
        self.ob(st, l0, d, c.goal, show);
        self.obs.last_mut().unwrap().facts.extend(c.denied.map(Fact::new));
    }
    /// The `live` line of our region `r`, for the element at byte `off`, with these contents of memory.
    fn live(&self, r: usize, off: T, now: &[T]) -> Option<(&Live, Formula)> {
        let to = &self.e.regions[r];
        let l = self.b.live.iter().find(|l| l.region == to.name)?;
        let none = |_| unreachable!("a header line names no register");
        let cx = Cx { b: self.b, regions: &self.e.regions, names: &self.e.names, reg: &none, now, entry: &self.e.mem, view: &[] };
        Some((l, cx.live(l, shr(off, to.elem.trailing_zeros() as u8)).0))
    }
    /// Require that the elements at these bytes are live. Not a part of L0, so nothing may rely on it:
    /// a claim of L0 could then rest on one that is not.
    fn touch(&mut self, st: &State, r: usize, offs: &[T], line: usize) {
        for off in offs {
            let Some((l, goal)) = self.live(r, *off, &st.mem) else { return };
            let m = format!("this touches an element of `{}` for which `{}` can be false", l.region, print_live(l));
            let shown = shr(*off, self.e.regions[r].elem.trailing_zeros() as u8);
            self.ob(st, false, Diag::new("E-LIVE", line, m), goal, &[]);
            self.obs.last_mut().unwrap().show.push(("element".into(), shown));
        }
    }
    /// The same for all `n` bytes from `off` on.
    fn touch_all(&mut self, st: &State, r: usize, off: T, n: T, line: usize) {
        let k = var(64);
        let mut st = st.clone();
        st.facts.push(Fact::new(Formula::plain(ult(k, n))));
        self.touch(&st, r, &[add(off, k)], line);
    }

    /// Resolve an address, require it to be in bounds, then rely on that.
    fn access(&mut self, st: &mut State, m: &Mem, line: usize) -> (usize, T) {
        let (r, base) = self.at(st, m.base);
        let index = m.index.map(|(i, s)| (self.int(st, (i, 64)), s));
        let off = model::address(base, index, m.disp);
        let goal = Formula::plain(model::in_bounds(off, m.size, self.e.bytes[r]));
        let text = format!("this access can leave `{}`", self.e.regions[r].name);
        let regs: Vec<Reg> = m.index.iter().map(|i| (i.0, 64)).collect();
        self.ob(st, true, Diag::new("E-BOUNDS", line, text), goal.clone(), &regs);
        self.obs.last_mut().unwrap().access = Some(Access { region: r, off, size: m.size });
        st.facts.push(Fact::new(goal));
        // One byte of every element that the access meets.
        let elem = self.e.regions[r].elem;
        let mut meets: Vec<u8> = (0..m.size).step_by(elem as usize).collect();
        if elem > 1 {
            meets.push(m.size - 1);
        }
        let meets: Vec<T> = meets.into_iter().map(|k| add(off, b64(k as u64))).collect();
        self.touch(st, r, &meets, line);
        let lg = elem.trailing_zeros() as u8;
        for k in 0..m.size {
            let c = element_at(add(off, b64(k as u64)), lg);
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
    fn claim(&self, st: &State, names: &HashMap<String, T>, e: &Expr) -> Claim {
        let reg = |r| zx(64, self.int(st, r));
        self.cx(st, names, &reg).claim(e)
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
            self.not_null(i, &mut st);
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
                k @ Kind::Port { .. } => {
                    let (x, log) = k.logged().unwrap();
                    if model::only_zero(log) {
                        let al = (model::RAX, 8);
                        let goal = Formula::plain(eq(self.int(&st, al), bv(8, 0)));
                        self.ob(&st, true, Diag::new("E-PORT", line, model::NO_INTERRUPTS), goal, &[al]);
                    }
                    self.ins(&mut st, &x, line);
                    let (r, at) = self.at(&st, log);
                    st.regs[log as usize] = Val::Ptr(r, add(at, b64(1)));
                }
                Kind::Vector(v) => self.vector(&mut st, v, line),
                Kind::Ghost(g) => self.ghost(&mut st, g, line),
            }
            i += 1;
        }
    }

    /// Nothing but the contents of a ghost region changes. What is asked for here is no part of L0, and what
    /// follows from it speaks of memory, so L0 cannot use it.
    fn ghost(&mut self, st: &mut State, g: &Ghost, line: usize) {
        let k = self.e.regions.iter().position(|r| r.name == g.region).expect("`resolve` finds the region");
        if let Some((v, ..)) = &g.all {
            let new = arr_var();
            self.labels.insert(new, format!("{}@{line}", g.region));
            let reg = |r| zx(64, self.int(st, r));
            let (is, def) = self.cx(st, &self.e.names, &reg).every(v, k, new, &g.val.e);
            self.obs.extend(def.into_iter().map(|d| undefined(&g.val, d, &st.facts)));
            let is = Fact::new(is);
            st.facts.push(Fact { mem: true, ..is });
            st.mem[k] = new;
            return;
        }
        // Reading the element asks for the place to be inside.
        let place = Clause { e: Expr::Elem { old: false, region: g.region.clone(), ix: Box::new(g.ix.e.clone()) }, line };
        for c in [&place, &g.val] {
            let (_, def) = self.measure(st, &c.e);
            self.obs.extend(def.into_iter().map(|d| undefined(c, d, &st.facts)));
        }
        let (i, v) = (self.measure(st, &g.ix.e).0, self.measure(st, &g.val.e).0);
        st.mem[k] = store_n(st.mem[k], elem_off(i, 8), v);
        if !st.cands.contains(&i) {
            st.cands.push(i);
        }
    }
    fn ins(&mut self, st: &mut State, x: &Ins, line: usize) {
        let w = x.width();
        if let (Op::Test, Opnd::Reg((r, 64)), true) = (x.op, x.dst, x.dst == x.src) {
            if let Val::Near(_, null, _) = st.regs[r as usize] {
                // Regions leave out address 0, so only null is 0. The other flags depend on the address.
                st.flags = Flags { zf: Some(null), ..Flags::default() };
                return;
            }
        }
        if let (Op::Sub, Opnd::Reg((d, 64)), Opnd::Reg((s, 64))) = (x.op, x.dst, x.src) {
            if let (Val::Ptr(..) | Val::Near(..), Val::Ptr(..) | Val::Near(..)) = (st.regs[d as usize], st.regs[s as usize]) {
                let ((p, a), (q, b)) = (self.at(st, d), self.at(st, s));
                assert_eq!(p, q, "flow analysis let pointers into two regions be subtracted");
                st.regs[d as usize] = Val::Int(sub(a, b));
                st.flags = Flags::default();
                return;
            }
        }
        // Pointer results: copy, or offset by a number.
        if let (Opnd::Reg((d, 64)), true) = (x.dst, x.op.writes_dst()) {
            match (x.op, x.src, st.regs[d as usize]) {
                (Op::Mov, Opnd::Reg((s, 64)), _) if matches!(st.regs[s as usize], Val::Ptr(..) | Val::Near(..)) => {
                    st.regs[d as usize] = st.regs[s as usize];
                    return;
                }
                (Op::Add | Op::Sub, _, Val::Ptr(r, off) | Val::Near(r, _, off)) => {
                    let v = self.read(st, &x.src, 64, line);
                    st.regs[d as usize] = Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { sub(off, v) });
                    st.flags = Flags::default();
                    return;
                }
                (Op::Lea, Opnd::Mem(m), _) => {
                    let index = m.index.map(|(i, s)| (self.int(st, (i, 64)), s));
                    let at = |base| model::address(base, index, m.disp);
                    st.regs[d as usize] = match st.regs[m.base as usize] {
                        Val::Ptr(r, off) | Val::Near(r, _, off) => Val::Ptr(r, at(off)),
                        Val::Int(v) => Val::Int(at(v)),
                        Val::Vec(_) | Val::Wide(_) => unreachable!("an address starts with a 64-bit register"),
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
        if x.op == Op::Div {
            let Opnd::Reg(r) = x.src else { unreachable!() };
            let high = (model::RDX, 64);
            for (r, goal, text) in [
                (high, eq(self.int(st, high), b64(0)), "rdx must be 0 at a `div`".to_string()),
                (r, not(eq(b, b64(0))), format!("{} can be 0 here, and a `div` by 0 stops the program", reg_name(r))),
            ] {
                let goal = Formula::plain(goal);
                self.ob(st, true, Diag::new("E-DIV", line, text), goal.clone(), &[r]);
                st.facts.push(Fact::new(goal));
            }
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
            Vector::Load(d, m) => (d, Val::Vec(self.load_bytes(st, &m, line))),
            Vector::Store(m, s) => {
                let bytes = self.bytes(st, s);
                return self.store_bytes(st, &m, &bytes, line);
            }
            Vector::Movq(d, s) => (d, Val::Vec(model::movq(self.int(st, (s, 64))))),
            Vector::Punpcklqdq(d, s) => (d, Val::Vec(model::punpcklqdq(self.bytes(st, d), self.bytes(st, s)))),
            Vector::Pcmpeqb(d, s) => (d, Val::Vec(model::pcmpeqb(self.bytes(st, d), self.bytes(st, s)))),
            Vector::Four(op, d, s) => (d, Val::Vec(model::four(op, self.bytes(st, d), self.bytes(st, s), if op == Four::Rounds { self.bytes(st, model::XMM0) } else { [bv(8, 0); 16] }))),
            Vector::Shuffle(d, s, n) => (d, Val::Vec(model::pshufd(self.bytes(st, s), n))),
            Vector::Along(d, s, n) => (d, Val::Vec(model::palignr(self.bytes(st, d), self.bytes(st, s), n))),
            Vector::Pmovmskb(d, s) => (d, Val::Int(model::write_reg(b64(0), model::pmovmskb(self.bytes(st, s))))),
            Vector::Vload(d, m) => (d, Val::Wide(self.load_bytes(st, &m, line).into())),
            Vector::Vstore(m, s) => {
                let bytes = self.wide(st, s).bytes;
                return self.store_bytes(st, &m, &bytes, line);
            }
            Vector::Vpbroadcastb(d, s) => (d, Val::Wide(model::vpbroadcastb(self.bytes(st, s)))),
            Vector::Vlanes(_, d, ..) if v.zeroing() => (d, Val::Wide([bv(8, 0); 32].into())),
            Vector::Vlanes(op, d, a, b) => (d, Val::Wide(model::vlanes(op, self.wide(st, a), self.wide(st, b)))),
            Vector::Vwords(op, d, a, n) => (d, Val::Wide(model::vwords(op, self.wide(st, a), n))),
            Vector::Vhalves(d, a, b, n) => {
                let (upper_a, upper_b) = model::upper_halves(n);
                let of = |r: u8, upper: bool| if upper { self.wide(st, r) } else { self.some_wide(st, r) };
                (d, Val::Wide(model::vhalves(of(a, upper_a), of(b, upper_b), n)))
            }
            Vector::Vpmovmskb(d, s) => (d, Val::Int(model::write_reg(b64(0), model::vpmovmskb(self.wide(st, s))))),
            Vector::Vzeroupper => {
                for v in &mut st.regs {
                    if let Val::Wide(w) = v {
                        *v = Val::Vec(model::lower(*w));
                    }
                }
                return;
            }
        };
        st.regs[to as usize] = val;
    }
    /// `N` bytes from memory, each with a name of its own.
    fn load_bytes<const N: usize>(&mut self, st: &mut State, m: &Mem, line: usize) -> [T; N] {
        let (r, off) = self.access(st, m, line);
        let from = st.facts.len();
        // Where the CPU does SHA-256, the register holds 32-bit numbers, and each gets one name.
        if self.b.cpu.is_some_and(|c| c.0 == Cpu::Sha) && self.e.regions[r].elem >= 4 {
            let words: Vec<T> = (0..N / 4).map(|k| self.load(st, r, add(off, b64(4 * k as u64)), 4)).collect();
            st.facts[from..].iter_mut().for_each(|f| f.vector = true);
            return std::array::from_fn(|k| ext(8 * (k % 4) as u8 + 7, 8 * (k % 4) as u8, words[k / 4]));
        }
        let bytes = std::array::from_fn(|k| {
            let at = add(off, b64(k as u64));
            // A number that the block has just written there itself needs no name.
            let now = sel(st.mem[r], at);
            if as_const(now).is_some() { now } else { self.load(st, r, at, 1) }
        });
        st.facts[from..].iter_mut().for_each(|f| f.vector = true);
        bytes
    }
    fn store_bytes(&mut self, st: &mut State, m: &Mem, bytes: &[T], line: usize) {
        let (r, off) = self.access(st, m, line);
        st.mem[r] = bytes.iter().enumerate().fold(st.mem[r], |mem, (k, b)| store(mem, add(off, b64(k as u64)), *b));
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
        let to = self.at(st, model::RDI).0;
        let mut part = |x: &mut Self, r: u8| {
            let (p, off) = x.at(st, r);
            let goal = Formula::plain(model::range_fits(off, n, x.e.bytes[p]));
            let text = format!("the rcx bytes from {} can leave `{}`", reg_name((r, 64)), x.e.regions[p].name);
            x.ob(st, true, Diag::new("E-BOUNDS", line, text), goal.clone(), &[count]);
            st.facts.push(Fact::new(goal));
            x.touch_all(st, p, off, n, line);
            // Written byte by byte, so the line may change under way.
            if let Some(l) = x.b.live.iter().find(|l| l.region == x.e.regions[p].name) {
                let mut read = vec![];
                regions_read(&l.rule, &mut read);
                if read.contains(&x.e.regions[to].name) {
                    let text = format!("a `rep` of more than one byte may not write what `{}` reads", print_live(l));
                    x.ob(st, false, Diag::new("E-LIVE", line, text), Formula::plain(ult(n, b64(2))), &[count]);
                }
            }
            st.regs[r as usize] = Val::Ptr(p, add(off, n));
            (p, off)
        };
        let (_, at) = part(self, model::RDI);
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
                (Ty::Region { .. }, _) => at.push(self.at(st, x.reg.0)),
                // Below, once the regions are known.
                (Ty::Ptr(_), _) => {}
            }
        }
        let show: Vec<Reg> = c.ins.iter().filter(|x| matches!(x.ty, Ty::Int(_))).map(|x| x.reg).collect();

        // Each region lies inside one of ours, and no other region overlaps a writable one.
        let mut parts = vec![];
        for (r, (p, off)) in rs.iter().zip(&at) {
            let n = len_term(&r.len, &names);
            let len = elem_off(n, r.elem);
            // For a ghost this is no room in memory: it has the length of a region that is, and that one is asked about here too.
            let small = if r.ghost { bool(true) } else { ule(n, b64(model::MAX_REGION / r.elem as u64)) };
            let goal = conj(small, model::range_fits(*off, len, self.e.bytes[*p]));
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

        for x in &c.ins {
            let Some(k) = points_into(&rs, &x.ty) else { continue };
            let (null, off) = match st.regs[x.reg.0 as usize] {
                Val::Near(_, null, off) => (null, off),
                Val::Ptr(_, off) => (bool(false), off),
                _ => panic!("flow analysis let a number be passed as a pointer"),
            };
            let off = sub(off, parts[k].0);
            let goal = Formula::plain(disj(null, at_element(off, parts[k].1, rs[k].elem)));
            let m = format!("`{}` of `{name}` must be null or lead to an element of what `{name}` gets as `{}`", x.name, rs[k].name);
            self.ob(st, true, bad(m), goal.clone(), &show);
            st.facts.push(Fact::new(goal));
            names.insert(x.name.clone(), element(null, off, rs[k].elem));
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
            self.line(st, !reads_memory(f.m), bad(m), cx.claim(&l.e), &show);
            st.facts.push(Fact { views: views.clone(), ..Fact::new(f) });
        }

        self.pass_on(st, name, &names, (&rs, &at, &parts, &views), line);

        for r in &c.clobber {
            st.regs[*r as usize] = junk(*r as usize);
        }
        for o in &c.outs {
            let v = var(64);
            // The callee's part of a log began at our place in it.
            let log = c.ins.iter().filter(|x| matches!(x.ty, Ty::Region { .. })).position(|x| model::is_log(x.reg.0) && x.reg == o.reg);
            st.regs[o.reg.0 as usize] = match points_into(&rs, &o.ty) {
                None if log.is_some() => {
                    let (p, from) = at[log.unwrap()];
                    Val::Ptr(p, add(from, v))
                }
                // The callee proves this at its `ret`, at L0 and whatever its `give` lines say.
                Some(k) => {
                    st.facts.push(Fact::new(Formula::plain(pointer_fits(v, len_term(&rs[k].len, &names)))));
                    near(at[k].0, v, rs[k].elem, at[k].1)
                }
                None => Val::Int(v),
            };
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

    /// `live` lines at a call. A callee with such a line for its region keeps to that one, so it must
    /// mean the same as ours, whatever memory holds: else we could go on without a rule that the
    /// callee lives by, or the callee could break ours. A callee without one may touch all that it
    /// gets at any time, so all of it must be live, and it may not change what the line reads.
    fn pass_on(&mut self, st: &State, name: &str, names: &HashMap<String, T>, to: (&[Region], &[(usize, T)], &[(T, T)], &[View]), line: usize) {
        let c = &self.flow.callees[name].b;
        let (rs, at, parts, views) = to;
        for (k, r) in rs.iter().enumerate() {
            let ((p, off), len) = (at[k], parts[k].1);
            let whose = self.e.regions[p].name.clone();
            let byte = var(64);
            let mut st = st.clone();
            st.facts.push(Fact::new(Formula::plain(ult(byte, len))));
            let Some(l) = c.live.iter().find(|l| l.region == r.name) else {
                let Some((l, goal)) = self.live(p, add(off, byte), &st.mem) else { continue };
                let mut read = vec![];
                regions_read(&l.rule, &mut read);
                let text = print_live(l);
                let m = format!("`{name}` can touch elements for which `{text}` is false; give it such a line too, or only live elements, as `{}`", r.name);
                self.ob(&st, false, Diag::new("E-LIVE", line, m), goal, &[]);
                for j in (0..rs.len()).filter(|j| rs[*j].mutable && read.contains(&self.e.regions[at[*j].0].name)) {
                    let m = format!("`{name}` needs a line like `{text}` for what it gets as `{}`, because it can change `{}`, which that line reads", r.name, rs[j].name);
                    let goal = eq(parts[j].1, b64(0));
                    self.ob(&st, false, Diag::new("E-LIVE", line, m), Formula::plain(goal), &[]);
                }
                continue;
            };
            let now: Vec<T> = self.e.regions.iter().map(|_| arr_var()).collect();
            let its: Vec<T> = at.iter().map(|(p, _)| now[*p]).collect();
            let none = |_| unreachable!("a header line names no register");
            let cx = Cx { b: c, regions: rs, names, reg: &none, now: &its, entry: &its, view: views };
            let theirs = cx.live(l, shr(byte, r.elem.trailing_zeros() as u8)).0;
            let (ours, have) = match self.live(p, add(off, byte), &now) {
                Some((l, f)) => (f, format!("`{}` must mean the same", print_live(l))),
                None => (Formula::plain(bool(true)), format!("this block needs a `live` line for `{whose}` that means the same")),
            };
            let same = conj(implies(ours.m, theirs.m), implies(theirs.m, ours.m));
            let goal = Formula { vars: vec![], m: same, idx: ours.idx.into_iter().chain(theirs.idx).collect() };
            let m = format!("`{name}` has the line `{}`; {have}, for what `{name}` gets as `{}`", print_live(l), r.name);
            self.ob(&st, false, Diag::new("E-LIVE", line, m), goal, &[]);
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
            let claim = self.claim(st, &self.e.names, &c.e);
            self.line(st, l0, Diag::new("E-INV", c.line, m), claim, &regs);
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
                Know::Near(p) => Val::Near(p, eq(var(8), bv(8, 0)), v),
                Know::Int(_) => Val::Int(v),
            }
        };
        // A pass through the loop may have run `vzeroupper`: only what `flow` still knows is kept.
        for (v, k) in st.regs.iter_mut().zip(&kinds.regs) {
            if let (Val::Wide(w), false) = (*v, *k == Know::Int(model::YMM)) {
                *v = Val::Vec(model::lower(w));
            }
        }
        for r in &info.regs {
            st.regs[*r as usize] = match junk(*r as usize) {
                Val::Vec(_) if kinds.regs[*r as usize] == Know::Int(model::YMM) => Val::Wide(std::array::from_fn(|_| var(8)).into()),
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
                (Val::Near(p, n, x), Val::Near(q, m, y)) if p == q => conj(eq(x, y), conj(implies(n, m), implies(m, n))),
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
            let Some(k) = points_into(&self.e.regions, &o.ty) else {
                names.insert(o.name.clone(), zx(64, self.int(&st, o.reg)));
                continue;
            };
            let (elem, bytes) = (self.e.regions[k].elem, self.e.bytes[k]);
            let (null, off, goal) = match st.regs[o.reg.0 as usize] {
                Val::Int(v) => (bool(true), b64(0), eq(v, b64(0))),
                Val::Ptr(_, off) => (bool(false), off, at_element(off, bytes, elem)),
                Val::Near(_, null, off) => (null, off, disj(null, at_element(off, bytes, elem))),
                Val::Vec(_) | Val::Wide(_) => unreachable!("an output is no vector"),
            };
            let m = format!("`{}` must be null, which is 0, or lead to an element of `{}` at the `ret` on line {line}", o.name, self.e.regions[k].name);
            self.ob(&st, true, Diag::new("E-OUT", o.line, m), Formula::plain(goal), &[]);
            st.facts.push(Fact::new(Formula::plain(goal)));
            names.insert(o.name.clone(), element(null, off, elem));
        }
        let outs: Vec<Reg> = b.outs.iter().map(|o| o.reg).collect();
        for c in &b.give {
            // Being defined is a property of the header, checked with the contract.
            let (f, _) = self.formula(&st, &names, &c.e);
            let m = format!("`{}` can be false at the `ret` on line {line}", print_expr(&c.e));
            let claim = self.claim(&st, &names, &c.e);
            self.line(&st, false, Diag::new("E-GIVE", c.line, m), claim, &outs);
            st.facts.push(Fact::new(f));
        }
    }
}
