//! Shows what the checker knows: at one line for every input, or step by step
//! for one input. Nothing here decides a verdict.
use crate::contract::*;
use crate::flow::{Flow, Know};
use crate::interp::{self, Input, Step, V};
use crate::json::{obj, s, J};
use crate::model::Flags;
use crate::mutate::result_json;
use crate::symex::{self, Entry, State, Val};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use std::collections::HashMap;

/// Longer texts than this help nobody.
const LONG: usize = 240;
const MAX_WAYS: usize = 8;
/// Steps shown from each end of a long run.
const SHOWN: usize = 60;

struct Text {
    names: HashMap<T, String>,
    done: HashMap<T, (String, bool)>,
}
fn num(v: u64) -> String {
    if v < 65536 {
        v.to_string()
    } else if v == u64::MAX {
        "MAX".into()
    } else {
        format!("{v:#x}")
    }
}
/// The parts of `m[off]`, `m[off + 1]` and so on, joined low byte first.
fn joined(t: T) -> Option<(T, T, u8)> {
    match node(t) {
        N::Sel(m, off) => Some((m, off, 1)),
        N::Cat(hi, lo) => {
            let (m, off, n) = joined(lo)?;
            let (m2, off2, 1) = joined(hi)? else { return None };
            (m == m2 && off2 == add(off, b64(n as u64))).then_some((m, off, n + 1))
        }
        _ => None,
    }
}
impl Text {
    /// The text, and whether it needs brackets inside a larger one.
    fn go(&mut self, t: T) -> (String, bool) {
        if let Some(n) = self.names.get(&t) {
            return (n.clone(), false);
        }
        if let Some(x) = self.done.get(&t) {
            return x.clone();
        }
        let mut x = self.build(t);
        if x.0.len() > LONG {
            x = ("...".into(), false);
        }
        self.done.insert(t, x.clone());
        x
    }
    fn sub(&mut self, t: T) -> String {
        match self.go(t) {
            (x, true) => format!("({x})"),
            (x, false) => x,
        }
    }
    fn two(&mut self, a: T, op: &str, b: T) -> (String, bool) {
        (format!("{} {op} {}", self.sub(a), self.sub(b)), true)
    }
    fn build(&mut self, t: T) -> (String, bool) {
        if let Some((m, off, n @ 2..)) = joined(t) {
            return (format!("load{}({}, {})", n as u32 * 8, self.go(m).0, self.go(off).0), false);
        }
        match node(t) {
            N::Bool(b) => (b.to_string(), false),
            N::Bv(_, v) => (num(v), false),
            N::Var(..) | N::ArrVar(_) => ("?".into(), false),
            N::Add(a, b) => match (node(b), as_const(b)) {
                (N::Bv(64, _), Some(c)) if c > 1 << 63 => (format!("{} - {}", self.sub(a), num(c.wrapping_neg())), true),
                _ => self.two(a, "+", b),
            },
            N::Sub(a, b) => self.two(a, "-", b),
            N::Mul(a, b) => self.two(a, "*", b),
            N::Udiv(a, b) => self.two(a, "/", b),
            N::Urem(a, b) => self.two(a, "%", b),
            N::And(a, b) => self.two(a, "&", b),
            N::Or(a, b) => self.two(a, "|", b),
            N::Xor(a, b) => self.two(a, "^", b),
            N::Lshr(a, b) => self.two(a, ">>", b),
            // Numbered in the order in which the contract lines use them.
            N::Seq(k, i) => (format!("seq{k}[{}]", self.go(i).0), false),
            // Only `solve.rs` makes these.
            N::Elem(..) => ("?".into(), false),
            N::MulHigh(a, b) => (format!("high64({} * {})", self.sub(a), self.sub(b)), false),
            N::MulOk(a, b) => (format!("fits64({} * {})", self.sub(a), self.sub(b)), false),
            N::SmulOk(a, b) => (format!("fits64_signed({} * {})", self.sub(a), self.sub(b)), false),
            N::Eq(a, b) => self.two(a, "==", b),
            N::Ult(a, b) => self.two(a, "<", b),
            N::Not(a) => match node(a) {
                N::Eq(a, b) => self.two(a, "!=", b),
                N::Ult(a, b) => self.two(b, "<=", a),
                _ => (format!("!{}", self.sub(a)), false),
            },
            N::Conj(a, b) => self.two(a, "&&", b),
            N::Disj(a, b) => match node(a) {
                N::Not(x) if !matches!(node(x), N::Ult(..) | N::Eq(..)) => self.two(x, "=>", b),
                _ => self.two(a, "||", b),
            },
            N::Ext(h, 0, a) => (format!("low{}({})", h + 1, self.go(a).0), false),
            N::Ext(h, l, a) => (format!("bits{h}to{l}({})", self.go(a).0), false),
            N::Cat(a, b) => match (node(a), as_const(b)) {
                (N::Ext(_, 0, x), Some(0)) => (format!("{} * {}", self.sub(x), num(1 << width(b).min(63))), true),
                _ => (format!("join({}, {})", self.go(a).0, self.go(b).0), false),
            },
            N::Zx(_, a) => self.go(a),
            N::Sx(_, a) => (format!("signed({})", self.go(a).0), false),
            N::Ite(c, a, b) => (format!("if {} then {} else {}", self.go(c).0, self.sub(a), self.sub(b)), true),
            N::Store(m, i, v) => (format!("{} with [{}] = {}", self.go(m).0, self.go(i).0, self.go(v).0), true),
            N::Splice(m, lo, n, new) => {
                let (m, lo, n, new) = (self.go(m).0, self.go(lo).0, self.go(n).0, self.go(new).0);
                (format!("{m} with {n} bytes at {lo} from {new}"), true)
            }
            N::Moved(m, k) => (format!("{} from {}", self.go(m).0, self.go(k).0), true),
            N::Fill(v) => (format!("copies of {}", self.go(v).0), true),
            N::Zero => ("0".into(), false),
            N::Long(a, b) => match node(b) {
                N::Zero => self.go(a),
                _ => (format!("{} + 2^64 * {}", self.sub(a), self.sub(b)), true),
            },
            N::Plus(a, b) => self.two(a, "+", b),
            N::Times(a, b) => self.two(a, "*", b),
            N::Mod(k, 0, a) => (format!("{} % 2^{k}", self.sub(a)), true),
            N::Mod(k, c, a) => (format!("{} % (2^{k} - {})", self.sub(a), num(c)), true),
            N::Part(j, m) => (format!("part{j}({})", self.go(m).0), false),
            N::Sel(m, i) => (format!("{}[{}]", self.sub(m), self.go(i).0), false),
        }
    }
    fn fact(&mut self, f: &Formula) -> String {
        let used: Vec<String> = self.names.values().cloned().collect();
        let mut free = ["i", "j", "k", "i1", "i2", "i3", "i4", "i5"].iter().filter(|n| !used.iter().any(|u| u == *n));
        let vars: Vec<&str> = f.vars.iter().map(|_| *free.next().unwrap_or(&"x")).collect();
        for (t, n) in f.vars.iter().zip(&vars) {
            self.names.insert(*t, n.to_string());
        }
        let body = self.go(f.m).0;
        let text = vars.iter().rev().fold(body, |t, n| format!("forall {n}: {t}"));
        f.vars.iter().for_each(|t| drop(self.names.remove(t)));
        text
    }
}

