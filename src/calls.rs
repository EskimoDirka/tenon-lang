//! Which blocks a block calls, and what the checker may know about them.
//!
//! TRUSTED. A caller is checked against the callee's header alone. The
//! callee's body is kept only for running and for laying out the code.
use crate::contract::resolve;
use crate::flow::{self, Flow};
use crate::syntax::*;
use crate::Diag;
use std::collections::BTreeMap;
use std::sync::Arc;

pub struct Callee {
    pub b: Block,
    /// None when the body breaks a rule, so it cannot be run.
    pub flow: Option<Flow>,
}
/// Every block that a block reaches through calls, by name.
pub type Callees = BTreeMap<String, Arc<Callee>>;

/// Names called directly, in order of first use.
pub fn called(b: &Block) -> Vec<&str> {
    let mut out = vec![];
    for i in &b.body {
        if let Kind::Call(n) = &i.kind {
            if !out.contains(&n.as_str()) {
                out.push(n);
            }
        }
    }
    out
}
/// Blocks that call `id` directly, in file order.
pub fn callers<'a>(id: &str, all: &'a [Block]) -> Vec<&'a Block> {
    all.iter().filter(|b| called(b).contains(&id)).collect()
}
fn find<'a>(n: &str, all: &'a [Block]) -> Option<&'a Block> {
    all.iter().find(|b| b.name == n)
}
fn reaches(from: &str, to: &str, all: &[Block], seen: &mut Vec<String>) -> bool {
    if from == to {
        return true;
    }
    if seen.iter().any(|s| s == from) {
        return false;
    }
    seen.push(from.into());
    find(from, all).is_some_and(|b| called(b).into_iter().any(|c| reaches(c, to, all, seen)))
}

/// Collect what `b` calls out of the file `all`.
pub fn callees(b: &Block, all: &[Block]) -> Result<Callees, Diag> {
    let mut map = Callees::new();
    for i in &b.body {
        let Kind::Call(n) = &i.kind else { continue };
        let bad = |m: String| Err(Diag::new("E-CALL", i.line, m));
        if reaches(n, &b.name, all, &mut vec![]) {
            return bad(format!("`{n}` leads back to `{}`; recursion is not allowed", b.name));
        }
        let Some(c) = find(n, all) else { return bad(format!("there is no block `{n}` in this file")) };
        if let Err(d) = resolve(c) {
            return bad(format!("the header of `{n}` is not valid: {}", d.msg));
        }
        build(c, all, &mut map, &mut vec![]);
    }
    Ok(map)
}
fn build(c: &Block, all: &[Block], map: &mut Callees, open: &mut Vec<String>) {
    if map.contains_key(&c.name) || open.contains(&c.name) {
        return;
    }
    open.push(c.name.clone());
    for d in called(c).into_iter().filter_map(|n| find(n, all)) {
        build(d, all, map, open);
    }
    open.pop();
    // `analyze` refuses a body that calls something missing from `map`.
    let flow = if resolve(c).is_ok() { flow::analyze(c, map).ok() } else { None };
    map.insert(c.name.clone(), Arc::new(Callee { b: c.clone(), flow }));
}

/// Flow analysis of one block of the file `all`.
pub fn flow_of(b: &Block, all: &[Block]) -> Result<Flow, Vec<Diag>> {
    let c = callees(b, all).map_err(|d| vec![d])?;
    flow::analyze(b, &c)
}

/// Every register that this line may change.
pub fn regs_written(k: &Kind, callees: &Callees) -> Vec<u8> {
    match k {
        Kind::Ins(x) if matches!(x.op, crate::model::Op::Mul | crate::model::Op::Div) => vec![crate::model::RAX, crate::model::RDX],
        Kind::Ins(Ins { op, dst: Opnd::Reg((r, _)), .. }) if op.writes_dst() => vec![*r],
        Kind::Vector(v) => match *v {
            // `vzeroupper` keeps the lower halves, and no block may rely on an upper one across it.
            Vector::Store(..) | Vector::Vstore(..) | Vector::Vzeroupper => vec![],
            Vector::Vload(d, _) | Vector::Vpbroadcastb(d, _) | Vector::Vlanes(_, d, ..) | Vector::Vwords(_, d, ..) | Vector::Vhalves(d, ..) | Vector::Vpmovmskb(d, _) => vec![d],
            Vector::Load(d, _) | Vector::Movq(d, _) | Vector::Punpcklqdq(d, _) | Vector::Pcmpeqb(d, _) | Vector::Pmovmskb(d, _) => vec![d],
            Vector::Four(_, d, _) | Vector::Shuffle(d, ..) | Vector::Along(d, ..) => vec![d],
        },
        Kind::Pop(r) => vec![*r],
        // `in` sets al. The place in the log moves on.
        Kind::Port { write: true, log } => vec![*log],
        Kind::Port { write: false, log } => vec![crate::model::RAX, *log],
        Kind::Rep { copy } => {
            let mut r = vec![crate::model::RCX, crate::model::RDI];
            r.extend(copy.then_some(crate::model::RSI));
            r
        }
        Kind::Call(n) => {
            let c = &callees[n].b;
            c.clobber.iter().copied().chain(c.outs.iter().map(|o| o.reg.0)).collect()
        }
        _ => vec![],
    }
}
