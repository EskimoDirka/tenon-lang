//! Breaks a block in small ways and sees whether its contract notices (SPEC section 7, check 4).
use crate::check::in_parallel;
use crate::contract::*;
use crate::flow::{self, Flow, Know};
use crate::interp::{self, Done, Input};
use crate::json::{obj, s, J};
use crate::model::{Cond, Op};
use crate::syntax::*;
use crate::term::mask;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    /// Broken programs tried.
    pub code: usize,
    /// Broken results tried: one output or byte changed after a correct run.
    pub result: usize,
    pub caught: usize,
    /// Behaved like the original on every input tried.
    pub same: usize,
    /// Differed only where a `loose` line allows it.
    pub loose: usize,
    /// Differed elsewhere, and the contract did not notice.
    pub missed: usize,
    /// The first missed one, else the first that `loose` let through.
    pub example: Option<J>,
}
impl Score {
    pub fn json(&self) -> J {
        let n = |x: usize| J::Num(x as u64);
        let mut kv = vec![
            ("code", n(self.code)),
            ("result", n(self.result)),
            ("caught", n(self.caught)),
            ("same", n(self.same)),
            ("loose", n(self.loose)),
            ("missed", n(self.missed)),
        ];
        kv.extend(self.example.clone().map(|e| ("example", e)));
        obj(kv)
    }
    fn note(&mut self, d: Option<Diff>, example: impl FnOnce() -> J) {
        match d {
            None => self.caught += 1,
            Some(Diff::Same) => self.same += 1,
            Some(Diff::Loose) => {
                self.loose += 1;
                if self.example.is_none() {
                    self.example = Some(example());
                }
            }
            Some(Diff::Fixed) => {
                self.missed += 1;
                if self.missed == 1 {
                    self.example = Some(example());
                }
            }
        }
    }
}

struct Mutant {
    line: usize,
    from: String,
    to: String,
    b: Block,
}

