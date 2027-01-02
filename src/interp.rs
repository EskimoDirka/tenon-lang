//! Runs a block on concrete inputs, checking every contract line as it goes.
//! Used to confirm counterexamples and to cross-check accepted blocks.
use crate::calls::regs_written;
use crate::contract::*;
use crate::flow::{followed, target, Flow};
use crate::model::{self, Flags, Op, LOGS};
use crate::syntax::*;
use crate::term::{as_bool, as_const, b64, bv, zx};

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    /// One per integer `in` line, in order.
    pub ints: Vec<(String, u64)>,
    /// One per region, in order.
    pub mem: Vec<Vec<u8>>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum V {
    Int(u64),
    Ptr(usize, u64),
    /// A vector register, its first byte lowest.
    Vec(u128),
    /// All of a ymm register, the lower half first. After `vzeroupper` it is a `Vec` again.
    Wide(u128, u128),
}
pub type Regs = [V; model::ALL_REGS];
/// These sixteen, and 0 in every vector register.
pub fn no_vectors(r: [V; 16]) -> Regs {
    std::array::from_fn(|k| if k < 16 { r[k] } else if k < LOGS as usize { V::Vec(0) } else { V::Int(0) })
}
#[derive(Clone, Debug)]
pub struct Fail {
    pub code: &'static str,
    pub line: usize,
    pub regs: Regs,
    /// Region, offset and size of a bad access.
    pub access: Option<(usize, u64, u8)>,
    /// The broken rule is part of L0.
    pub l0: bool,
    /// The end of the message about the obligation that this run breaks, if that is certain.
    pub place: Option<String>,
    /// The lines of other claims that are false at the same place.
    pub with: Vec<usize>,
    /// The rule was broken inside this block, called from `line`. The code is then empty.
    pub callee: Option<(String, Box<Fail>)>,
}
/// One instruction of a traced run, with what it changed.
#[derive(Clone, Debug)]
pub struct Step {
    pub line: usize,
    pub text: String,
    pub regs: Vec<(u8, V)>,
    pub flags: Option<Flags>,
    /// Region, offset and new bytes.
    pub mem: Vec<(usize, usize, Vec<u8>)>,
}
#[derive(Clone, Debug)]
pub struct Done {
    pub regs: Regs,
    pub outs: Vec<(String, u64)>,
    pub mem: Vec<Vec<u8>>,
    /// Some contract line was too long to try, here or in a callee, so this run is not a passed test.
    pub skipped: bool,
}

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
}

fn low(v: u64, w: u8) -> u64 {
    v & crate::term::mask(w)
}
fn byte_len(r: &Region, ints: &[(String, u64)]) -> Option<usize> {
    let n = match &r.len {
        Len::Num(n) => *n,
        Len::Name(s) => ints.iter().find(|x| x.0 == *s)?.1,
    };
    n.checked_mul(r.elem as u64).filter(|n| *n <= 1 << 20).map(|n| n as usize)
}

/// `None` if some `need` is false or undefined.
pub fn allowed(b: &Block, rs: &[Region], i: &Input) -> Option<()> {
    let ints = |n: &str| i.ints.iter().find(|x| x.0 == n).map(|x| x.1);
    let w = World { b, regions: rs, ints: &ints, reg: &|_| None, now: &i.mem, entry: &i.mem, seqs: &Default::default() };
    // Nothing has been sent yet.
    let empty = rs.iter().zip(&i.mem).all(|(r, m)| !r.sent || m.iter().all(|x| *x == 0));
    (empty && pointers_fit(b, rs, &i.ints) && b.need.iter().all(|c| w.truth(&c.e) == Ok(true))).then_some(())
}

/// The `style` of fresh memory: every byte is 0. Chance would not find that.
const ZERO: u64 = u64::MAX;

/// Memory for given integers, or none if a region would be too large.
pub fn fill(rs: &[Region], ints: &[(String, u64)], rng: &mut Rng, style: u64) -> Option<Vec<Vec<u8>>> {
    rs.iter()
        .map(|r| {
            let n = byte_len(r, ints)?;
            if style == ZERO || r.sent {
                return Some(vec![0; n]);
            }
            let mut m: Vec<u8> = (0..n).map(|_| if style % 2 == 0 { rng.next() % 4 } else { rng.next() % 256 } as u8).collect();
            // Wide elements are often lengths and positions, so most are small or equal to an input.
            for e in m.chunks_mut(r.elem as usize).filter(|e| style % 2 == 0 && e.len() > 1) {
                let v = match rng.next() % 4 {
                    0 if !ints.is_empty() => ints[rng.next() as usize % ints.len()].1,
                    3 => continue,
                    _ => rng.next() % 6,
                };
                e.copy_from_slice(&v.to_le_bytes()[..e.len()]);
            }
            Some(m)
        })
        .collect()
}

/// Small inputs that satisfy every `need`, smallest first. Always the same list.
pub fn small_inputs(b: &Block) -> Vec<Input> {
    let rs = regions(b);
    let names: Vec<(&str, u8)> = b
        .ins
        .iter()
        .filter_map(|x| Some((x.name.as_str(), x.ty.number()?)))
        .collect();
    let k = names.len() as u32;
    let mut rng = Rng(1);
    let mut picks: Vec<Vec<u64>> = match k {
        0..=4 => {
            let m: u64 = [1, 10, 6, 5, 4][k as usize];
            (0..m.pow(k)).map(|c| (0..k).map(|j| c / m.pow(j) % m).collect()).collect()
        }
        _ => (0..300).map(|_| (0..k).map(|_| rng.next() % 5).collect()).collect(),
    };
    picks.sort_by_key(|p| p.iter().sum::<u64>());
    let mut out = vec![];
    let used = if k == 0 { 60 } else { 3 };
    for (p, zero) in picks.iter().map(|p| (p, false)).chain(picks.iter().map(|p| (p, true))) {
        if zero && !out.is_empty() {
            break;
        }
        let ints: Vec<(String, u64)> = names.iter().zip(p).map(|(n, v)| (n.0.to_string(), low(*v, n.1))).collect();
        // Without numbers among the inputs, only the contents of memory can differ.
        for style in if zero { ZERO..=ZERO } else { 0..=used - 1 } {
            let Some(mem) = fill(&rs, &ints, &mut rng, style) else { continue };
            let i = Input { ints: ints.clone(), mem };
            if !out.contains(&i) && allowed(b, &rs, &i).is_some() {
                out.push(i);
            }
        }
    }
    out
}

