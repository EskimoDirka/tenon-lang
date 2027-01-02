//! Contract expressions: static checks, translation to solver terms, and an
//! independent concrete evaluator used to confirm counterexamples.
//!
//! TRUSTED: `resolve` and `Cx`.
use crate::long::*;
use crate::model::{is_log, GHOSTS, LOGS};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use std::cell::RefCell;
use std::collections::HashMap;

/// `forall vars: m`, with ranges and guards already inside `m`.
/// `idx` lists the element indexes the formula reads, for instantiation.
#[derive(Clone, Debug)]
pub struct Formula {
    pub vars: Vec<T>,
    pub m: T,
    pub idx: Vec<T>,
}
impl Formula {
    pub fn plain(m: T) -> Formula {
        Formula { vars: vec![], m, idx: vec![] }
    }
    pub fn at(&self, vals: &[T]) -> Formula {
        assert_eq!(vals.len(), self.vars.len());
        let mut memo: HashMap<T, T> = self.vars.iter().copied().zip(vals.iter().copied()).collect();
        let m = subst(self.m, &mut memo);
        Formula { vars: vec![], m, idx: self.idx.iter().map(|i| subst(*i, &mut memo)).collect() }
    }
}

pub struct Region {
    pub name: String,
    pub mutable: bool,
    pub elem: u8,
    pub len: Len,
    /// What the block writes to a port. All zeros on entry.
    pub sent: bool,
    /// No memory: only contract lines and `ghost` lines can see it.
    pub ghost: bool,
}
pub fn regions(b: &Block) -> Vec<Region> {
    b.ins
        .iter()
        .filter_map(|x| match &x.ty {
            Ty::Region { mutable, elem, len } => {
                Some(Region { name: x.name.clone(), mutable: *mutable, elem: *elem, len: len.clone(), sent: *mutable && is_log(x.reg.0), ghost: x.reg.0 >= GHOSTS })
            }
            _ => None,
        })
        .collect()
}

/// Names of the regions that stand for what goes through a port: for reading, or for writing.
pub fn logs(b: &Block, write: bool) -> Vec<&str> {
    let is = |x: &&Bind| is_log(x.reg.0) && crate::model::port_of(x.reg.0).1 == write;
    b.ins.iter().filter(is).map(|x| x.name.as_str()).collect()
}

/// The region that a `ptr` name points into, by number.
pub fn points_into(rs: &[Region], ty: &Ty) -> Option<usize> {
    match ty {
        Ty::Ptr(to) => rs.iter().position(|r| r.name == *to),
        _ => None,
    }
}
/// Is every `ptr` name among these null or the index of an element? No run can give anything else.
pub fn pointers_fit(b: &Block, rs: &[Region], vals: &[(String, u64)]) -> bool {
    let get = |n: &str| vals.iter().find(|x| x.0 == n).map(|x| x.1);
    b.ins.iter().chain(&b.outs).all(|x| {
        let (Some(k), Some(v)) = (points_into(rs, &x.ty), get(&x.name)) else { return true };
        let len = match &rs[k].len {
            Len::Num(n) => Some(*n),
            Len::Name(n) => get(n),
        };
        v == u64::MAX || len.is_some_and(|n| v < n)
    })
}

// ---- static checks ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum Sort {
    Int,
    Bool,
    /// A number made of so many 64-bit elements, as `Value::Wide` will hold.
    Wide(u64),
}
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Def,
    Live,
    Need,
    Seq,
    Give,
    Inv,
    Loose,
}
struct Rs<'a> {
    b: &'a Block,
    defs: Vec<(&'a str, Sort)>,
    regions: Vec<Region>,
    /// Sequences that this line may use, and the one that it defines.
    seqs: Vec<&'a str>,
    own: Option<&'a str>,
    place: Place,
    line: usize,
    bound: Vec<String>,
}
/// The most elements in one wide number.
const WIDEST: u64 = 32;
/// The most elements in any result of `+`, `-` and `*`: the product of two of the widest fits.
const PRODUCT: u64 = 2 * WIDEST;