/// Every mutant is a program that an agent could have written.
fn mutants(b: &Block, flow: &Flow) -> Vec<Mutant> {
    let mut out: Vec<Mutant> = vec![];
    let mut put = |i: usize, new: Vec<Kind>| {
        let it = &b.body[i];
        let mut n = b.clone();
        n.body.splice(i..=i, new.iter().map(|k| Item { line: it.line, kind: k.clone() }));
        // Skips forms that the language does not have, such as a constant that no longer fits.
        if parse(&print_block(&n)).is_ok_and(|p| print(&p) == print_block(&n)) {
            let to = new.iter().map(print_kind).collect::<Vec<_>>().join("; ");
            out.push(Mutant { line: it.line, from: print_kind(&it.kind), to, b: n });
        }
    };
    let rs = regions(b);
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Jcc(c, l) => {
                put(i, vec![]);
                for d in c.near() {
                    put(i, vec![Kind::Jcc(*d, l.clone())]);
                }
            }
            Kind::Ins(x) => {
                put(i, vec![]);
                if let Opnd::Imm(v) = x.src {
                    for d in [1, u64::MAX] {
                        put(i, vec![Kind::Ins(Ins { src: Opnd::Imm(v.wrapping_add(d) & mask(x.width())), ..*x })]);
                    }
                }
                let swaps = match x.op {
                    Op::Add => vec![Op::Xor],
                    Op::Xor => vec![Op::Add],
                    Op::Test => vec![Op::Cmp],
                    Op::Cmp => vec![Op::Test],
                    Op::Mov | Op::Imul | Op::Adc => vec![Op::Add],
                    Op::Sub => vec![Op::Add],
                    Op::Sbb => vec![Op::Sub],
                    Op::And => vec![Op::Or],
                    Op::Or => vec![Op::And],
                    Op::Neg => vec![Op::Not],
                    Op::Not => vec![Op::Neg],
                    Op::Shl | Op::Sar => vec![Op::Shr],
                    Op::Shr => vec![Op::Shl, Op::Sar],
                    Op::Rol => vec![Op::Ror],
                    Op::Ror => vec![Op::Rol],
                    Op::Cmov(c) => {
                        let exists = |d: &&Cond| matches!(d, Cond::E | Cond::Ne | Cond::B | Cond::Ae);
                        c.near().iter().filter(exists).map(|d| Op::Cmov(*d)).collect()
                    }
                    Op::Movzx | Op::Lea | Op::Bswap | Op::Mul | Op::Div | Op::Bsf => vec![],
                };
                for op in swaps {
                    put(i, vec![Kind::Ins(Ins { op, ..*x })]);
                }
                if x.op == Op::Cmp && !matches!(x.src, Opnd::Imm(_)) {
                    put(i, vec![Kind::Ins(Ins { dst: x.src, src: x.dst, ..*x })]);
                }
                for (a, make) in [(x.dst, true), (x.src, false)] {
                    if let Opnd::Mem(m) = a {
                        let m = Opnd::Mem(Mem { disp: m.disp + 1, ..m });
                        put(i, vec![Kind::Ins(if make { Ins { dst: m, ..*x } } else { Ins { src: m, ..*x } })]);
                    }
                }
                // A wrong bit in the value just written. It also changes the flags, so not after `cmp`.
                if x.op.writes_dst() {
                    let flip = Ins { op: Op::Xor, dst: x.dst, src: Opnd::Imm(1) };
                    put(i, vec![it.kind.clone(), Kind::Ins(flip)]);
                }
            }
            Kind::Ret => {
                // A stray write just before the end.
                let at = &flow.at[i];
                for (p, k) in at.regs[..16].iter().enumerate() {
                    if !matches!(k, Know::Ptr(r) if rs[*r].mutable) {
                        continue;
                    }
                    let ints = (0..16u8).filter(|r| at.regs[*r as usize] == Know::Int(64)).map(|r| Some((r, 1)));
                    for index in std::iter::once(None).chain(ints) {
                        let dst = Opnd::Mem(Mem { size: 1, base: p as u8, index, disp: 0 });
                        put(i, vec![Kind::Ins(Ins { op: Op::Mov, dst, src: Opnd::Imm(90) }), Kind::Ret]);
                    }
                }
            }
            Kind::Jmp(_) | Kind::Call(_) | Kind::Port { .. } => put(i, vec![]),
            Kind::Vector(v) => {
                put(i, vec![]);
                let next = |m: Mem| Mem { disp: m.disp + 1, ..m };
                match *v {
                    Vector::Load(d, m) => put(i, vec![Kind::Vector(Vector::Load(d, next(m)))]),
                    Vector::Store(m, s) => put(i, vec![Kind::Vector(Vector::Store(next(m), s))]),
                    Vector::Punpcklqdq(d, s) => put(i, vec![Kind::Vector(Vector::Pcmpeqb(d, s))]),
                    Vector::Pcmpeqb(d, s) => put(i, vec![Kind::Vector(Vector::Punpcklqdq(d, s))]),
                    Vector::Four(op, d, s) => {
                        let op = match op {
                            Four::Add => Four::Msg1,
                            Four::Msg1 => Four::Msg2,
                            Four::Msg2 => Four::Msg1,
                            // The places and what they pick from, and the two halves of the state, swapped.
                            Four::Bytes | Four::Rounds => op,
                        };
                        let (d2, s2) = if let Four::Bytes | Four::Rounds = op { (s, d) } else { (d, s) };
                        put(i, vec![Kind::Vector(Vector::Four(op, d2, s2))]);
                    }
                    Vector::Shuffle(d, s, n) => put(i, vec![Kind::Vector(Vector::Shuffle(d, s, n ^ 1))]),
                    Vector::Along(d, s, n) => put(i, vec![Kind::Vector(Vector::Along(d, s, if n == 1 { 2 } else { n ^ 1 }))]),
                    // A wrong bit in the mask.
                    Vector::Pmovmskb(d, _) | Vector::Vpmovmskb(d, _) => {
                        let flip = Ins { op: Op::Xor, dst: Opnd::Reg((d, 32)), src: Opnd::Imm(1) };
                        put(i, vec![it.kind.clone(), Kind::Ins(flip)]);
                    }
                    Vector::Movq(..) => {}
                    Vector::Vload(d, m) => put(i, vec![Kind::Vector(Vector::Vload(d, next(m)))]),
                    Vector::Vstore(m, s) => put(i, vec![Kind::Vector(Vector::Vstore(next(m), s))]),
                    Vector::Vlanes(op, d, a, b) => {
                        let (op, a, b) = match op {
                            Lanes::Or => (Lanes::And, a, b),
                            Lanes::Eq | Lanes::And => (Lanes::Or, a, b),
                            Lanes::Xor => (Lanes::Add, a, b),
                            Lanes::Add => (Lanes::Xor, a, b),
                            // The places and what they pick from, swapped.
                            Lanes::Bytes => (Lanes::Bytes, b, a),
                        };
                        put(i, vec![Kind::Vector(Vector::Vlanes(op, d, a, b))]);
                    }
                    // One further or nearer, and another place for the lowest number.
                    Vector::Vwords(op, d, a, n) => {
                        let n = if op != Words::Shuffle && n & 30 == 0 { 2 } else { n ^ 1 };
                        put(i, vec![Kind::Vector(Vector::Vwords(op, d, a, n))]);
                    }
                    Vector::Vhalves(d, a, b, n) => put(i, vec![Kind::Vector(Vector::Vhalves(d, a, b, n ^ 1))]),
                    Vector::Vpbroadcastb(..) | Vector::Vzeroupper => {}
                }
            }
            Kind::Rep { copy } => {
                put(i, vec![]);
                put(i, vec![Kind::Rep { copy: !copy }]);
                // One byte too few or too many.
                for op in [Op::Sub, Op::Add] {
                    let count = Ins { op, dst: Opnd::Reg((crate::model::RCX, 64)), src: Opnd::Imm(1) };
                    put(i, vec![Kind::Ins(count), it.kind.clone()]);
                }
            }
            // Dropping one `push` or `pop` never keeps the stack balanced; saving the wrong register can.
            Kind::Push(r) | Kind::Pop(r) => {
                let other = if *r == 3 { 5 } else { 3 };
                let push = matches!(it.kind, Kind::Push(_));
                put(i, vec![if push { Kind::Push(other) } else { Kind::Pop(other) }]);
            }
            // Another `ghost` line would be another proof of the same code.
            Kind::Label(_) | Kind::Loop { .. } | Kind::Ghost(_) => {}
        }
    }
    out
}