/// Contract lines are re-evaluated on every pass, so cost grows with the square of the size.
pub fn cheap(i: &Input) -> bool {
    i.mem.iter().map(|m| m.len()).sum::<usize>() <= 2048
}

/// Numbers written in the header, and their neighbours: where contracts change their mind.
fn turning_points(b: &Block) -> Vec<u64> {
    fn go(e: &Expr, out: &mut Vec<u64>) {
        match e {
            Expr::Num(n) => out.extend([n.wrapping_sub(1), *n, n.wrapping_add(1)]),
            Expr::Big(_) | Expr::Max | Expr::Name(_) | Expr::Reg(_) => {}
            Expr::If(c, a, b) => [c, a, b].iter().for_each(|x| go(x, out)),
            Expr::Elem { ix: a, .. } | Expr::Wide { at: a, .. } | Expr::Not(a) | Expr::Call { is: a, .. } => go(a, out),
            Expr::Bin(_, a, c) | Expr::Implies(a, c) => [a, c].iter().for_each(|x| go(x, out)),
            Expr::Forall { lo, hi, body, .. } => [lo, hi, body].iter().for_each(|x| go(x, out)),
        }
    }
    let mut out = vec![];
    b.live.iter().for_each(|l| go(&l.rule, &mut out));
    let lines = b.defs.iter().map(|d| &d.1).chain(&b.need).chain(&b.give);
    lines.for_each(|c| go(&c.e, &mut out));
    b.seqs.iter().for_each(|q| [&q.first, &q.step, &q.end].iter().for_each(|e| go(e, &mut out)));
    out.sort();
    out.dedup();
    out
}

/// Inputs drawn from `seed` that satisfy every `need`: longer regions, extreme numbers,
/// and the numbers that the contract mentions.
pub fn generated(b: &Block, seed: u64, want: usize) -> Vec<Input> {
    const EDGE: [u64; 12] = [0, 1, 2, 127, 128, 255, 256, u32::MAX as u64, 1 << 32, 1 << 63, u64::MAX - 1, u64::MAX];
    let rs = regions(b);
    let turns = turning_points(b);
    let mut rng = Rng(seed);
    let mut out: Vec<Input> = vec![];
    let tries = want as u64 * 10;
    for t in 0..2 * tries {
        let zero = t >= tries;
        if out.len() == want || t == tries && !out.is_empty() {
            break;
        }
        let mut ints: Vec<(String, u64)> = vec![];
        for x in &b.ins {
            let Some(w) = x.ty.number() else { continue };
            let len = rs.iter().any(|r| matches!(&r.len, Len::Name(n) if *n == x.name));
            let ptr = matches!(x.ty, Ty::Ptr(_));
            let r = rng.next();
            let v = match r >> 32 & 7 {
                // Equal values matter: a full buffer, two equal lengths.
                0 | 1 if !ints.is_empty() => ints[r as usize % ints.len()].1,
                2..=4 if ptr => u64::MAX,
                // One that leads past the region is thrown away below.
                _ if ptr => r % 40,
                2..=6 if len => r % 40,
                _ if len => r % 200,
                2 | 3 => EDGE[r as usize % EDGE.len()],
                4 | 5 if !turns.is_empty() => turns[r as usize % turns.len()],
                6 => r % 40,
                _ => rng.next(),
            };
            ints.push((x.name.clone(), low(v, w)));
        }
        let Some(mem) = fill(&rs, &ints, &mut rng, if zero { ZERO } else { t }) else { continue };
        let i = Input { ints, mem };
        if cheap(&i) && !out.contains(&i) && allowed(b, &rs, &i).is_some() {
            out.push(i);
        }
    }
    out
}

/// A single match at a vector boundary in a 128-byte search step, or just
/// beyond it. Try both a return and a second iteration after the first step.
pub(crate) fn search_inputs(b: &Block) -> Vec<Input> {
    let mut out = vec![];
    if !b.avx2() || b.ins.len() != 3 {
        return out;
    }
    let rs = regions(b);
    let [buf] = rs.as_slice() else { return out };
    let Len::Name(n) = &buf.len else { return out };
    if buf.mutable || buf.elem != 1 {
        return out;
    }
    let Some(width) = b.ins.iter().find(|x| x.name == *n).and_then(|x| x.ty.number()) else { return out };
    if !b.ins.iter().any(|x| x.name != *n && x.ty == Ty::Int(8)) {
        return out;
    }
    for step in [128, 256] {
        for at in [0, 32, 64, 96, 128] {
            let len = step + u64::from(at == 128);
            if low(len, width) != len {
                continue;
            }
            let ints = b.ins.iter().filter(|x| x.ty.number().is_some())
                .map(|x| (x.name.clone(), if x.name == *n { len } else { 1 })).collect();
            let mut bytes = vec![0; len as usize];
            bytes[at] = 1;
            let i = Input { ints, mem: vec![bytes] };
            if allowed(b, &rs, &i).is_some() {
                out.push(i);
            }
        }
    }
    out
}

/// Random byte buffers usually differ immediately. For two read-only byte
/// regions sharing their only scalar input, isolate each 32-byte comparison
/// in a 128-byte step. A second step also exercises the loop invariant.
pub(crate) fn comparison_inputs(b: &Block) -> Vec<Input> {
    let mut out = vec![];
    if !b.avx2() || b.ins.len() != 3 {
        return out;
    }
    let rs = regions(b);
    let [a, other] = rs.as_slice() else { return out };
    let Len::Name(n) = &a.len else { return out };
    if a.mutable || other.mutable || a.elem != 1 || other.elem != 1 || a.len != other.len {
        return out;
    }
    let Some(width) = b.ins.iter().find(|x| x.name == *n).and_then(|x| x.ty.number()) else { return out };
    for len in [128, 256] {
        if low(len, width) != len {
            continue;
        }
        for end in [32, 64, 96, 128] {
            let mut i = Input { ints: vec![(n.clone(), len)], mem: vec![vec![0; len as usize]; 2] };
            i.mem[1][end - 1] = 1;
            if allowed(b, &rs, &i).is_some() {
                out.push(i);
            }
        }
    }
    out
}