impl Rs<'_> {
    fn bad<X>(&self, m: impl Into<String>) -> Result<X, Diag> {
        Err(Diag::new("E-PARSE", self.line, m))
    }
    fn want(&mut self, e: &Expr, s: Sort) -> Result<(), Diag> {
        if self.go(e, false)? != s {
            return self.not(e, s);
        }
        Ok(())
    }
    fn not<X>(&self, e: &Expr, s: Sort) -> Result<X, Diag> {
        let w = if s == Sort::Int { "a number" } else { "true or false" };
        self.bad(format!("`{}` must be {w}", print_expr(e)))
    }
    /// `top` is true where `forall` may appear.
    fn go(&mut self, e: &Expr, top: bool) -> Result<Sort, Diag> {
        use Sort::*;
        Ok(match e {
            Expr::Num(_) | Expr::Max => Int,
            Expr::Big(n) => match n.len() as u64 {
                n @ ..=WIDEST => Wide(n),
                _ => return self.bad(format!("a number of more than {WIDEST} times 64 bits")),
            },
            Expr::Reg(r) => {
                if self.place != Place::Inv {
                    return self.bad(format!("register `{}` may only be named in `inv` and `dec`", reg_name(*r)));
                }
                if r.0 == crate::model::RSP {
                    return self.bad("rsp cannot be named in a contract");
                }
                Int
            }
            Expr::Name(n) => {
                if self.bound.contains(n) {
                    return Ok(Int);
                }
                if let Some(d) = self.defs.iter().find(|d| d.0 == n) {
                    return Ok(d.1);
                }
                if let Some(d) = self.b.defs.iter().find(|d| d.0 == *n && !d.2.is_empty()) {
                    return self.bad(format!("`{n}` needs its arguments: `{n}({})`", d.2.join(", ")));
                }
                if self.b.ins.iter().any(|x| x.name == *n && x.ty.number().is_some()) {
                    return Ok(Int);
                }
                if self.regions.iter().any(|x| x.name == *n) {
                    return self.bad(format!("`{n}` is a region; read an element with `{n}[i]`"));
                }
                if self.b.outs.iter().any(|x| x.name == *n) {
                    if matches!(self.place, Place::Give | Place::Loose) {
                        return Ok(Int);
                    }
                    return self.bad(format!("`{n}` is an output; it exists only in `give`"));
                }
                return self.bad(format!("unknown name `{n}`"));
            }
            Expr::Call { args, is, .. } => {
                for a in args {
                    self.want(a, Int)?;
                }
                self.go(is, false)?
            }
            Expr::Elem { .. } if self.place == Place::Loose => {
                return self.bad("a `loose` range cannot read memory; name the value with `def` first");
            }
            Expr::Elem { old, region, ix } => {
                if let Some(own) = self.own.filter(|o| *o == region) {
                    if *old {
                        return self.bad(format!("`old {own}[..]`: a sequence never changes; drop `old`"));
                    }
                    self.want(ix, Int)?;
                    return Ok(self.element(region));
                }
                if self.seqs.contains(&region.as_str()) {
                    if *old {
                        return self.bad(format!("`old {region}[..]`: a sequence never changes; drop `old`"));
                    }
                    self.want(ix, Int)?;
                    return Ok(self.element(region));
                }
                self.region(*old, region)?;
                self.want(ix, Int)?;
                Int
            }
            Expr::Wide { .. } if self.place == Place::Loose => {
                return self.bad("a `loose` range cannot read memory; name the value with `def` first");
            }
            Expr::Wide { old, region, at, n } => {
                let size = self.region(*old, region)? as u64;
                self.want(at, Int)?;
                let bytes = n.saturating_mul(size);
                if bytes % 8 != 0 || !(2..=WIDEST).contains(&(bytes / 8)) {
                    let most = 8 * WIDEST;
                    return self.bad(format!("`{}` has {bytes} bytes; a wide number has 16 to {most}, in steps of 8", print_expr(e)));
                }
                Wide(bytes / 8)
            }
            Expr::If(c, a, b) => {
                self.want(c, Bool)?;
                match (self.go(a, false)?, self.go(b, false)?) {
                    (a, b) if a == b => a,
                    (Int, Wide(n)) | (Wide(n), Int) => Wide(n),
                    (Wide(m), Wide(n)) => Wide(m.max(n)),
                    _ => return self.bad("`then` and `else` must both be numbers, or both true or false"),
                }
            }
            Expr::Not(a) => {
                self.want(a, Bool)?;
                Bool
            }
            Expr::Implies(a, c) => {
                self.want(a, Bool)?;
                if self.go(c, top)? != Bool {
                    return self.bad("the right side of `=>` must be true or false");
                }
                Bool
            }
            Expr::Forall { some, var, lo, hi, body } => {
                if !top {
                    return self.bad("`forall` and `exists` may only start a line, or follow `=>` or `forall ..:`");
                }
                if *some && !self.bound.is_empty() {
                    return self.bad("`exists` cannot follow `forall`; nor can anything but plain terms follow `exists ..:`");
                }
                self.want(lo, Int)?;
                self.want(hi, Int)?;
                if taken(self.b, var) || self.bound.contains(var) {
                    return self.bad(format!("`{var}` is already a name"));
                }
                self.bound.push(var.clone());
                let s = self.go(body, !some)?;
                self.bound.pop();
                if s != Bool {
                    return self.bad("the body of `forall` or `exists` must be true or false");
                }
                Bool
            }
            Expr::Bin(BinOp::BitAnd, a, c) if length(self.b, a).max(length(self.b, c)) > 1 => {
                let mut n = WIDEST;
                for x in [a, c] {
                    n = n.min(match self.go(x, false)? {
                        Wide(k) => k,
                        Int => 1,
                        Bool => return self.not(x, Int),
                    });
                }
                if n > 1 { Wide(n) } else { Int }
            }
            Expr::Bin(o @ (BinOp::Div | BinOp::Rem), a, c) if length(self.b, a).max(length(self.b, c)) > 1 => {
                if self.go(a, false)? == Bool {
                    return self.not(a, Int);
                }
                let by = if *o == BinOp::Rem { divisor_of(self.b, c) } else { None };
                let Some((k, _)) = by else {
                    return self.bad(format!("`{}`: a wide number takes only `%`, by a written-out number from 2^64 on that is a power of two or just below one, such as 2^130 - 5", print_expr(e)));
                };
                match parts_for(k) as u64 {
                    1 => Int,
                    n => Wide(n),
                }
            }
            Expr::Bin(o, a, c) => {
                let (arg, res) = match o {
                    BinOp::Or | BinOp::And => (Bool, Bool),
                    BinOp::Div | BinOp::Rem | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shr => (Int, Int),
                    _ => {
                        let mut wide = false;
                        let mut len = [1; 2];
                        for (x, n) in [a, c].into_iter().zip(&mut len) {
                            // Once for each side: twice would double with every sign in a long sum.
                            match self.go(x, false)? {
                                Wide(k) => (wide, *n) = (true, k),
                                Int => {}
                                Bool => return self.not(x, Int),
                            }
                        }
                        let n = match o {
                            BinOp::Mul => len[0] + len[1],
                            BinOp::Add => len[0].max(len[1]) + 1,
                            _ => len[0].max(len[1]),
                        };
                        if wide && n > PRODUCT {
                            return self.bad(format!("a wide number of {n} elements; {PRODUCT} is the most, the product of two of {WIDEST}. `*` adds the lengths of both sides, `+` is one longer than the longer side"));
                        }
                        return Ok(match o {
                            BinOp::Add | BinOp::Sub | BinOp::Mul if wide => Wide(n),
                            BinOp::Add | BinOp::Sub | BinOp::Mul => Int,
                            _ => Bool,
                        });
                    }
                };
                self.want(a, arg)?;
                self.want(c, arg)?;
                res
            }
        })
    }
    fn element(&self, seq: &str) -> Sort {
        match self.b.seqs.iter().find(|q| q.name == *seq).map_or(1, |q| q.size) {
            1 => Sort::Int,
            n => Sort::Wide(n),
        }
    }
    /// May this line read this region? Returns the size of its elements.
    fn region(&self, old: bool, region: &str) -> Result<u8, Diag> {
        let Some(r) = self.regions.iter().find(|x| x.name == *region) else {
            return self.bad(format!("`{region}` is not a region"));
        };
        // What a device will answer is no input that a caller could promise anything about. And a log that is
        // written starts empty, so nothing but results can speak of it.
        let write = logs(self.b, true).contains(&region);
        if write || logs(self.b, false).contains(&region) {
            let seq = self.place == Place::Seq && !write;
            if old || !seq && !matches!(self.place, Place::Give | Place::Inv) {
                return self.bad(format!("`{region}` is what goes through a port; only `give` and `inv` lines can read it, without `old`, and a `seq` line what comes from the device"));
            }
        }
        if old && !r.mutable {
            return self.bad(format!("`old {region}[..]`: a read-only region cannot change; drop `old`"));
        }
        if old && self.place == Place::Live {
            return self.bad("`old` has no meaning in `live`; memory there is what it holds at each access");
        }
        if old && !matches!(self.place, Place::Give | Place::Inv) {
            return self.bad("`old` is only for `give`, `inv` and `dec`; here memory already means entry");
        }
        Ok(r.elem)
    }
}
fn taken(b: &Block, n: &str) -> bool {
    b.ins.iter().chain(&b.outs).any(|x| x.name == n) || b.defs.iter().any(|d| d.0 == n) || b.seqs.iter().any(|q| q.name == n)
}