/// Up to `n` inputs spread evenly over the list, which goes from small to large.
fn spread(all: &[Input], n: usize) -> Vec<&Input> {
    let step = all.len().div_ceil(n).max(1);
    all.iter().step_by(step).collect()
}

fn hex(b: &[u8]) -> J {
    s(b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}
pub fn result_json(rs: &[Region], outs: &[(String, u64)], mem: &[Vec<u8>]) -> J {
    let m = rs.iter().zip(mem).filter(|x| x.0.mutable).map(|(r, m)| (r.name.clone(), hex(m)));
    J::Obj(outs.iter().map(|(k, v)| (k.clone(), J::Num(*v))).chain(m).collect())
}
pub fn input_json(rs: &[Region], i: &Input) -> Vec<(&'static str, J)> {
    let ints = i.ints.iter().map(|(k, v)| (k.clone(), J::Num(*v))).collect();
    let mem = rs.iter().zip(&i.mem).map(|(r, m)| (r.name.clone(), hex(m))).collect();
    vec![("in", J::Obj(ints)), ("mem", J::Obj(mem))]
}

/// `b` must already pass its own contract on these inputs; none if it does not.
pub fn score(b: &Block, flow: &Flow, small: &[Input], generated: &[Input]) -> Option<Score> {
    let rs = regions(b);
    let mut base: Vec<(&Input, Done, Seqs)> = vec![];
    let size = |i: &Input| i.mem.iter().map(|m| m.len()).sum::<usize>();
    // Short ones, or the shortest there are: regions may have a fixed size.
    let most = generated.iter().map(size).min().unwrap_or(0).max(48);
    let short: Vec<Input> = generated.iter().filter(|i| size(i) <= most).cloned().collect();
    for i in spread(small, 50).into_iter().chain(spread(&short, 50)) {
        // An input that takes too long says nothing about the mutants.
        let seqs = Seqs::default();
        if let Some(r) = interp::run_again(b, flow, i, &seqs) {
            base.push((i, r.ok()?, seqs));
        }
    }
    let mut sc = Score::default();
    let diff = |i: &Input, x: &Done, outs: &[(String, u64)], mem: &[Vec<u8>]| {
        compare(b, &rs, &i.ints, &i.mem, &Outcome { outs: &x.outs, mem: &x.mem }, &Outcome { outs, mem })
    };
    let example = |i: &Input, was: &Done, outs: &[(String, u64)], mem: &[Vec<u8>], m: Option<&Mutant>| {
        let mut kv = vec![];
        if let Some(m) = m {
            let l = J::Num(m.line as u64);
            kv.push(("edit", obj(vec![("line", l), ("from", s(m.from.clone())), ("to", s(m.to.clone()))])));
        }
        kv.extend(input_json(&rs, i));
        kv.push(("result", result_json(&rs, outs, mem)));
        kv.push(("was", result_json(&rs, &was.outs, &was.mem)));
        obj(kv)
    };

    // In fixed pieces, each with its own store of sequences.
    let all = mutants(b, flow);
    let pieces: Vec<&[Mutant]> = all.chunks(all.len().div_ceil(16).max(1)).collect();
    let try_one = |m: &Mutant, base: &[(&Input, Done, Seqs)]| {
        let mut worst: (Diff, Option<(usize, Done)>) = (Diff::Same, None);
        let ok = flow::analyze(&m.b, &flow.callees).is_ok_and(|f| {
            base.iter().enumerate().all(|(k, (i, was, seqs))| {
                let Some(Ok(d)) = interp::run_again(&m.b, &f, i, seqs) else { return false };
                // A contract line that could not be tried has not noticed anything, nor missed it.
                let df = if d.skipped { Diff::Same } else { diff(i, was, &d.outs, &d.mem) };
                if df != Diff::Same && worst.0 != Diff::Fixed && df != worst.0 {
                    worst = (df, Some((k, d)));
                }
                true
            })
        });
        (ok.then_some(worst.0), worst.1)
    };
    let shared: Vec<(&Input, Done)> = base.iter().map(|x| (x.0, x.1.clone())).collect();
    let found = in_parallel(pieces.len(), |k| {
        let base: Vec<(&Input, Done, Seqs)> = shared.iter().map(|x| (x.0, x.1.clone(), Seqs::default())).collect();
        pieces[k].iter().map(|m| try_one(m, &base)).collect::<Vec<_>>()
    });
    for (m, (verdict, worst)) in all.iter().zip(found.into_iter().flatten()) {
        sc.code += 1;
        sc.note(verdict, || {
            let (k, d) = worst.as_ref().unwrap();
            example(base[*k].0, &base[*k].1, &d.outs, &d.mem, Some(m))
        });
    }

    for (i, was, seqs) in &base {
        let mut attempt = |outs: &[(String, u64)], mem: &[Vec<u8>]| {
            let get = |n: &str| i.ints.iter().chain(outs).find(|x| x.0 == n).map(|x| x.1);
            let w = World { b, regions: &rs, ints: &get, reg: &|_| None, now: mem, entry: &i.mem, seqs };
            // No code can return such a pointer.
            if !pointers_fit(b, &rs, &[&i.ints[..], outs].concat()) {
                return;
            }
            let seen: Vec<_> = b.give.iter().map(|c| w.truth(&c.e)).collect();
            let ok = seen.iter().all(|t| *t == Ok(true));
            if !ok && seen.iter().all(|t| matches!(t, Ok(true) | Err(NoValue::TooLong))) {
                return;
            }
            sc.result += 1;
            sc.note(ok.then(|| diff(i, was, outs, mem)), || example(i, was, outs, mem, None));
        };
        for (k, o) in b.outs.iter().enumerate() {
            for bit in [0, o.reg.1 - 1] {
                let mut outs = was.outs.clone();
                outs[k].1 ^= 1 << bit;
                attempt(&outs, &was.mem);
            }
        }
        for (k, _) in rs.iter().enumerate().filter(|r| r.1.mutable && !r.1.ghost) {
            for at in 0..was.mem[k].len().min(16) {
                for bit in [1, 0x80] {
                    let mut mem = was.mem.clone();
                    mem[k][at] ^= bit;
                    attempt(&was.outs, &mem);
                }
            }
        }
    }
    Some(sc)
}