/// Run to `ret` or to the first broken rule. `None`: too many steps.
pub fn run(b: &Block, flow: &Flow, input: &Input) -> Option<Result<Done, Box<Fail>>> {
    run_with(b, flow, input, true)
}

/// Without `proofs`, `inv` and `dec` lines are skipped: they help the proof and promise nothing to a caller.
pub fn run_with(b: &Block, flow: &Flow, input: &Input, proofs: bool) -> Option<Result<Done, Box<Fail>>> {
    launch(b, flow, input, proofs, None, &Seqs::default())
}
/// `run_with` for many runs on one input under one header: `seqs` keeps what they all compute.
pub fn run_again(b: &Block, flow: &Flow, input: &Input, seqs: &Seqs) -> Option<Result<Done, Box<Fail>>> {
    launch(b, flow, input, false, None, seqs)
}
pub fn run_traced(b: &Block, flow: &Flow, input: &Input, proofs: bool, trace: Option<&mut Vec<Step>>) -> Option<Result<Done, Box<Fail>>> {
    launch(b, flow, input, proofs, trace, &Seqs::default())
}
fn launch(b: &Block, flow: &Flow, input: &Input, proofs: bool, trace: Option<&mut Vec<Step>>, seqs: &Seqs) -> Option<Result<Done, Box<Fail>>> {
    let mut rng = Rng(input.mem.iter().map(|m| m.len() as u64).sum());
    let mut start: Regs = std::array::from_fn(|r| if r >= LOGS as usize { V::Int(0) } else if r < 16 { V::Int(rng.next()) } else { V::Vec((rng.next() as u128) << 64 | rng.next() as u128) });
    let rs = regions(b);
    let (mut p, mut n) = (0, 0);
    for x in &b.ins {
        let r = &mut start[x.reg.0 as usize];
        match (x.ty.clone(), *r) {
            (Ty::Int(w), V::Int(junk)) => {
                *r = V::Int(junk & !crate::term::mask(w) | input.ints[n].1);
                n += 1;
            }
            (Ty::Ptr(_), _) => {
                *r = pointer(&rs, x, 0, input.ints[n].1);
                n += 1;
            }
            _ => {
                *r = V::Ptr(p, 0);
                p += 1;
            }
        }
    }
    let mut fuel = 20_000 + 64 * input.mem.iter().map(|m| m.len()).sum::<usize>();
    enter(b, flow, input, start, proofs, &mut fuel, trace, seqs)
}

/// What the register of a `ptr` name holds, if its region starts at byte `from`.
fn pointer(rs: &[Region], x: &Bind, from: u64, v: u64) -> V {
    let k = points_into(rs, &x.ty).expect("`resolve` finds the region");
    if v == u64::MAX {
        V::Int(0)
    } else {
        V::Ptr(k, from + v * rs[k].elem as u64)
    }
}
/// The index of the element at `off`, in a region of `bytes` bytes.
fn element(off: u64, elem: u8, bytes: u64) -> Option<u64> {
    (off < bytes && off % elem as u64 == 0).then(|| off / elem as u64)
}