/// Names, types and placement in every contract line.
pub fn resolve(b: &Block) -> Result<(), Diag> {
    let bad = |line, m: String| Err(Diag::new("E-PARSE", line, m));
    let mut names: Vec<&str> = vec![];
    let all = b.ins.iter().chain(&b.outs).map(|x| (&x.name, x.line));
    for (n, line) in all.chain(b.defs.iter().map(|d| (&d.0, d.1.line))).chain(b.seqs.iter().map(|q| (&q.name, q.line))) {
        if names.contains(&n.as_str()) {
            return bad(line, format!("`{n}` is defined twice"));
        }
        names.push(n);
    }
    for (what, list) in [("in", &b.ins), ("out", &b.outs)] {
        for (i, x) in list.iter().enumerate() {
            let r = reg_name((x.reg.0, 64));
            if x.reg.0 == crate::model::RSP {
                return bad(x.line, "rsp cannot be an input or output".into());
            }
            if list[..i].iter().any(|y| y.reg.0 == x.reg.0) {
                return bad(x.line, format!("{r} appears twice in `{what}` lines"));
            }
            if x.reg.0 >= GHOSTS {
                // No address says how long it can be, so the proof may take nothing for granted about that. What is the
                // length of memory too is known to be small enough that no offset into the ghost wraps.
                let real = |n: &str| b.ins.iter().any(|y| y.reg.0 < LOGS && matches!(&y.ty, Ty::Region { len: Len::Name(m), .. } if m == n));
                let fits = match &x.ty {
                    Ty::Region { elem: 8, len: Len::Num(n), .. } => *n <= crate::model::MAX_REGION / 8,
                    Ty::Region { elem: 8, len: Len::Name(n), .. } => real(n),
                    _ => false,
                };
                if what == "out" || !fits {
                    return bad(x.line, format!("a ghost is a region of u64 and only an `in`: `in {r} = NAME: &mut [u64; N]`, where N is a number or also the length of a region in memory"));
                }
            }
            if is_log(x.reg.0) {
                let (write, place) = (crate::model::port_of(x.reg.0).1, &x.ty);
                let (region, count) = (if write { "&mut [u8; N]" } else { "&[u8; N]" }, format!("out {r} = NAME: u64"));
                let fits = match what {
                    "in" => matches!(place, Ty::Region { mutable, elem: 1, .. } if *mutable == write) && b.outs.iter().any(|o| o.reg == x.reg),
                    _ => *place == Ty::Int(64) && b.ins.iter().any(|i| i.reg == x.reg),
                };
                if !fits {
                    return Err(Diag::new("E-PORT", x.line, format!("a block that uses this port has both lines: `in {r} = NAME: {region}`, the bytes with room for the most that it may pass, and `{count}`, how many it passed")));
                }
            }
            match &x.ty {
                Ty::Region { .. } if what == "out" => {
                    return Err(Diag::new("E-PTR", x.line, "a block cannot return a region; return `ptr REGION`, a pointer into one that it was given"))
                }
                Ty::Region { len, .. } => {
                    if x.reg.1 != 64 {
                        return bad(x.line, format!("a pointer needs the 64-bit register {r}"));
                    }
                    if let Len::Name(n) = len {
                        if !b.ins.iter().any(|y| y.name == *n && matches!(y.ty, Ty::Int(_))) {
                            return bad(x.line, format!("length `{n}` is not an integer `in` name"));
                        }
                    }
                }
                Ty::Ptr(to) => {
                    if x.reg.1 != 64 {
                        return bad(x.line, format!("a pointer needs the 64-bit register {r}"));
                    }
                    if !b.ins.iter().any(|y| y.name == *to && y.reg.0 < LOGS && matches!(y.ty, Ty::Region { .. })) {
                        return bad(x.line, format!("`{to}` is not a region of this block"));
                    }
                }
                Ty::Int(w) if *w != x.reg.1 => {
                    return bad(x.line, format!("u{w} needs a {w}-bit register, `{}` has {}", reg_name(x.reg), if x.reg.1 == crate::model::YMM { 256 } else { x.reg.1 as u16 }));
                }
                _ => {}
            }
        }
    }
    let mut rs = Rs { b, defs: vec![], regions: regions(b), seqs: vec![], own: None, place: Place::Def, line: 0, bound: vec![] };
    for (n, c, params) in &b.defs {
        rs.line = c.line;
        for (i, p) in params.iter().enumerate() {
            if taken(b, p) || params[..i].contains(p) {
                return bad(c.line, format!("`{p}` is already a name"));
            }
            if !names_in(&c.e, p) {
                return bad(c.line, format!("`{n}` does not use `{p}`"));
            }
        }
        rs.bound = params.clone();
        let s = rs.go(&c.e, false)?;
        rs.bound.clear();
        if params.is_empty() {
            rs.defs.push((n, s));
            continue;
        }
        let mut read = vec![];
        regions_read(&c.e, &mut read);
        if let Some(r) = rs.regions.iter().find(|r| r.mutable && read.contains(&r.name)) {
            return bad(c.line, format!("`{0}` can change, so a `def` with parameters cannot read it; hand the element over: `{n}({0}[i])`", r.name));
        }
    }
    let lines = |rs: &mut Rs, place, cs: Vec<&Clause>, s| {
        for c in cs {
            (rs.place, rs.line) = (place, c.line);
            if rs.go(&c.e, true)? != s {
                let w = if s == Sort::Int { "a number" } else { "true or false" };
                return Err(Diag::new("E-PARSE", c.line, format!("this line must be {w}")));
            }
        }
        Ok(())
    };
    for (i, l) in b.live.iter().enumerate() {
        (rs.place, rs.line) = (Place::Live, l.line);
        if !rs.regions.iter().any(|r| r.name == l.region) {
            return bad(l.line, format!("`{}` is not a region", l.region));
        }
        if rs.regions.iter().any(|r| r.ghost && r.name == l.region) {
            return bad(l.line, format!("`{}` is a ghost, and no code touches it", l.region));
        }
        if b.live[..i].iter().any(|k| k.region == l.region) {
            return bad(l.line, format!("`{}` already has a `live` line; join the two with `&&`", l.region));
        }
        if taken(b, &l.var) {
            return bad(l.line, format!("`{}` is already a name", l.var));
        }
        if let Some((n, ..)) = b.defs.iter().find(|(n, c, _)| names_in(&l.rule, n) && reads_region(b, &c.e)) {
            return bad(l.line, format!("`{n}` reads memory as it was on entry, but this line is about each moment; write the element out"));
        }
        rs.bound.push(l.var.clone());
        rs.want(&l.rule, Sort::Bool)?;
        rs.bound.pop();
    }
    lines(&mut rs, Place::Need, b.need.iter().collect(), Sort::Bool)?;
    for q in &b.seqs {
        (rs.place, rs.line) = (Place::Seq, q.line);
        if q.size > WIDEST {
            return bad(q.line, format!("the elements of `{}` have {} times 64 bits; {WIDEST} is the most", q.name, q.size));
        }
        let number = |rs: &mut Rs, e| if rs.go(e, false)? == Sort::Bool { rs.not(e, Sort::Int) } else { Ok(()) };
        number(&mut rs, &q.first)?;
        rs.want(&q.end, Sort::Int)?;
        if taken(b, &q.var) {
            return bad(q.line, format!("`{}` is already a name", q.var));
        }
        rs.bound.push(q.var.clone());
        rs.own = Some(&q.name);
        number(&mut rs, &q.step)?;
        rs.own = None;
        rs.bound.pop();
        rs.seqs.push(&q.name);
    }
    lines(&mut rs, Place::Give, b.give.iter().collect(), Sort::Bool)?;
    for (i, l) in b.loose.iter().enumerate() {
        let out = b.outs.iter().any(|o| o.name == l.name);
        let region = b.ins.iter().any(|x| x.name == l.name && matches!(x.ty, Ty::Region { mutable: true, .. }));
        if !region && !(out && l.range.is_none()) {
            return bad(l.line, format!("`{}` must be an `out` name or a `&mut` region; only a region takes a range", l.name));
        }
        if rs.regions.iter().any(|r| r.ghost && r.name == l.name) {
            return bad(l.line, format!("`{}` is a ghost, which may always differ; leave this line out", l.name));
        }
        // Two spellings of the same freedom would be two forms of one contract.
        if b.loose[..i].iter().any(|k| k.name == l.name && (k.range.is_none() || l.range.is_none() || k.range == l.range)) {
            return bad(l.line, format!("`{}` is already loose", l.name));
        }
        if let Some((lo, hi)) = &l.range {
            let c = [lo, hi].map(|e| Clause { e: e.clone(), line: l.line });
            lines(&mut rs, Place::Loose, c.iter().collect(), Sort::Int)?;
        }
    }
    for (i, (n, line)) in b.secret.iter().enumerate() {
        let Some(x) = b.ins.iter().find(|x| x.name == *n) else {
            return bad(*line, format!("`{n}` is not an `in` name"));
        };
        if x.reg.0 >= LOGS {
            return bad(*line, format!("`{n}` is no data of the code, and that cannot be secret"));
        }
        if matches!(x.ty, Ty::Ptr(_)) {
            return bad(*line, format!("`{n}` is a pointer, and an address cannot be secret"));
        }
        if b.secret[..i].iter().any(|x| x.0 == *n) {
            return bad(*line, format!("`{n}` is already secret"));
        }
    }
    for (i, (n, line)) in b.reveal.iter().enumerate() {
        let out = b.outs.iter().any(|o| o.name == *n);
        if b.ins.iter().chain(&b.outs).any(|x| x.name == *n && x.reg.0 >= LOGS) {
            return bad(*line, format!("`{n}` is no data of the code, and that is never secret"));
        }
        if !out && !b.ins.iter().any(|x| x.name == *n && matches!(x.ty, Ty::Region { mutable: true, .. })) {
            return bad(*line, format!("`{n}` must be an `out` name or a `&mut` region"));
        }
        if b.reveal[..i].iter().any(|x| x.0 == *n) {
            return bad(*line, format!("`{n}` is already revealed"));
        }
    }
    if let Some(line) = b.reveal.first().map(|x| x.1).or(b.wipe).filter(|_| b.secret.is_empty()) {
        return bad(line, "this line means nothing without a `secret` line".into());
    }
    if let (Some(line), Some(o)) = (b.wipe, b.outs.iter().find(|o| o.reg.1 != 64)) {
        return bad(line, format!("with `wipe`, `{}` must be a u64: nothing would say what the rest of its register holds", o.name));
    }
    for i in &b.body {
        if let Kind::Loop { inv, dec, .. } = &i.kind {
            lines(&mut rs, Place::Inv, inv.iter().collect(), Sort::Bool)?;
            lines(&mut rs, Place::Inv, vec![dec], Sort::Int)?;
        }
        if let Kind::Ghost(g) = &i.kind {
            match rs.regions.iter().find(|r| r.name == g.region) {
                Some(r) if r.ghost && r.mutable => {}
                Some(r) if r.ghost => return Err(Diag::new("E-WRITE", i.line, format!("`{}` is a read-only ghost; its `in` line needs `&mut`", g.region))),
                _ => return bad(i.line, format!("`{}` is not a ghost region; `ghost` lines change only what `in ghost0 = NAME: &mut [u64; N]` names", g.region)),
            }
            if let Some((v, lo, hi)) = &g.all {
                let len = match &rs.regions.iter().find(|r| r.name == g.region).unwrap().len {
                    Len::Num(n) => Expr::Num(*n),
                    Len::Name(n) => Expr::Name(n.clone()),
                };
                if *lo != Expr::Num(0) || *hi != len || g.ix.e != Expr::Name(v.clone()) {
                    return bad(i.line, format!("this form sets every element: `ghost forall {v} in 0..{}: {}[{v}] = VALUE`; use `if` to keep some as they were", print_expr(&len), g.region));
                }
                if taken(b, v) {
                    return bad(i.line, format!("`{v}` is already a name"));
                }
                rs.bound.push(v.clone());
            }
            for c in [&g.ix, &g.val] {
                (rs.place, rs.line) = (Place::Inv, c.line);
                rs.want(&c.e, Sort::Int)?;
            }
            rs.bound.clear();
        }
    }
    Ok(())
}