fn way(e: &Entry, known: &crate::flow::Kinds, st: &State, tx: &mut Text) -> J {
    let mut value = |v: &Val, k: Know| match (v, k) {
        (_, Know::Int(0)) => "unknown".to_string(),
        (Val::Vec(b), _) if b.iter().all(|x| *x == b[0]) => format!("16 bytes {}", tx.go(b[0]).0),
        (Val::Wide(crate::model::Wide { bytes: b, .. }), Know::Int(crate::model::YMM)) if b.iter().all(|x| *x == b[0]) => format!("32 bytes {}", tx.go(b[0]).0),
        (Val::Wide(w), Know::Int(crate::model::YMM)) if w.numbers().is_some() => {
            let all = w.numbers().unwrap().map(|x| tx.go(x).0);
            format!("32-bit numbers {}", all.join(", "))
        }
        (Val::Wide(crate::model::Wide { bytes: b, .. }), k) => {
            let n = if k == Know::Int(crate::model::YMM) { 32 } else { 16 };
            format!("bytes {}", b[..n].iter().map(|x| tx.go(*x).0).collect::<Vec<_>>().join(", "))
        }
        (Val::Vec(b), _) => format!("bytes {}", b.iter().map(|x| tx.go(*x).0).collect::<Vec<_>>().join(", ")),
        (Val::Int(x), Know::Int(w)) => tx.go(ext(w.min(64) - 1, 0, *x)).0,
        (Val::Int(x), _) => tx.go(*x).0,
        (Val::Ptr(r, off), _) => match as_const(*off) {
            Some(0) => format!("&{}", e.regions[*r].name),
            _ => format!("&{} + {}", e.regions[*r].name, tx.sub(*off)),
        },
        (Val::Near(r, null, off), _) => format!("null if {}, else &{} + {}", tx.go(*null).0, e.regions[*r].name, tx.sub(*off)),
    };
    let mut regs = vec![];
    for r in LISTED {
        let k = known.regs[r as usize];
        if k != Know::Int(0) {
            let w = if let Know::Int(w) = k { w } else { 64 };
            regs.push((reg_name((r, w)), s(value(&st.regs[r as usize], k))));
        }
    }
    let stack: Vec<J> = st.stack.iter().zip(&known.stack).map(|(v, k)| s(value(v, *k))).collect();
    let mut facts: Vec<String> = vec![];
    for f in &st.facts {
        let t = tx.fact(&f.f);
        if as_bool(f.f.m) != Some(true) && !facts.contains(&t) {
            facts.push(t);
        }
    }
    let mut kv = vec![("regs", J::Obj(regs))];
    if !stack.is_empty() {
        kv.push(("pushed", J::Arr(stack)));
    }
    let changed = e.regions.iter().zip(&st.mem).zip(&e.mem).filter(|((r, m), old)| r.mutable && m != old);
    let mem: Vec<(String, J)> = changed.map(|((r, m), _)| (r.name.clone(), s(tx.go(*m).0))).collect();
    if !mem.is_empty() {
        kv.push(("mem", J::Obj(mem)));
    }
    kv.push(("facts", J::Arr(facts.into_iter().map(s).collect())));
    obj(kv)
}