/// Run `b` from these registers. Calls share the step budget of their caller.
fn enter(
    b: &Block,
    flow: &Flow,
    input: &Input,
    start: Regs,
    proofs: bool,
    fuel: &mut usize,
    mut trace: Option<&mut Vec<Step>>,
    seqs: &Seqs,
) -> Option<Result<Done, Box<Fail>>> {
    let rs = regions(b);
    let mut m = Machine { regs: start, mem: input.mem.clone(), flags: Flags::default(), stack: vec![], skipped: false };
    let mut active: Vec<(usize, u64)> = vec![];
    let mut i = 0;
    let fail = |m: &Machine, code: &'static str, line, access, place: Option<String>| {
        let l0 = ["E-BOUNDS", "E-CLOBBER", "E-DIV", "E-JUNK", "E-NULL", "E-OUT", "E-PORT"].contains(&code);
        Some(Err(Box::new(Fail { code, line, regs: m.regs, access, l0, place, with: vec![], callee: None })))
    };
    while *fuel > 0 {
        *fuel -= 1;
        let line = b.body[i].line;
        active.retain(|a| a.0 <= i && i <= flow.loops[a.0].as_ref().unwrap().end);
        let was = trace.is_some().then(|| (m.regs, m.flags, m.mem.clone()));
        let mut next = i + 1;
        if followed(&flow.at[i], &b.body[i].kind, &flow.callees).iter().any(|r| m.regs[*r as usize] == V::Int(0)) {
            return fail(&m, "E-NULL", line, None, Some(String::new()));
        }
        let get = |n: &str| input.ints.iter().find(|x| x.0 == n).map(|x| x.1);
        for (r, off, n) in m.touches(&b.body[i].kind).into_iter().filter(|_| !b.live.is_empty()) {
            let w = World { b, regions: &rs, ints: &get, reg: &|_| None, now: &m.mem, entry: &input.mem, seqs };
            let Some(l) = b.live.iter().find(|l| l.region == rs[r].name) else { continue };
            if let (Kind::Rep { .. }, V::Ptr(to, _), true) = (&b.body[i].kind, m.regs[model::RDI as usize], n > 1) {
                let mut read = vec![];
                regions_read(&l.rule, &mut read);
                if read.contains(&rs[to].name) {
                    return fail(&m, "E-LIVE", line, None, Some(format!("`{}` reads", print_live(l))));
                }
            }
            let elem = rs[r].elem as usize;
            for k in off / elem..(off + n).div_ceil(elem) {
                match w.live(l, k as u64) {
                    Ok(true) => {}
                    Ok(false) => return fail(&m, "E-LIVE", line, Some((r, off as u64, n.min(255) as u8)), Some(format!("`{}` can be false", print_live(l)))),
                    Err(_) => return fail(&m, "C-UNDEF", l.line, None, None),
                }
            }
        }
        match &b.body[i].kind {
            Kind::Label(_) => {}
            Kind::Jmp(l) => next = target(b, l)?,
            Kind::Jcc(c, l) => {
                if as_bool(model::taken(*c, &m.flags))? {
                    next = target(b, l)?;
                }
            }
            Kind::Push(r) => m.stack.push(m.regs[*r as usize]),
            Kind::Pop(r) => m.regs[*r as usize] = m.stack.pop()?,
            Kind::Rep { copy } => {
                if m.rep(*copy).is_none() {
                    return fail(&m, "E-BOUNDS", line, None, Some(String::new()));
                }
            }
            Kind::Call(n) => match m.call(n, flow, fuel, (b, &rs, &get))? {
                Ok(()) => {}
                Err(f) => return Some(Err(Box::new(Fail { line, regs: m.regs, ..*f }))),
            },
            Kind::Ins(Ins { op: Op::Bsf, src: Opnd::Reg(r), .. }) if m.num(*r) == 0 => {
                return fail(&m, "E-JUNK", line, None, Some(String::new()));
            }
            Kind::Ins(Ins { op: Op::Div, src: Opnd::Reg(r), .. }) if m.num(*r) == 0 || m.num((model::RDX, 64)) != 0 => {
                let high = m.num((model::RDX, 64)) != 0;
                let text = if high { "rdx must be 0 at a `div`" } else { "can be 0 here, and a `div` by 0 stops the program" };
                return fail(&m, "E-DIV", line, None, Some(text.into()));
            }
            Kind::Vector(v) => {
                if let Err(a) = m.vector(v) {
                    return fail(&m, "E-BOUNDS", line, Some(a), Some(String::new()));
                }
            }
            Kind::Ins(x) => {
                if let Err(a) = m.step(x) {
                    return fail(&m, "E-BOUNDS", line, Some(a), Some(String::new()));
                }
            }
            k @ Kind::Port { .. } => {
                let (x, log) = k.logged()?;
                if model::only_zero(log) && m.num((model::RAX, 8)) != 0 {
                    return fail(&m, "E-PORT", line, None, Some(model::NO_INTERRUPTS.into()));
                }
                if let Err(a) = m.step(&x) {
                    return fail(&m, "E-BOUNDS", line, Some(a), Some(String::new()));
                }
                let V::Ptr(r, at) = m.regs[log as usize] else { return None };
                m.regs[log as usize] = V::Ptr(r, at + 1);
            }
            // Also without `proofs`: the `give` lines speak of what it does.
            Kind::Ghost(g) => {
                let reg = |r: Reg| m.int(r);
                let w = World { b, regions: &rs, ints: &get, reg: &reg, now: &m.mem, entry: &input.mem, seqs };
                let k = rs.iter().position(|r| r.name == g.region).expect("`resolve` finds the region");
                match w.ghost(g) {
                    Ok(new) => {
                        *fuel = fuel.saturating_sub(if g.all.is_some() { new.len() / 8 } else { 0 });
                        m.mem[k] = new;
                    }
                    Err(_) => return fail(&m, "C-UNDEF", line, None, None),
                }
            }
            Kind::Loop { .. } if !proofs => m.flags = Flags::default(),
            Kind::Loop { inv, dec, .. } => {
                let (mut skipped, mut wrong) = (false, vec![]);
                let when = if active.iter().any(|a| a.0 == i) { "after a pass through the loop" } else { "when the loop is first reached" };
                let ints = |n: &str| input.ints.iter().find(|x| x.0 == n).map(|x| x.1);
                let reg = |r: Reg| m.int(r);
                let w = World { b, regions: &rs, ints: &ints, reg: &reg, now: &m.mem, entry: &input.mem, seqs };
                for c in inv {
                    match w.truth(&c.e) {
                        Ok(true) => {}
                        Ok(false) => wrong.push(c.line),
                        // Another line is false, and it may be what gives this one a meaning.
                        Err(_) if !wrong.is_empty() => {}
                        Err(NoValue::Undefined) => return fail(&m, "C-UNDEF", c.line, None, None),
                        Err(NoValue::TooLong) => skipped = true,
                    }
                }
                if let [first, with @ ..] = &wrong[..] {
                    let f = Fail { code: "E-INV", line: *first, regs: m.regs, access: None, l0: false, place: Some(when.into()), with: with.to_vec(), callee: None };
                    return Some(Err(Box::new(f)));
                }
                let Ok(d) = w.int(&dec.e) else { return fail(&m, "C-UNDEF", dec.line, None, None) };
                match active.iter_mut().find(|a| a.0 == i) {
                    Some(a) if d >= a.1 => return fail(&m, "E-DEC", dec.line, None, Some(String::new())),
                    Some(a) => a.1 = d,
                    None => active.push((i, d)),
                }
                m.flags = Flags::default();
                m.skipped |= skipped;
            }
            Kind::Ret => {
                for r in LISTED {
                    let out = b.outs.iter().any(|o| o.reg.0 == r);
                    if !out && !b.clobber.contains(&r) && m.regs[r as usize] != start[r as usize] {
                        let first = b.body.iter().find(|i| regs_written(&i.kind, &flow.callees).contains(&r));
                        return fail(&m, "E-CLOBBER", first?.line, None, None);
                    }
                }
                let mut outs = vec![];
                for o in &b.outs {
                    let v = match (points_into(&rs, &o.ty), m.regs[o.reg.0 as usize]) {
                        (None, _) => m.int(o.reg)?,
                        (Some(_), V::Int(0)) => u64::MAX,
                        (Some(k), at) => {
                            let bytes = m.mem[k].len() as u64;
                            let it = if let V::Ptr(p, off) = at { element(off, rs[k].elem, bytes).filter(|_| p == k) } else { None };
                            let Some(v) = it else { return fail(&m, "E-OUT", o.line, None, Some(format!(" on line {line}"))) };
                            v
                        }
                    };
                    outs.push((o.name.clone(), v));
                }
                let ints = |n: &str| input.ints.iter().chain(&outs).find(|x| x.0 == n).map(|x| x.1);
                let w = World { b, regions: &rs, ints: &ints, reg: &|_| None, now: &m.mem, entry: &input.mem, seqs };
                let mut skipped = m.skipped;
                for c in &b.give {
                    match w.truth(&c.e) {
                        Ok(true) => {}
                        Ok(false) => return fail(&m, "E-GIVE", c.line, None, Some(format!(" on line {line}"))),
                        Err(NoValue::Undefined) => return fail(&m, "C-UNDEF", c.line, None, None),
                        Err(NoValue::TooLong) => skipped = true,
                    }
                }
                return Some(Ok(Done { regs: m.regs, outs, mem: m.mem, skipped }));
            }
        }
        if let (Some(t), Some((regs, flags, mem))) = (trace.as_mut(), was) {
            if !matches!(b.body[i].kind, Kind::Label(_) | Kind::Loop { .. }) {
                t.push(Step {
                    line,
                    text: print_kind(&b.body[i].kind),
                    regs: LISTED.into_iter().filter(|r| m.regs[*r as usize] != regs[*r as usize]).map(|r| (r, m.regs[r as usize])).collect(),
                    flags: (m.flags != flags).then_some(m.flags),
                    mem: changes(&mem, &m.mem),
                });
            }
        }
        i = next;
    }
    None
}