/// Does the line itself use this name?
fn names_in(e: &Expr, n: &str) -> bool {
    match e {
        Expr::Name(x) => x == n,
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Reg(_) => false,
        Expr::If(x, y, z) => [x, y, z].iter().any(|x| names_in(x, n)),
        Expr::Elem { ix: x, .. } | Expr::Wide { at: x, .. } | Expr::Not(x) | Expr::Call { is: x, .. } => names_in(x, n),
        Expr::Bin(_, x, y) | Expr::Implies(x, y) => names_in(x, n) || names_in(y, n),
        Expr::Forall { lo, hi, body, .. } => [lo, hi, body].iter().any(|x| names_in(x, n)),
    }
}
/// The regions that a line reads. In a `live` line, no `def` hides one.
pub fn regions_read(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Elem { region, ix, .. } | Expr::Wide { region, at: ix, .. } => {
            out.push(region.clone());
            regions_read(ix, out)
        }
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Name(_) | Expr::Reg(_) => {}
        Expr::If(x, y, z) => [x, y, z].iter().for_each(|x| regions_read(x, out)),
        Expr::Not(x) | Expr::Call { is: x, .. } => regions_read(x, out),
        Expr::Bin(_, x, y) | Expr::Implies(x, y) => [x, y].iter().for_each(|x| regions_read(x, out)),
        Expr::Forall { lo, hi, body, .. } => [lo, hi, body].iter().for_each(|x| regions_read(x, out)),
    }
}

/// Does the line read memory, directly or through a `def`?
pub fn reads_region(b: &Block, e: &Expr) -> bool {
    match e {
        Expr::Elem { .. } | Expr::Wide { .. } => true,
        Expr::If(c, a, d) => [c, a, d].iter().any(|x| reads_region(b, x)),
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Reg(_) => false,
        Expr::Name(n) => b.defs.iter().any(|d| d.0 == *n && reads_region(b, &d.1.e)),
        Expr::Not(a) | Expr::Call { is: a, .. } => reads_region(b, a),
        Expr::Bin(_, a, c) | Expr::Implies(a, c) => reads_region(b, a) || reads_region(b, c),
        Expr::Forall { lo, hi, body, .. } => [lo, hi, body].iter().any(|x| reads_region(b, x)),
    }
}

/// Registers a contract line names.
pub fn regs_in(e: &Expr, out: &mut Vec<Reg>) {
    match e {
        Expr::Reg(r) => {
            if !out.contains(r) {
                out.push(*r)
            }
        }
        Expr::Num(_) | Expr::Big(_) | Expr::Max | Expr::Name(_) => {}
        Expr::If(c, a, b) => [c, a, b].iter().for_each(|x| regs_in(x, out)),
        Expr::Elem { ix: a, .. } | Expr::Wide { at: a, .. } | Expr::Not(a) | Expr::Call { is: a, .. } => regs_in(a, out),
        Expr::Bin(_, a, b) | Expr::Implies(a, b) => {
            regs_in(a, out);
            regs_in(b, out)
        }
        Expr::Forall { lo, hi, body, .. } => [lo, hi, body].iter().for_each(|x| regs_in(x, out)),
    }
}

// ---- translation to terms ----

/// What names mean at one program point. All values are 64-bit terms.
pub struct Cx<'a> {
    pub b: &'a Block,
    pub regions: &'a [Region],
    pub names: &'a HashMap<String, T>,
    pub reg: &'a dyn Fn(Reg) -> T,
    pub now: &'a [T],
    pub entry: &'a [T],
    /// For a callee's contract: where each of its regions starts in the
    /// caller's region, in bytes, and the caller's element size. Else empty.
    pub view: &'a [View],
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub off: T,
    pub outer: u8,
    pub inner: u8,
}
impl View {
    fn plain(&self) -> bool {
        as_const(self.off) == Some(0) && self.outer == self.inner
    }
    /// The caller's index of the callee's element `i`.
    pub fn outward(&self, i: T) -> T {
        if self.plain() {
            return i;
        }
        shr(add(self.off, elem_off(i, self.inner)), self.outer.trailing_zeros() as u8)
    }
    /// The callee's index of the caller's element `i`.
    pub fn inward(&self, i: T) -> T {
        if self.plain() {
            return i;
        }
        shr(sub(elem_off(i, self.outer), self.off), self.inner.trailing_zeros() as u8)
    }
    /// The callee's other elements inside the caller's element `i`, when the callee's are smaller.
    pub fn rest(&self, i: T) -> Vec<T> {
        (1..self.outer as u64 / self.inner as u64).map(|k| add(self.inward(i), b64(k))).collect()
    }
}
#[derive(Default)]
struct St {
    guard: Vec<T>,
    bound: Vec<(String, T)>,
    vars: Vec<T>,
    idx: Vec<T>,
    defined: Vec<Formula>,
    in_def: bool,
    /// Inside the step of a sequence: its name, and the index of the element before.
    own: Option<(String, T)>,
    /// What `exists` says, and what stands for the element that it speaks of.
    some: Option<(T, T)>,
    /// Read `exists ..` as false.
    none: bool,
}
/// A contract line that has to be shown.
pub struct Claim {
    pub goal: Formula,
    /// For a line with `exists`: no element is as it says. The goal then is the line without this way out.
    pub denied: Option<Formula>,
}
/// A value in a contract line: truth or a 64-bit number, or a longer number, lowest element first.
enum Value {
    One(T),
    Wide(Vec<T>),
}
use Value::*;
impl Value {
    fn of(mut parts: Vec<T>) -> Value {
        if parts.len() == 1 { One(parts.remove(0)) } else { Wide(parts) }
    }
    fn one(self) -> T {
        match self {
            One(t) => t,
            Wide(_) => unreachable!("`resolve` lets no wide number get here"),
        }
    }
    /// At least `n` elements, with zeros at the top.
    fn limbs(self, n: usize) -> Vec<T> {
        let mut v = match self {
            One(t) => vec![t],
            Wide(v) => v,
        };
        v.resize(n.max(v.len()), b64(0));
        v
    }
    fn len(&self) -> usize {
        match self {
            One(_) => 1,
            Wide(v) => v.len(),
        }
    }
}
/// Byte offset of element `i`.
pub fn elem_off(i: T, elem: u8) -> T {
    shl(i, elem.trailing_zeros() as u8)
}
pub fn len_term(l: &Len, names: &HashMap<String, T>) -> T {
    match l {
        Len::Num(n) => b64(*n),
        Len::Name(n) => names[n],
    }
}

