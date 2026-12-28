//! Breaks a block in small ways and sees whether its contract notices (SPEC section 7, check 4).
use crate::contract::*;
use crate::flow::{self, Know};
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
fn mutants(b: &Block) -> Vec<Mutant> {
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
    let flow = flow::analyze(b).ok();
    let rs = regions(b);
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Jcc(c, l) => {
                put(i, vec![]);
                for d in [Cond::E, Cond::B, Cond::Be].into_iter().filter(|d| d != c) {
                    put(i, vec![Kind::Jcc(d, l.clone())]);
                }
            }
            Kind::Ins(x) => {
                put(i, vec![]);
                if let Opnd::Imm(v) = x.src {
                    for d in [1, u64::MAX] {
                        put(i, vec![Kind::Ins(Ins { src: Opnd::Imm(v.wrapping_add(d) & mask(x.width())), ..*x })]);
                    }
                }
                let swap = match x.op {
                    Op::Add => Some(Op::Xor),
                    Op::Xor => Some(Op::Add),
                    Op::Test => Some(Op::Cmp),
                    Op::Cmp => Some(Op::Test),
                    Op::Mov => Some(Op::Add),
                    Op::Movzx => None,
                };
                if let Some(op) = swap {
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
                let Some(at) = flow.as_ref().map(|f| &f.at[i]) else { continue };
                for (p, k) in at.regs.iter().enumerate() {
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
            Kind::Label(_) | Kind::Loop { .. } => {}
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
pub fn score(b: &Block, small: &[Input], generated: &[Input]) -> Option<Score> {
    let flow = flow::analyze(b).ok()?;
    let rs = regions(b);
    let mut base: Vec<(&Input, Done)> = vec![];
    let short: Vec<Input> = generated.iter().filter(|i| i.mem.iter().map(|m| m.len()).sum::<usize>() <= 48).cloned().collect();
    for i in spread(small, 50).into_iter().chain(spread(&short, 50)) {
        // An input that takes too long says nothing about the mutants.
        if let Some(r) = interp::run_with(b, &flow, i, false) {
            base.push((i, r.ok()?));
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

    for m in mutants(b) {
        sc.code += 1;
        let mut worst: (Diff, Option<(usize, Done)>) = (Diff::Same, None);
        let ok = flow::analyze(&m.b).is_ok_and(|f| {
            base.iter().enumerate().all(|(k, (i, was))| {
                let Some(Ok(d)) = interp::run_with(&m.b, &f, i, false) else { return false };
                let df = diff(i, was, &d.outs, &d.mem);
                if df != Diff::Same && worst.0 != Diff::Fixed && df != worst.0 {
                    worst = (df, Some((k, d)));
                }
                true
            })
        });
        sc.note(ok.then_some(worst.0), || {
            let (k, d) = worst.1.as_ref().unwrap();
            example(base[*k].0, &base[*k].1, &d.outs, &d.mem, Some(&m))
        });
    }

    for (i, was) in &base {
        let mut attempt = |outs: &[(String, u64)], mem: &[Vec<u8>]| {
            sc.result += 1;
            let get = |n: &str| i.ints.iter().chain(outs).find(|x| x.0 == n).map(|x| x.1);
            let w = World { b, regions: &rs, ints: &get, reg: &|_| None, now: mem, entry: &i.mem };
            let ok = b.give.iter().all(|c| w.truth(&c.e) == Some(true));
            sc.note(ok.then(|| diff(i, was, outs, mem)), || example(i, was, outs, mem, None));
        };
        for (k, o) in b.outs.iter().enumerate() {
            for bit in [0, o.reg.1 - 1] {
                let mut outs = was.outs.clone();
                outs[k].1 ^= 1 << bit;
                attempt(&outs, &was.mem);
            }
        }
        for (k, _) in rs.iter().enumerate().filter(|r| r.1.mutable) {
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