/// The span of changed bytes in each region.
fn changes(old: &[Vec<u8>], new: &[Vec<u8>]) -> Vec<(usize, usize, Vec<u8>)> {
    let mut out = vec![];
    for (k, (a, b)) in old.iter().zip(new).enumerate() {
        let differs = |i: &usize| a[*i] != b[*i];
        if let (Some(lo), Some(hi)) = ((0..a.len()).find(differs), (0..a.len()).rev().find(differs)) {
            out.push((k, lo, b[lo..=hi].to_vec()));
        }
    }
    out
}

/// Registers, flags, region bytes and saved registers. `step` applies the instruction model.
pub struct Machine {
    pub regs: Regs,
    pub mem: Vec<Vec<u8>>,
    pub flags: Flags,
    pub stack: Vec<V>,
    /// See `Done`.
    pub skipped: bool,
}
type Bad = (usize, u64, u8);
/// The calling block, its regions and its input numbers.
type Caller<'a> = (&'a Block, &'a [Region], &'a dyn Fn(&str) -> Option<u64>);
/// What stands for the bits of an address when code is allowed to hold them but not to use them.
const JUNK: u64 = 0x5a5a_5a5a_5a5a_5a5a;

impl Machine {
    pub fn int(&self, r: Reg) -> Option<u64> {
        match self.regs[r.0 as usize] {
            V::Int(v) => Some(low(v, r.1)),
            V::Ptr(_, at) if model::is_log(r.0) => Some(at),
            _ => None,
        }
    }
    fn num(&self, r: Reg) -> u64 {
        self.int(r).expect("flow analysis let a pointer be read as a number")
    }
    fn index(&self, m: &Mem) -> Option<(crate::term::T, u8)> {
        m.index.map(|(i, s)| (b64(self.num((i, 64))), s))
    }
    fn place(&self, m: &Mem) -> Result<(usize, usize), Bad> {
        let V::Ptr(r, base) = self.regs[m.base as usize] else { panic!("flow analysis let a number be an address") };
        let off = as_const(model::address(b64(base), self.index(m), m.disp)).unwrap();
        let bytes = b64(self.mem[r].len() as u64);
        if as_bool(model::in_bounds(b64(off), m.size, bytes)) != Some(true) {
            return Err((r, off, m.size));
        }
        Ok((r, off as usize))
    }
    /// Region, offset and number of the bytes that this line reads or writes, if they are in bounds.
    fn touches(&self, k: &Kind) -> Vec<(usize, usize, usize)> {
        let mut out = vec![];
        let mut one = |m: &Mem| out.extend(self.place(m).ok().map(|(r, o)| (r, o, m.size as usize)));
        match k {
            Kind::Ins(x) if x.op != Op::Lea => {
                for o in [&x.dst, &x.src] {
                    if let Opnd::Mem(m) = o {
                        one(m);
                    }
                }
            }
            Kind::Vector(v) => v.mem().into_iter().for_each(one),
            Kind::Rep { copy } => {
                let n = self.num((model::RCX, 64));
                for r in [Some(model::RDI), copy.then_some(model::RSI)].into_iter().flatten() {
                    let V::Ptr(p, off) = self.regs[r as usize] else { continue };
                    let fits = off.checked_add(n).is_some_and(|e| e <= self.mem[p].len() as u64);
                    out.extend((fits && n > 0).then_some((p, off as usize, n as usize)));
                }
            }
            _ => {}
        }
        out
    }
    fn load(&self, m: &Mem) -> Result<u64, Bad> {
        let (r, o) = self.place(m)?;
        Ok(self.mem[r][o..o + m.size as usize].iter().rev().fold(0, |v, b| v << 8 | *b as u64))
    }
    fn read(&self, o: &Opnd) -> Result<u64, Bad> {
        match o {
            Opnd::Reg(r) => Ok(self.num(*r)),
            Opnd::Imm(v) => Ok(*v),
            Opnd::Mem(m) => self.load(m),
        }
    }