/// A `ptr` value as contract lines see it: null, or the index of an element.
pub fn pointer_fits(p: T, len: T) -> T {
    disj(eq(p, b64(u64::MAX)), ult(p, len))
}

impl Cx<'_> {
    /// The formula to rely on, and the conditions under which it is defined. The element of
    /// an `exists` is a new number that nothing else is known about.
    pub fn formula(&self, e: &Expr) -> (Formula, Vec<Formula>) {
        let mut s = St::default();
        let m = self.top(e, &mut s);
        (Formula { vars: s.vars, m, idx: s.idx }, s.defined)
    }
    /// The same line as something to prove.
    pub fn claim(&self, e: &Expr) -> Claim {
        let mut s = St::default();
        let m = self.top(e, &mut s);
        match s.some {
            None => Claim { goal: Formula { vars: s.vars, m, idx: s.idx }, denied: None },
            Some((x, is)) => {
                let mut without = St { none: true, ..St::default() };
                let goal = Formula::plain(self.top(e, &mut without));
                Claim { goal, denied: Some(Formula { vars: vec![x], m: not(is), idx: s.idx }) }
            }
        }
    }
    /// May element `i` be touched, by this `live` line? And when the line makes sense.
    pub fn live(&self, l: &Live, i: T) -> (Formula, Vec<Formula>) {
        let mut s = St::default();
        s.bound.push((l.var.clone(), i));
        let m = self.val(&l.rule, &mut s);
        (Formula { vars: s.vars, m, idx: s.idx }, s.defined)
    }
    pub fn int(&self, e: &Expr) -> (T, Vec<Formula>) {
        let mut s = St::default();
        let t = self.val(e, &mut s);
        (t, s.defined)
    }
    /// After `ghost forall`: the new contents of ghost `k`, and when they make sense.
    pub fn every(&self, name: &str, k: usize, new: T, val: &Expr) -> (Formula, Vec<Formula>) {
        let (mut s, x) = (St::default(), var(64));
        let range = ult(x, len_term(&self.regions[k].len, self.names));
        s.vars.push(x);
        s.idx.push(x);
        s.bound.push((name.into(), x));
        s.guard.push(range);
        let v = self.val(val, &mut s);
        let m = implies(range, eq(load(new, elem_off(x, 8), 8), v));
        (Formula { vars: s.vars, m, idx: s.idx }, s.defined)
    }
    /// The definition of a sequence, and when it makes sense. The step must do so for every
    /// index below the end and whatever the elements before may be.
    pub fn sequence(&self, q: &Seq) -> (Vec<SeqDef>, Vec<Formula>) {
        let index = seq_index();
        let mut s = St { in_def: true, ..St::default() };
        let size = q.size as usize;
        let (first, end) = (self.value(&q.first, &mut s).limbs(size), self.val(&q.end, &mut s));
        s.guard.push(ult(index, end));
        s.bound.push((q.var.clone(), index));
        s.own = Some((q.name.clone(), index));
        let step = self.value(&q.step, &mut s).limbs(size);
        let parts = first.into_iter().zip(step).enumerate();
        (parts.map(|(j, (first, step))| SeqDef { first, step, end, limb: j as u8 }).collect(), s.defined)
    }

    fn need(&self, s: &mut St, c: T) {
        let m = implies(all(&s.guard), c);
        if as_bool(m) != Some(true) {
            s.defined.push(Formula { vars: s.vars.clone(), m, idx: s.idx.clone() });
        }
    }
    fn top(&self, e: &Expr, s: &mut St) -> T {
        match e {
            Expr::Forall { some, var: name, lo, hi, body } => {
                let (lo, hi) = (self.val(lo, s), self.val(hi, s));
                let x = var(64);
                s.vars.push(x);
                s.bound.push((name.clone(), x));
                let range = conj(ule(lo, x), ult(x, hi));
                s.guard.push(range);
                let m = self.top(body, s);
                s.guard.pop();
                s.bound.pop();
                if *some {
                    // Whether the line is defined was asked for every element.
                    s.vars.pop();
                    let is = conj(range, m);
                    s.some = Some((x, is));
                    return if s.none { bool(false) } else { is };
                }
                implies(range, m)
            }
            Expr::Implies(a, c) => {
                let a = self.val(a, s);
                s.guard.push(a);
                let c = self.top(c, s);
                s.guard.pop();
                implies(a, c)
            }
            _ => self.val(e, s),
        }
    }
    fn val(&self, e: &Expr, s: &mut St) -> T {
        self.value(e, s).one()
    }
    /// Element `i` of region `k`, `size` bytes wide.
    fn elem(&self, old: bool, k: usize, i: T, s: &mut St) -> T {
        let r = &self.regions[k];
        let view = self.view.get(k);
        s.idx.push(view.map_or(i, |v| v.outward(i)));
        self.need(s, ult(i, len_term(&r.len, self.names)));
        let m = if old || s.in_def { self.entry[k] } else { self.now[k] };
        let at = elem_off(i, r.elem);
        zx(64, load(m, view.map_or(at, |v| add(v.off, at)), r.elem))
    }
    fn value(&self, e: &Expr, s: &mut St) -> Value {
        One(match e {
            Expr::Num(n) => b64(*n),
            Expr::Big(n) => return Wide(n.iter().map(|x| b64(*x)).collect()),
            Expr::Max => b64(u64::MAX),
            Expr::Reg(r) => (self.reg)(*r),
            Expr::Name(n) => {
                if let Some(x) = s.bound.iter().find(|x| x.0 == *n) {
                    return One(x.1);
                }
                match self.b.defs.iter().find(|d| d.0 == *n) {
                    Some(d) => {
                        let was = std::mem::replace(&mut s.in_def, true);
                        let t = self.value(&d.1.e, s);
                        s.in_def = was;
                        return t;
                    }
                    None => self.names[n],
                }
            }
            Expr::Elem { old, region, ix } => {
                let i = self.val(ix, s);
                if let Some((_, last)) = s.own.clone().filter(|o| o.0 == *region) {
                    self.need(s, ule(i, last));
                    let size = self.b.seqs.iter().find(|q| q.name == *region).map_or(1, |q| q.size);
                    return Value::of((0..size).map(|j| own(j as u8, i)).collect());
                }
                if let Some(q) = self.b.seqs.iter().find(|q| q.name == *region) {
                    // Whether the definition itself makes sense is checked with the contract.
                    let d = self.sequence(q).0;
                    s.idx.push(i);
                    self.need(s, ule(i, d[0].end));
                    return Value::of(seq(&d, i));
                }
                let k = self.regions.iter().position(|r| r.name == *region).unwrap();
                self.elem(*old, k, i, s)
            }
            Expr::Wide { old, region, at, n } => {
                let at = self.val(at, s);
                let k = self.regions.iter().position(|r| r.name == *region).unwrap();
                let size = self.regions[k].elem as u64;
                if as_const(at).is_none() {
                    self.need(s, ule(at, add(at, b64(*n - 1))));
                }
                let all: Vec<T> = (0..*n).map(|i| self.elem(*old, k, add(at, b64(i)), s)).collect();
                // Elements of fewer bits lie side by side in each part of the number.
                let side = |v: &[T]| v.iter().map(|x| ext(8 * size as u8 - 1, 0, *x)).reduce(|low, x| cat(x, low)).unwrap();
                return Wide(all.chunks(8 / size as usize).map(side).collect());
            }
            Expr::If(c, a, b) => {
                let c = self.val(c, s);
                let mut arm = |c, e| {
                    s.guard.push(c);
                    let v = self.value(e, s);
                    s.guard.pop();
                    v
                };
                let (a, b) = (arm(c, a), arm(not(c), b));
                match (a, b) {
                    (One(a), One(b)) if is_truth(a) => conj(implies(c, a), implies(not(c), b)),
                    (One(a), One(b)) => ite(c, a, b),
                    (a, b) => {
                        let n = a.len().max(b.len());
                        return Wide(a.limbs(n).into_iter().zip(b.limbs(n)).map(|(x, y)| ite(c, x, y)).collect());
                    }
                }
            }
            Expr::Not(a) => not(self.val(a, s)),
            Expr::Call { is, .. } => return self.value(is, s),
            Expr::Implies(..) | Expr::Forall { .. } => self.top(e, s),
            Expr::Bin(BinOp::Rem, a, c) if length(self.b, c) > 1 => {
                let (k, c) = divisor_of(self.b, c).expect("`resolve` has looked at it");
                let m = modulo(k, c, self.number(a, s));
                return Value::of((0..parts_for(k)).map(|j| part(j as u8, m)).collect());
            }
            Expr::Bin(o, a, c) => {
                let a = match self.value(a, s) {
                    One(a) if length(self.b, c) == 1 => a,
                    a => {
                        let c = self.value(c, s);
                        return self.wide(*o, a, c, s);
                    }
                };
                let guard = match o {
                    BinOp::And => Some(a),
                    BinOp::Or => Some(not(a)),
                    _ => None,
                };
                s.guard.extend(guard);
                let c = self.val(c, s);
                if guard.is_some() {
                    s.guard.pop();
                }
                match o {
                    BinOp::And => conj(a, c),
                    BinOp::Or => disj(a, c),
                    BinOp::Eq => eq(a, c),
                    BinOp::Ne => not(eq(a, c)),
                    BinOp::Lt => ult(a, c),
                    BinOp::Le => ule(a, c),
                    BinOp::Gt => ult(c, a),
                    BinOp::Ge => ule(c, a),
                    BinOp::Add => {
                        let r = add(a, c);
                        self.need(s, ule(a, r));
                        r
                    }
                    BinOp::Sub => {
                        self.need(s, ule(c, a));
                        sub(a, c)
                    }
                    BinOp::Mul => {
                        self.need(s, mul_ok(a, c));
                        mul(a, c)
                    }
                    BinOp::Div | BinOp::Rem => {
                        self.need(s, not(eq(c, b64(0))));
                        if *o == BinOp::Div { udiv(a, c) } else { urem(a, c) }
                    }
                    BinOp::BitAnd => and(a, c),
                    BinOp::BitOr => or(a, c),
                    BinOp::BitXor => xor(a, c),
                    BinOp::Shr => {
                        self.need(s, ult(c, b64(64)));
                        lshr(a, c)
                    }
                }
            }
        })
    }
    /// The number before `%`, with its sums and products as they are written, for the rules in `modulo`.
    fn number(&self, e: &Expr, s: &mut St) -> T {
        match e {
            Expr::Bin(o @ (BinOp::Add | BinOp::Mul), a, c) if length(self.b, e) > 1 => {
                let (a, c) = (self.number(a, s), self.number(c, s));
                if *o == BinOp::Add { plus(a, c) } else { times(a, c) }
            }
            Expr::Call { is, .. } => self.number(is, s),
            Expr::Name(n) if length(self.b, e) > 1 => {
                let d = self.b.defs.iter().find(|d| d.0 == *n).unwrap();
                let was = std::mem::replace(&mut s.in_def, true);
                let t = self.number(&d.1.e, s);
                s.in_def = was;
                t
            }
            _ => long(&self.value(e, s).limbs(1)),
        }
    }
    /// Everything else with a wide number on at least one side.
    fn wide(&self, o: BinOp, a: Value, c: Value, s: &mut St) -> Value {
        if o == BinOp::BitAnd {
            return Value::of(a.limbs(1).into_iter().zip(c.limbs(1)).map(|(x, y)| and(x, y)).collect());
        }
        if o == BinOp::Mul {
            return Wide(wide_mul(&a.limbs(1), &c.limbs(1)));
        }
        let n = a.len().max(c.len());
        let (a, c) = (a.limbs(n), c.limbs(n));
        One(match o {
            BinOp::Add => return Wide(wide_add(&a, &c)),
            BinOp::Sub => {
                self.need(s, not(below(&a, &c)));
                return Wide(wide_sub(&a, &c));
            }
            BinOp::Eq => all(&a.iter().zip(&c).map(|(x, y)| eq(*x, *y)).collect::<Vec<T>>()),
            BinOp::Ne => not(all(&a.iter().zip(&c).map(|(x, y)| eq(*x, *y)).collect::<Vec<T>>())),
            BinOp::Lt => below(&a, &c),
            BinOp::Gt => below(&c, &a),
            BinOp::Le => not(below(&c, &a)),
            BinOp::Ge => not(below(&a, &c)),
            _ => unreachable!("`resolve` lets no wide number get here"),
        })
    }
}
/// How many times 64 bits this number has, if the line passes `resolve`. Truth has 1, too.
pub fn length(b: &Block, e: &Expr) -> u64 {
    match e {
        _ if !b.long => 1,
        Expr::Big(n) => n.len() as u64,
        Expr::Wide { region, n, .. } => match b.ins.iter().find(|x| x.name == *region).map(|x| &x.ty) {
            Some(Ty::Region { elem, .. }) => (n.saturating_mul(*elem as u64) / 8).max(1),
            _ => 1,
        },
        Expr::Elem { region, .. } => b.seqs.iter().find(|q| q.name == *region).map_or(1, |q| q.size),
        Expr::Name(n) => b.defs.iter().find(|d| d.0 == *n).map_or(1, |d| length(b, &d.1.e)),
        Expr::Call { is, .. } => length(b, is),
        Expr::If(_, x, y) => length(b, x).max(length(b, y)),
        Expr::Bin(BinOp::Rem, _, y) => divisor_of(b, y).map_or(1, |d| parts_for(d.0) as u64),
        Expr::Bin(o @ (BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::BitAnd), x, y) => {
            let (x, y) = (length(b, x), length(b, y));
            match o {
                BinOp::BitAnd => x.min(y),
                _ if x.max(y) == 1 => 1,
                BinOp::Add => x.max(y).saturating_add(1),
                BinOp::Mul => x.saturating_add(y),
                _ => x.max(y),
            }
        }
        _ => 1,
    }
}
/// The number after `%`, if it is one that `%` takes for wide numbers.
fn divisor_of(b: &Block, e: &Expr) -> Option<(u16, u64)> {
    match e {
        Expr::Big(n) => modulus(n),
        Expr::Name(n) => b.defs.iter().find(|d| d.0 == *n).and_then(|d| divisor_of(b, &d.1.e)),
        Expr::Call { is, .. } => divisor_of(b, is),
        _ => None,
    }
}