/// What holds on arrival at a body line, for each way to get there.
pub fn at_line(b: &Block, flow: &Flow, line: usize) -> Result<Vec<(&'static str, J)>, Diag> {
    let Some(i) = b.body.iter().rposition(|i| i.line <= line) else {
        return Err(Diag::new("E-PARSE", line, "this line is in the header; name a line of the body"));
    };
    let e = symex::entry(b);
    let (states, labels) = symex::arrivals(b, flow, &e, i)?;
    let mut names = labels;
    for (n, t) in &e.names {
        names.insert(*t, n.clone());
    }
    for (r, m) in e.regions.iter().zip(&e.mem) {
        names.insert(*m, if r.mutable { format!("old {}", r.name) } else { r.name.clone() });
    }
    for (r, v) in e.regs.iter().enumerate() {
        if let Val::Int(v) = v {
            names.entry(*v).or_insert(format!("entry {}", reg_name((r as u8, 64))));
        }
    }
    let mut tx = Text { names, done: HashMap::new() };
    let mut ways: Vec<J> = vec![];
    for st in &states {
        let w = way(&e, &flow.at[i], st, &mut tx);
        if !ways.contains(&w) {
            ways.push(w);
        }
    }
    let more = ways.len().saturating_sub(MAX_WAYS);
    ways.truncate(MAX_WAYS);
    let text = print_kind(&b.body[i].kind);
    let mut kv = vec![("id", s(&b.name)), ("line", J::Num(b.body[i].line as u64)), ("text", s(text)), ("ways", J::Arr(ways))];
    if more > 0 {
        kv.push(("more_ways", J::Num(more as u64)));
    }
    Ok(kv)
}

fn flags_text(f: &Flags) -> String {
    let one = |n: &str, t: Option<T>| match t.and_then(as_bool) {
        Some(b) => format!("{n}={}", b as u8),
        None => format!("{n}=?"),
    };
    [one("cf", f.cf), one("zf", f.zf), one("sf", f.sf), one("of", f.of)].join(" ")
}

/// One run on the instruction model, with what each instruction changed.
pub fn trace(b: &Block, flow: &Flow, input: &Input) -> (bool, Vec<(&'static str, J)>) {
    let rs = regions(b);
    let mut steps = vec![];
    let end = interp::run_traced(b, flow, input, true, Some(&mut steps));
    let hex = |m: &[u8]| s(m.iter().map(|x| format!("{x:02x}")).collect::<String>());
    let value = |v: &V| match v {
        V::Int(n) => J::Num(*n),
        V::Vec(n) => hex(&n.to_le_bytes()),
        V::Wide(a, b) => hex(&[a.to_le_bytes(), b.to_le_bytes()].concat()),
        V::Ptr(r, 0) => s(format!("&{}", rs[*r].name)),
        V::Ptr(r, o) => s(format!("&{} + {}", rs[*r].name, num(*o))),
    };
    let show = |x: &Step| {
        let mut set: Vec<(String, J)> = x.regs.iter().map(|(r, v)| (reg_name((*r, if let V::Wide(..) = v { crate::model::YMM } else { 64 })), value(v))).collect();
        set.extend(x.flags.iter().map(|f| ("flags".to_string(), s(flags_text(f)))));
        set.extend(x.mem.iter().map(|(r, at, m)| (format!("{} byte {at}", rs[*r].name), hex(m))));
        obj(vec![("line", J::Num(x.line as u64)), ("text", s(&x.text)), ("set", J::Obj(set))])
    };
    let mut kv = vec![("id", s(&b.name))];
    let n = steps.len();
    if n <= 2 * SHOWN {
        kv.push(("steps", J::Arr(steps.iter().map(show).collect())));
    } else {
        kv.push(("steps", J::Arr(steps[..SHOWN].iter().map(show).collect())));
        kv.push(("skipped", J::Num((n - 2 * SHOWN) as u64)));
        kv.push(("last_steps", J::Arr(steps[n - SHOWN..].iter().map(show).collect())));
    }
    match end {
        Some(Ok(d)) => {
            kv.push(("result", result_json(&rs, &d.outs, &d.mem)));
            (true, kv)
        }
        Some(Err(f)) => {
            let mut at = vec![("line", J::Num(f.line as u64))];
            match &f.callee {
                Some((c, g)) => at.extend([("code", s(g.code)), ("in", s(c)), ("in_line", J::Num(g.line as u64))]),
                None => at.push(("code", s(f.code))),
            }
            if let Some((r, off, size)) = f.access {
                at.extend([("region", s(&rs[r].name)), ("offset", J::Num(off)), ("size", J::Num(size as u64))]);
            }
            kv.push(("stopped", obj(at)));
            (false, kv)
        }
        None => {
            kv.push(("unfinished", J::Bool(true)));
            (false, kv)
        }
    }
}