    /// Check the callee's header on the values at hand, run its body on its own
    /// part of memory, and take the results. The line in a failure is not set.
    fn call(&mut self, name: &str, flow: &Flow, fuel: &mut usize, us: Caller) -> Option<Result<(), Box<Fail>>> {
        let callee = &flow.callees[name];
        let (c, rs) = (&callee.b, regions(&callee.b));
        let fail = |l0| Some(Err(Box::new(Fail { code: "E-CALL", line: 0, regs: self.regs, access: None, l0, place: None, with: vec![], callee: None })));
        let mut ints = vec![];
        let mut at = vec![];
        for x in &c.ins {
            match self.regs[x.reg.0 as usize] {
                V::Ptr(r, off) if matches!(x.ty, Ty::Region { .. }) => at.push((r, off)),
                // Below, once the regions are known.
                _ if matches!(x.ty, Ty::Ptr(_)) => ints.push((x.name.clone(), u64::MAX)),
                _ => ints.push((x.name.clone(), self.int(x.reg)?)),
            }
        }
        let mut parts = vec![];
        for (r, (p, off)) in rs.iter().zip(&at) {
            let n = match &r.len {
                Len::Num(n) => *n,
                Len::Name(l) => ints.iter().find(|x| x.0 == *l)?.1,
            };
            let end = n.checked_mul(r.elem as u64).and_then(|len| Some((len, off.checked_add(len)?)));
            parts.push(match end {
                Some((0, _)) => 0..0,
                Some((_, end)) if end <= self.mem[*p].len() as u64 => *off as usize..end as usize,
                _ => return fail(true),
            });
        }
        for i in 0..rs.len() {
            for j in 0..i {
                let (a, b) = (&parts[i], &parts[j]);
                let shared = at[i].0 == at[j].0 && a.start.max(b.start) < a.end.min(b.end);
                if shared && (rs[i].mutable || rs[j].mutable) {
                    return fail(true);
                }
            }
        }
        for x in &c.ins {
            let (Some(k), V::Ptr(p, off)) = (points_into(&rs, &x.ty), self.regs[x.reg.0 as usize]) else { continue };
            let rel = element(off.wrapping_sub(at[k].1), rs[k].elem, parts[k].len() as u64).filter(|_| p == at[k].0);
            let Some(v) = rel else { return fail(true) };
            ints.iter_mut().find(|i| i.0 == x.name)?.1 = v;
        }
        let mem: Vec<Vec<u8>> = at.iter().zip(&parts).map(|((p, _), r)| self.mem[*p][r.clone()].to_vec()).collect();
        let input = Input { ints, mem };
        let mut skipped = false;
        let get = |n: &str| input.ints.iter().find(|x| x.0 == n).map(|x| x.1);
        let w = World { b: c, regions: &rs, ints: &get, reg: &|_| None, now: &input.mem, entry: &input.mem, seqs: &Default::default() };
        for l in &c.need {
            match w.truth(&l.e) {
                Ok(true) => {}
                Err(NoValue::TooLong) => skipped = true,
                _ => return fail(!reads_region(c, &l.e)),
            }
        }
        // `live` lines of both sides: as in `symex`, but only for memory as it is now.
        let (b, ours, ints) = us;
        let mine = World { b, regions: ours, ints, reg: &|_| None, now: &self.mem, entry: &self.mem, seqs: &Default::default() };
        for (k, r) in rs.iter().enumerate() {
            let (p, off) = at[k];
            let dead = |place| Some(Err(Box::new(Fail { code: "E-LIVE", line: 0, regs: self.regs, access: None, l0: false, place: Some(place), with: vec![], callee: None })));
            let (l, its) = (b.live.iter().find(|l| l.region == ours[p].name), c.live.iter().find(|l| l.region == r.name));
            if let (Some(l), None) = (l, its) {
                let mut read = vec![];
                regions_read(&l.rule, &mut read);
                let changed = |j: &usize| rs[*j].mutable && !parts[*j].is_empty() && read.contains(&ours[at[*j].0].name);
                if let Some(j) = (0..rs.len()).filter(|_| !parts[k].is_empty()).find(changed) {
                    return dead(format!("because it can change `{}`, which that line reads", rs[j].name));
                }
            }
            for i in (0..parts[k].len() as u64).filter(|_| l.is_some() || its.is_some()) {
                let we = l.map_or(Ok(true), |l| mine.live(l, (off + i) / ours[p].elem as u64)).ok()?;
                let they = its.map_or(Ok(true), |l| w.live(l, i / r.elem as u64)).ok()?;
                if we != they {
                    return dead(format!("`{}`", r.name));
                }
            }
        }
        // The callee sees its own regions, and nothing of our other pointers.
        let mut start = self.regs.map(|v| if let V::Ptr(..) = v { V::Int(JUNK) } else { v });
        let pointers = c.ins.iter().filter(|x| matches!(x.ty, Ty::Region { .. }));
        pointers.enumerate().for_each(|(k, x)| start[x.reg.0 as usize] = V::Ptr(k, 0));
        for x in c.ins.iter().filter(|x| matches!(x.ty, Ty::Ptr(_))) {
            start[x.reg.0 as usize] = pointer(&rs, x, 0, get(&x.name)?);
        }
        let inner = |f: Box<Fail>| {
            let callee = Some((name.to_string(), f));
            Some(Err(Box::new(Fail { code: "", line: 0, regs: self.regs, access: None, l0: false, place: None, with: vec![], callee })))
        };
        let whole = |code| inner(Box::new(Fail { code, line: c.line, regs: self.regs, access: None, l0: false, place: None, with: vec![], callee: None }));
        // A body that cannot run, or does not end, is the callee's fault and not ours.
        let Some(its) = &callee.flow else { return whole("E-CALL") };
        let d = match enter(c, its, &input, start, false, fuel, None, &Seqs::default()) {
            Some(Ok(d)) => d,
            Some(Err(f)) => return inner(f),
            None => return whole("E-DEC"),
        };
        self.skipped |= skipped || d.skipped;
        for (k, _) in rs.iter().enumerate().filter(|(_, r)| r.mutable) {
            self.mem[at[k].0][parts[k].clone()].copy_from_slice(&d.mem[k]);
        }
        for r in c.clobber.iter().copied().chain(c.outs.iter().map(|o| o.reg.0)) {
            self.regs[r as usize] = match d.regs[r as usize] {
                // `flow` lets nobody look at a pointer that is not an output.
                V::Ptr(k, off) if c.outs.iter().any(|o| o.reg.0 == r) => V::Ptr(at[k].0, at[k].1.wrapping_add(off)),
                V::Ptr(..) => V::Int(JUNK),
                v => v,
            };
        }
        self.flags = Flags::default();
        Some(Ok(()))
    }

    /// `rep movsb` or `rep stosb`. None if it leaves a region, or if what it reads and writes overlaps.
    pub fn rep(&mut self, copy: bool) -> Option<()> {
        let n = self.num((model::RCX, 64));
        let part = |r: u8| {
            let V::Ptr(p, off) = self.regs[r as usize] else { panic!("flow analysis let a number be an address") };
            let end = off.checked_add(n).filter(|e| *e <= self.mem[p].len() as u64);
            Some((p, if n == 0 { 0..0 } else { off as usize..end? as usize }, V::Ptr(p, off.wrapping_add(n))))
        };
        let (to, at, after) = part(model::RDI)?;
        let bytes = if copy {
            let (from, src, after) = part(model::RSI)?;
            if from == to && src.start.max(at.start) < src.end.min(at.end) {
                return None;
            }
            let bytes = self.mem[from][src].to_vec();
            self.regs[model::RSI as usize] = after;
            bytes
        } else {
            vec![self.num((model::RAX, 8)) as u8; at.len()]
        };
        self.mem[to][at].copy_from_slice(&bytes);
        self.regs[model::RDI as usize] = after;
        self.regs[model::RCX as usize] = V::Int(0);
        Some(())
    }