// ---- concrete evaluation ----

/// Names, registers and bytes of one concrete state.
pub struct World<'a> {
    pub b: &'a Block,
    pub regions: &'a [Region],
    pub ints: &'a dyn Fn(&str) -> Option<u64>,
    pub reg: &'a dyn Fn(Reg) -> Option<u64>,
    pub now: &'a [Vec<u8>],
    pub entry: &'a [Vec<u8>],
    pub seqs: &'a Seqs,
}
/// Elements of sequences found so far. They depend on the input alone, so one input can share them.
#[derive(Default)]
pub struct Seqs {
    /// The first ones without a gap, and others. A long number has several places, side by side.
    known: RefCell<HashMap<String, (Vec<u64>, HashMap<u64, u64>)>>,
    /// The steps in work: the sequence, the element, and an earlier one that it needs and that is not known.
    now: RefCell<Vec<(String, u64, Option<u64>)>>,
}
/// Why a line has no value on some input.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NoValue {
    /// It overflows or reads outside a region: a fault of the contract.
    Undefined,
    /// A `forall` covers too many numbers to try. Nothing is wrong with it, but nothing was tested.
    TooLong,
}
use NoValue::*;
/// A longer `forall` is tried on its first `FIRST` numbers only. It may turn out false, never true.
const LONGEST: u64 = 1 << 20;
const FIRST: u64 = 1 << 12;

/// The first `n` groups of 8 bytes, with zeros where there are none.
fn words(v: &[u8], n: u64) -> Vec<u64> {
    let byte = |k: u64| v.get(k as usize).copied().unwrap_or(0) as u64;
    (0..n).map(|j| (0..8).fold(0, |x, k| x | byte(8 * j + k) << (8 * k))).collect()
}

impl World<'_> {
    pub fn truth(&self, e: &Expr) -> Result<bool, NoValue> {
        self.ev(e, &mut vec![], false).map(|v| v != 0)
    }
    /// May element `i` be touched, by this `live` line?
    pub fn live(&self, l: &Live, i: u64) -> Result<bool, NoValue> {
        self.ev(&l.rule, &mut vec![(l.var.clone(), i)], false).map(|v| v != 0)
    }
    pub fn int(&self, e: &Expr) -> Result<u64, NoValue> {
        self.ev(e, &mut vec![], false)
    }
    /// What this `ghost` line makes of its region, or why it has no meaning here.
    pub fn ghost(&self, g: &Ghost) -> Result<Vec<u8>, NoValue> {
        let k = self.regions.iter().position(|r| r.name == g.region).ok_or(Undefined)?;
        let mut new = self.now[k].clone();
        let n = new.len() as u64 / 8;
        let places = if g.all.is_some() { 0..n } else { 0..1 };
        for i in places {
            let mut bound: Vec<(String, u64)> = g.all.iter().map(|a| (a.0.clone(), i)).collect();
            let at = self.ev(&g.ix.e, &mut bound, false)?;
            let v = self.ev(&g.val.e, &mut bound, false)?;
            if at >= n {
                return Err(Undefined);
            }
            new[at as usize * 8..][..8].copy_from_slice(&v.to_le_bytes());
        }
        Ok(new)
    }
    /// All bytes of element `i` of a sequence.
    fn long_element(&self, q: &Seq, i: u64) -> Result<Vec<u8>, NoValue> {
        let parts = (0..q.size).map(|j| self.seq(q, i, j)).collect::<Result<Vec<u64>, _>>()?;
        Ok(parts.iter().flat_map(|x| x.to_le_bytes()).collect())
    }
    /// 64 bits, the ones from `64 * part` on, of element `i` of a sequence, worked out from the elements that it needs: a step says which one is missing, and is
    /// tried again once that one is known. The next few are worked out in order, which is what most steps need.
    fn seq(&self, q: &Seq, i: u64, part: u64) -> Result<u64, NoValue> {
        const NEXT: u64 = 1024;
        // Only elements up to the end are ever stored.
        let known = |i: u64, part: u64| {
            let at = i.checked_mul(q.size)? + part;
            self.seqs.known.borrow().get(&q.name).and_then(|(first, far)| first.get(at as usize).or(far.get(&at)).copied())
        };
        if let Some(v) = known(i, part) {
            return Ok(v);
        }
        if i > self.ev(&q.end, &mut vec![], true)? {
            return Err(Undefined);
        }
        // Inside a step. It may not use the element that it defines, or a later one.
        if let Some(x) = self.seqs.now.borrow_mut().iter_mut().find(|x| x.0 == q.name) {
            x.2 = x.2.or((i < x.1).then_some(i));
            return Err(Undefined);
        }
        let n = self.seqs.known.borrow().get(&q.name).map_or(0, |v| v.0.len()) as u64 / q.size;
        let mut todo: Vec<u64> = if i < n + NEXT { (n..=i).rev().collect() } else { vec![i] };
        let mut tries = 0;
        while let Some(&k) = todo.last() {
            if known(k, 0).is_some() {
                todo.pop();
                continue;
            }
            tries += 1;
            if tries > LONGEST / 8 {
                return Err(TooLong);
            }
            self.seqs.now.borrow_mut().push((q.name.clone(), k, None));
            let (e, mut env) = if k == 0 { (&q.first, vec![]) } else { (&q.step, vec![(q.var.clone(), k - 1)]) };
            let v = match q.size {
                1 => self.ev(e, &mut env, true).map(|v| vec![v]),
                n => self.big(e, &mut env, true).map(|v| words(&v, n)),
            };
            let (_, _, missing) = self.seqs.now.borrow_mut().pop().unwrap();
            if let Some(m) = missing {
                todo.push(m);
                continue;
            }
            let v = v?;
            let mut all = self.seqs.known.borrow_mut();
            let (first, far) = all.entry(q.name.clone()).or_default();
            if k * q.size == first.len() as u64 {
                first.extend(v);
            } else {
                far.extend((k * q.size..).zip(v));
            }
        }
        Ok(known(i, part).unwrap())
    }
    /// The bytes of `n` elements from `i` on, as they are now or on entry.
    fn bytes(&self, entry: bool, region: &str, i: u64, n: u64) -> Result<&[u8], NoValue> {
        let k = self.regions.iter().position(|r| r.name == *region).ok_or(Undefined)?;
        let m = if entry { &self.entry[k] } else { &self.now[k] };
        let size = self.regions[k].elem as u64;
        let at = i.checked_mul(size).ok_or(Undefined)?;
        let end = n.checked_mul(size).and_then(|n| at.checked_add(n)).ok_or(Undefined)?;
        m.get(usize::try_from(at).map_err(|_| Undefined)?..usize::try_from(end).map_err(|_| Undefined)?).ok_or(Undefined)
    }
    /// A number of any size as bytes, lowest first, with as many zeros at the top as come up.
    /// Written apart from `Cx`, which works on 64-bit elements, so that one can catch the other's mistakes.
    fn big(&self, e: &Expr, env: &mut Vec<(String, u64)>, in_def: bool) -> Result<Vec<u8>, NoValue> {
        if length(self.b, e) == 1 {
            return Ok(self.ev(e, env, in_def)?.to_le_bytes().to_vec());
        }
        self.both(e, env, in_def)
    }
    /// The same for what is long, or has a long number in it.
    fn both(&self, e: &Expr, env: &mut Vec<(String, u64)>, in_def: bool) -> Result<Vec<u8>, NoValue> {
        match e {
            Expr::Big(n) => Ok(n.iter().flat_map(|x| x.to_le_bytes()).collect()),
            Expr::Wide { old, region, at, n } => Ok(self.bytes(*old || in_def, region, self.ev(at, env, in_def)?, *n)?.to_vec()),
            Expr::Elem { region, ix, .. } => {
                let i = self.ev(ix, env, in_def)?;
                self.long_element(self.b.seqs.iter().find(|q| q.name == *region).ok_or(Undefined)?, i)
            }
            Expr::Name(n) => {
                let d = self.b.defs.iter().find(|d| d.0 == *n).ok_or(Undefined)?;
                self.big(&d.1.e, env, true)
            }
            Expr::Call { is, .. } => self.big(is, env, in_def),
            Expr::If(c, x, y) => self.big(if self.ev(c, env, in_def)? != 0 { x } else { y }, env, in_def),
            Expr::Bin(BinOp::BitAnd, x, y) => {
                let (x, y) = (self.big(x, env, in_def)?, self.big(y, env, in_def)?);
                Ok(x.iter().zip(&y).map(|(a, b)| a & b).collect())
            }
            // Bit by bit, as on paper, and for any number.
            Expr::Bin(BinOp::Rem, x, y) => {
                let (x, mut y) = (self.big(x, env, in_def)?, self.big(y, env, in_def)?);
                y.push(0);
                let mut rest = vec![0u8; y.len()];
                for bit in (0..8 * x.len()).rev() {
                    let mut carry = x[bit / 8] >> (bit % 8) & 1;
                    for r in &mut rest {
                        (*r, carry) = (*r << 1 | carry, *r >> 7);
                    }
                    if rest.iter().rev().ge(y.iter().rev()) {
                        let mut take = 0;
                        for (r, d) in rest.iter_mut().zip(&y) {
                            let left = *r as i32 - *d as i32 - take;
                            (*r, take) = (left as u8, (left < 0) as i32);
                        }
                    }
                }
                Ok(rest)
            }
            Expr::Bin(BinOp::Mul, x, y) => {
                let (x, y) = (self.big(x, env, in_def)?, self.big(y, env, in_def)?);
                let mut out = vec![0u8; x.len() + y.len()];
                for (i, a) in x.iter().enumerate() {
                    let mut rest = 0u32;
                    for (k, o) in out[i..].iter_mut().enumerate() {
                        rest += *o as u32 + *a as u32 * y.get(k).copied().unwrap_or(0) as u32;
                        *o = rest as u8;
                        rest >>= 8;
                    }
                }
                Ok(out)
            }
            Expr::Bin(o, x, y) => {
                let (x, y) = (self.big(x, env, in_def)?, self.big(y, env, in_def)?);
                let sign = if *o == BinOp::Sub { -1 } else { 1 };
                let mut rest = 0i32;
                let mut out = vec![];
                for i in 0..=x.len().max(y.len()) {
                    let at = |v: &[u8]| v.get(i).copied().unwrap_or(0) as i32;
                    rest += at(&x) + sign * at(&y);
                    out.push(rest.rem_euclid(256) as u8);
                    rest = rest.div_euclid(256);
                }
                // Below zero.
                if rest != 0 {
                    return Err(Undefined);
                }
                Ok(out)
            }
            _ => unreachable!("not a wide number"),
        }
    }
    fn ev(&self, e: &Expr, env: &mut Vec<(String, u64)>, in_def: bool) -> Result<u64, NoValue> {
        Ok(match e {
            Expr::Num(n) => *n,
            Expr::Big(_) => unreachable!("`resolve` lets no wide number get here"),
            Expr::Max => u64::MAX,
            Expr::Reg(r) => (self.reg)(*r).ok_or(Undefined)?,
            Expr::Name(n) => {
                if let Some(x) = env.iter().find(|x| x.0 == *n) {
                    x.1
                } else if let Some(d) = self.b.defs.iter().find(|d| d.0 == *n) {
                    self.ev(&d.1.e, env, true)?
                } else {
                    (self.ints)(n).ok_or(Undefined)?
                }
            }
            Expr::Elem { old, region, ix } => {
                let i = self.ev(ix, env, in_def)?;
                if let Some(q) = self.b.seqs.iter().find(|q| q.name == *region) {
                    return self.seq(q, i, 0);
                }
                self.bytes(*old || in_def, region, i, 1)?.iter().rev().fold(0, |v, b| v << 8 | *b as u64)
            }
            Expr::Not(a) => (self.ev(a, env, in_def)? == 0) as u64,
            Expr::Call { is, .. } => self.ev(is, env, in_def)?,
            Expr::Implies(a, c) => {
                if self.ev(a, env, in_def)? == 0 {
                    1
                } else {
                    self.ev(c, env, in_def)?
                }
            }
            Expr::Forall { some, var, lo, hi, body } => {
                let (lo, hi) = (self.ev(lo, env, in_def)?, self.ev(hi, env, in_def)?);
                let long = hi.saturating_sub(lo) > LONGEST;
                for i in lo..if long { lo + FIRST } else { hi } {
                    env.push((var.clone(), i));
                    let r = self.ev(body, env, in_def);
                    env.pop();
                    // One element settles it: a false one for `forall`, a true one for `exists`.
                    if (r? != 0) == *some {
                        return Ok(*some as u64);
                    }
                }
                if long {
                    return Err(TooLong);
                }
                !*some as u64
            }
            Expr::If(c, x, y) => self.ev(if self.ev(c, env, in_def)? != 0 { x } else { y }, env, in_def)?,
            Expr::Wide { .. } => unreachable!("`resolve` lets no wide number get here"),
            // The lowest 64 bits of a long number.
            Expr::Bin(BinOp::BitAnd | BinOp::Rem, a, c) if length(self.b, a).max(length(self.b, c)) > 1 => words(&self.both(e, env, in_def)?, 1)[0],
            Expr::Bin(o, a, c) if o.compares() && length(self.b, a).max(length(self.b, c)) > 1 => {
                let (mut x, mut y) = (self.big(a, env, in_def)?, self.big(c, env, in_def)?);
                let n = x.len().max(y.len());
                for v in [&mut x, &mut y] {
                    v.resize(n, 0);
                    v.reverse();
                }
                let holds = match o {
                    BinOp::Eq => x == y,
                    BinOp::Ne => x != y,
                    BinOp::Lt => x < y,
                    BinOp::Le => x <= y,
                    BinOp::Gt => x > y,
                    BinOp::Ge => x >= y,
                    _ => unreachable!("`resolve` lets no wide number get here"),
                };
                holds as u64
            }
            Expr::Bin(o, a, c) => {
                let a = self.ev(a, env, in_def)?;
                match (o, a != 0) {
                    (BinOp::And, false) => return Ok(0),
                    (BinOp::Or, true) => return Ok(1),
                    _ => {}
                }
                let c = self.ev(c, env, in_def)?;
                match o {
                    BinOp::And | BinOp::Or => c,
                    BinOp::Eq => (a == c) as u64,
                    BinOp::Ne => (a != c) as u64,
                    BinOp::Lt => (a < c) as u64,
                    BinOp::Le => (a <= c) as u64,
                    BinOp::Gt => (a > c) as u64,
                    BinOp::Ge => (a >= c) as u64,
                    BinOp::Add => a.checked_add(c).ok_or(Undefined)?,
                    BinOp::Sub => a.checked_sub(c).ok_or(Undefined)?,
                    BinOp::Mul => a.checked_mul(c).ok_or(Undefined)?,
                    BinOp::Div => a.checked_div(c).ok_or(Undefined)?,
                    BinOp::Rem => a.checked_rem(c).ok_or(Undefined)?,
                    BinOp::BitAnd => a & c,
                    BinOp::BitOr => a | c,
                    BinOp::BitXor => a ^ c,
                    BinOp::Shr => u32::try_from(c).ok().and_then(|c| a.checked_shr(c)).ok_or(Undefined)?,
                }
            }
        })
    }
}