    fn vec(&self, r: u8) -> model::Bytes {
        let (V::Vec(v) | V::Wide(v, _)) = self.regs[r as usize] else { panic!("not a vector register") };
        v.to_le_bytes().map(|b| bv(8, b as u64))
    }
    fn wide(&self, r: u8) -> model::Wide {
        let V::Wide(a, b) = self.regs[r as usize] else { panic!("the upper half is not known") };
        let bytes = [a.to_le_bytes(), b.to_le_bytes()].concat();
        model::Wide::from(std::array::from_fn(|k| bv(8, bytes[k] as u64)))
    }
    pub fn vector(&mut self, v: &Vector) -> Result<(), Bad> {
        let join = |b: [u8; 16]| V::Vec(u128::from_le_bytes(b));
        let num = |b: crate::term::T| as_const(b).unwrap();
        let fold = |b: model::Bytes| join(b.map(|b| num(b) as u8));
        let join2 = |b: &[u8]| V::Wide(u128::from_le_bytes(b[..16].try_into().unwrap()), u128::from_le_bytes(b[16..].try_into().unwrap()));
        let fold2 = |b: model::Wide| join2(&b.bytes.map(|b| num(b) as u8));
        let (to, val) = match *v {
            Vector::Load(d, m) => {
                let (r, o) = self.place(&m)?;
                (d, join(self.mem[r][o..o + 16].try_into().unwrap()))
            }
            Vector::Store(m, s) => {
                let (r, o) = self.place(&m)?;
                let bytes = self.vec(s).map(|b| num(b) as u8);
                self.mem[r][o..o + 16].copy_from_slice(&bytes);
                return Ok(());
            }
            Vector::Movq(d, s) => (d, fold(model::movq(b64(self.num((s, 64)))))),
            Vector::Punpcklqdq(d, s) => (d, fold(model::punpcklqdq(self.vec(d), self.vec(s)))),
            Vector::Pcmpeqb(d, s) => (d, fold(model::pcmpeqb(self.vec(d), self.vec(s)))),
            Vector::Four(op, d, s) => (d, fold(model::four(op, self.vec(d), self.vec(s), if op == Four::Rounds { self.vec(model::XMM0) } else { [bv(8, 0); 16] }))),
            Vector::Shuffle(d, s, n) => (d, fold(model::pshufd(self.vec(s), n))),
            Vector::Along(d, s, n) => (d, fold(model::palignr(self.vec(d), self.vec(s), n))),
            Vector::Pmovmskb(d, s) => (d, V::Int(num(model::pmovmskb(self.vec(s))))),
            Vector::Vload(d, m) => {
                let (r, o) = self.place(&m)?;
                (d, join2(&self.mem[r][o..o + 32]))
            }
            Vector::Vstore(m, s) => {
                let (r, o) = self.place(&m)?;
                let bytes = self.wide(s).bytes.map(|b| num(b) as u8);
                self.mem[r][o..o + 32].copy_from_slice(&bytes);
                return Ok(());
            }
            Vector::Vpbroadcastb(d, s) => (d, fold2(model::vpbroadcastb(self.vec(s)))),
            Vector::Vlanes(_, d, ..) if v.zeroing() => (d, V::Wide(0, 0)),
            Vector::Vlanes(op, d, a, b) => (d, fold2(model::vlanes(op, self.wide(a), self.wide(b)))),
            Vector::Vwords(op, d, a, n) => (d, fold2(model::vwords(op, self.wide(a), n))),
            Vector::Vhalves(d, a, b, n) => {
                // The upper half may be junk if it is not picked. A changed program may pick it all the same.
                let of = |r: u8| if let V::Vec(_) = self.regs[r as usize] { model::with_upper(self.vec(r), [bv(8, 0); 16]) } else { self.wide(r) };
                (d, fold2(model::vhalves(of(a), of(b), n)))
            }
            Vector::Vpmovmskb(d, s) => (d, V::Int(num(model::vpmovmskb(self.wide(s))))),
            Vector::Vzeroupper => {
                for r in model::XMM0..LOGS {
                    if let V::Wide(..) = self.regs[r as usize] {
                        self.regs[r as usize] = fold(model::lower(self.wide(r)));
                    }
                }
                return Ok(());
            }
        };
        self.regs[to as usize] = val;
        Ok(())
    }

    pub fn step(&mut self, x: &Ins) -> Result<(), Bad> {
        let w = x.width();
        if let (Op::Test, Opnd::Reg((r, 64)), true) = (x.op, x.dst, x.dst == x.src) {
            if let V::Ptr(..) = self.regs[r as usize] {
                self.flags = Flags { zf: Some(crate::term::bool(false)), ..Flags::default() };
                return Ok(());
            }
        }
        if let (Op::Sub, Opnd::Reg((d, 64)), Opnd::Reg((s, 64))) = (x.op, x.dst, x.src) {
            if let (V::Ptr(_, a), V::Ptr(_, b)) = (self.regs[d as usize], self.regs[s as usize]) {
                self.regs[d as usize] = V::Int(a.wrapping_sub(b));
                self.flags = Flags::default();
                return Ok(());
            }
        }
        if let (Opnd::Reg((d, 64)), true) = (x.dst, x.op.writes_dst()) {
            let d = d as usize;
            match (x.op, x.src, self.regs[d]) {
                (Op::Mov, Opnd::Reg((s, 64)), _) => {
                    self.regs[d] = self.regs[s as usize];
                    return Ok(());
                }
                (Op::Add | Op::Sub, _, V::Ptr(r, off)) => {
                    let v = self.read(&x.src)?;
                    self.regs[d] = V::Ptr(r, if x.op == Op::Add { off.wrapping_add(v) } else { off.wrapping_sub(v) });
                    self.flags = Flags::default();
                    return Ok(());
                }
                (Op::Lea, Opnd::Mem(m), _) => {
                    let at = |base| as_const(model::address(b64(base), self.index(&m), m.disp)).unwrap();
                    self.regs[d] = match self.regs[m.base as usize] {
                        V::Ptr(r, off) => V::Ptr(r, at(off)),
                        V::Int(v) => V::Int(at(v)),
                        V::Vec(_) | V::Wide(..) => unreachable!("an address starts with a 64-bit register"),
                    };
                    return Ok(());
                }
                _ => {}
            }
        }
        let zeroing = x.op == Op::Xor && x.dst == x.src;
        let sw = x.src.width().unwrap_or(w);
        let mut b = bv(sw, if zeroing { 0 } else { self.read(&x.src)? });
        if x.op == Op::Movzx {
            b = zx(32, b);
        }
        let a = match x.op.reads_dst() {
            true if zeroing => Some(bv(w, 0)),
            true => Some(bv(w, self.read(&x.dst)?)),
            false => None,
        };
        let out = model::exec(x.op, a, b, &self.flags);
        self.flags = out.flags;
        if let Some(h) = out.high {
            self.regs[model::RDX as usize] = V::Int(as_const(h).unwrap());
        }
        let Some(v) = out.val else { return Ok(()) };
        match x.dst {
            Opnd::Reg((r, _)) => {
                let old = match self.regs[r as usize] {
                    V::Int(o) => o,
                    _ => JUNK,
                };
                self.regs[r as usize] = V::Int(as_const(model::write_reg(b64(old), v)).unwrap());
            }
            Opnd::Mem(m) => {
                let (r, o) = self.place(&m)?;
                let bytes = as_const(v).unwrap().to_le_bytes();
                self.mem[r][o..o + m.size as usize].copy_from_slice(&bytes[..m.size as usize]);
            }
            Opnd::Imm(_) => unreachable!(),
        }
        Ok(())
    }
}

/// Try a longer mutable byte buffer with the other arguments of a failing run.
/// Rebuild every region (several can share a length) and recheck the header.
pub(crate) fn wide_store(b: &Block, failed: &Input, size: u64) -> Option<Input> {
    b.avx2().then_some(())?;
    let rs = regions(b);
    let len = rs.iter().find_map(|r| match &r.len {
        Len::Name(n) if r.mutable && r.elem == 1 => Some(n),
        _ => None,
    })?;
    let width = b.ins.iter().find(|x| x.name == *len)?.ty.number()?;
    if low(size, width) != size {
        return None;
    }
    let mut ints = failed.ints.clone();
    ints.iter_mut().find(|(n, _)| n == len)?.1 = size;
    // Cap total memory before allocation. A copy needs two 2 KiB buffers.
    let bytes = rs.iter().try_fold(0usize, |sum, r| sum.checked_add(byte_len(r, &ints)?))?;
    if bytes > 4096 {
        return None;
    }
    let mem = fill(&rs, &ints, &mut Rng(1), 1)?;
    let i = Input { ints, mem };
    allowed(b, &rs, &i)?;
    Some(i)
}

#[test]
fn wide_store_respects_the_header() {
    let source = include_str!("../programs/bytes_avx2.tn");
    let copy = |src: &str| parse(src).unwrap().into_iter().find(|b| b.name == "copy_bytes_avx2").unwrap();
    let b = copy(source);
    let small = Input { ints: vec![("n".into(), 1)], mem: vec![vec![0], vec![1]] };
    let long = wide_store(&b, &small, 2048).unwrap();
    assert_eq!(long.mem.iter().map(Vec::len).collect::<Vec<_>>(), [2048, 2048]);
    assert_ne!(long.mem[0], long.mem[1]);
    assert!(wide_store(&b, &small, 2049).is_none());
    let narrow = copy(&source.replace("rdx = n: u64", "dl = n: u8"));
    assert!(wide_store(&narrow, &small, 257).is_none());
    let bounded = copy(&source.replace("  give forall i in 0..n: dst[i] == src[i]", "  need n <= 256\n  give forall i in 0..n: dst[i] == src[i]"));
    assert!(wide_store(&bounded, &small, 256).is_some());
    assert!(wide_store(&bounded, &small, 257).is_none());
}

#[test]
fn comparison_inputs_obey_the_header() {
    let source = include_str!("../programs/bytes_avx2.tn");
    let inputs = |src: &str| {
        let b = parse(src).unwrap().into_iter().find(|b| b.name == "find_difference_avx2").unwrap();
        comparison_inputs(&b)
    };
    let cases = inputs(source);
    assert_eq!(cases.len(), 8);
    for (k, i) in cases.iter().enumerate() {
        let len = if k < 4 { 128 } else { 256 };
        assert_eq!(i.ints, [("n".to_string(), len as u64)]);
        assert_eq!(i.mem[0], vec![0; len]);
        let mut expected = vec![0; len];
        expected[32 * (k % 4 + 1) - 1] = 1;
        assert_eq!(i.mem[1], expected);
    }
    assert_eq!(inputs(&source.replace("rdx = n: u64", "dl = n: u8")), cases[..4]);
    assert_eq!(inputs(&source.replace("  give r <= n", "  need n > 128\n  give r <= n")), cases[4..]);
    assert!(inputs(&source.replace("b: &[u8; n]", "b: &mut [u8; n]")).is_empty());
    assert!(inputs(&source.replace("b: &[u8; n]", "b: &[u8; 128]")).is_empty());
    assert!(inputs(&source.replace("  cpu avx2\n", "")).is_empty());
}

#[test]
fn search_inputs_obey_the_header() {
    let source = include_str!("../programs/bytes_avx2.tn");
    let inputs = |src: &str| {
        let b = parse(src).unwrap().into_iter().find(|b| b.name == "find_byte_avx2").unwrap();
        search_inputs(&b)
    };
    let cases = inputs(source);
    assert_eq!(cases.len(), 10);
    for (k, i) in cases.iter().enumerate() {
        let at = 32 * (k % 5);
        let n = 128 * (1 + k / 5) + usize::from(at == 128);
        assert_eq!(i.ints, [("n".into(), n as u64), ("want".into(), 1)]);
        let mut expected = vec![0; n];
        expected[at] = 1;
        assert_eq!(i.mem, [expected]);
    }
    assert_eq!(inputs(&source.replace("rsi = n: u64", "sil = n: u8")), cases[..5]);
    assert_eq!(inputs(&source.replace("  give r <= n", "  need n > 129\n  give r <= n")), cases[5..]);
    assert!(inputs(&source.replace("buf: &[u8; n]", "buf: &mut [u8; n]")).is_empty());
    assert!(inputs(&source.replace("dl = want: u8", "edx = want: u32")).is_empty());
    assert!(inputs(&source.replace("  cpu avx2\n", "")).is_empty());
    let reordered = source.replace("  in rsi = n: u64\n  in dl = want: u8", "  in dl = key: u8\n  in rsi = n: u64")
        .replace("want", "key");
    assert_eq!(inputs(&reordered)[0].ints, [("key".into(), 1), ("n".into(), 128)]);
}