/// One result of a block: outputs and final memory.
pub struct Outcome<'a> {
    pub outs: &'a [(String, u64)],
    pub mem: &'a [Vec<u8>],
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Diff {
    Same,
    /// Different only where both results are `loose`.
    Loose,
    Fixed,
}

/// Compare two results of the same input.
pub fn compare(b: &Block, rs: &[Region], ints: &[(String, u64)], entry: &[Vec<u8>], x: &Outcome, y: &Outcome) -> Diff {
    let mut d = Diff::Same;
    let free = |name: &str, at: Option<usize>, o: &Outcome| {
        let get = |n: &str| ints.iter().chain(o.outs).find(|v| v.0 == n).map(|v| v.1);
        let w = World { b, regions: rs, ints: &get, reg: &|_| None, now: o.mem, entry, seqs: &Seqs::default() };
        b.loose.iter().filter(|l| l.name == name).any(|l| match (&l.range, at) {
            (None, _) => true,
            (Some((lo, hi)), Some(i)) => match (w.int(lo), w.int(hi)) {
                (Ok(lo), Ok(hi)) => lo <= i as u64 && (i as u64) < hi,
                _ => false,
            },
            _ => false,
        })
    };
    let mut note = |name: &str, at| {
        let l = free(name, at, x) && free(name, at, y);
        d = if l && d != Diff::Fixed { Diff::Loose } else { Diff::Fixed };
    };
    for (p, q) in x.outs.iter().zip(y.outs) {
        if p != q {
            note(&p.0, None);
        }
    }
    for (k, r) in rs.iter().enumerate().filter(|x| !x.1.ghost) {
        let n = r.elem as usize;
        for (i, (p, q)) in x.mem[k].chunks(n).zip(y.mem[k].chunks(n)).enumerate() {
            if p != q {
                note(&r.name, Some(i));
            }
        }
    }
    d
}
