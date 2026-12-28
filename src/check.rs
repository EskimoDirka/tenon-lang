//! Decides each block's level and builds the report.
use crate::contract::*;
use crate::flow::{self, Flow};
use crate::interp::{self, Fail, Input, V};
use crate::json::{obj, s, J};
use crate::model::Cond;
use crate::solve::{Solver, Verdict};
use crate::symex::{self, Entry, Fact, Ob};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub const TRUSTED_PARTS: [&str; 7] = [
    "instruction-model",
    "encoder",
    "checker",
    "solver",
    "caller-regions-valid",
    "no-concurrent-writes",
    "stack-available",
];

#[derive(Clone, Debug)]
pub struct Problem {
    pub d: Diag,
    /// Extra report fields: region, example and so on.
    pub more: Vec<(String, J)>,
    pub repairs: Vec<Vec<(usize, String, String)>>,
}
impl From<Diag> for Problem {
    fn from(d: Diag) -> Problem {
        Problem { d, more: vec![], repairs: vec![] }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    None,
    Safe,
    Proven,
}
#[derive(Clone, Debug)]
pub struct Report {
    pub id: String,
    pub rev: String,
    pub crev: String,
    pub level: Level,
    /// strong, weak, vacuous, undefined, unknown, or null if not reached
    pub contract: Option<&'static str>,
    pub problems: Vec<Problem>,
}

fn hash(t: &str) -> String {
    Sha256::digest(t.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

pub fn check_block(b: &Block, sv: &mut Solver) -> Report {
    let mut r = verdict(b, sv);
    if !r.problems.is_empty() {
        let fixes = repairs(b, &r, sv);
        if let Some(p) = r.problems.iter_mut().find(|p| p.d.code.starts_with("E-")) {
            p.repairs = fixes;
        }
    }
    r
}

fn verdict(b: &Block, sv: &mut Solver) -> Report {
    let mut r = Report {
        id: b.name.clone(),
        rev: hash(&print_block(b)),
        crev: hash(&print_header(b)),
        level: Level::None,
        contract: None,
        problems: vec![],
    };
    if let Err(d) = resolve(b) {
        r.problems.push(d.into());
        return r;
    }
    let e = symex::entry(b);
    let small = interp::small_inputs(b);
    let (contract, found) = contract_checks(b, &e, &small, sv);
    r.contract = Some(contract);
    r.problems = found;
    let flow = match flow::analyze(b) {
        Ok(f) => f,
        Err(ds) => {
            r.problems.splice(0..0, ds.into_iter().map(Problem::from));
            return r;
        }
    };
    let obs = match symex::run(b, &flow, &e) {
        Ok(o) => o,
        Err(d) => {
            r.problems.insert(0, d.into());
            return r;
        }
    };
    let mut body = vec![];
    for l0 in [true, false] {
        for o in obs.iter().filter(|o| o.l0 == l0) {
            if body.iter().any(|p: &Problem| p.d.line == o.d.line && p.d.code == o.d.code) {
                continue;
            }
            if let Some(p) = discharge(b, &flow, &e, &small, o, sv) {
                body.push(p);
            }
        }
        // An L2 claim means nothing about code that is not safe.
        if !body.is_empty() {
            break;
        }
        // Vacuous `need` lines would make every claim true.
        if contract == "vacuous" || (contract == "unknown" && l0 && r.problems.iter().any(|p| p.d.code == "E-UNKNOWN")) {
            break;
        }
        r.level = if l0 { Level::Safe } else { Level::Proven };
    }
    if r.level == Level::Proven && contract != "strong" {
        r.level = Level::Safe;
    }
    // Cross-check: an accepted block must not misbehave when simply run.
    if r.level != Level::None {
        for i in &small {
            let bad = match interp::run(b, &flow, i) {
                Some(Ok(_)) => continue,
                Some(Err(f)) if r.level == Level::Safe && !["E-BOUNDS", "E-CLOBBER"].contains(&f.code) => continue,
                Some(Err(f)) => format!("{} at line {}", f.code, f.line),
                None if r.level == Level::Safe => continue,
                None => "no `ret` reached".into(),
            };
            r.level = Level::None;
            let m = format!("the solver accepted this block but running it on {:?} gave {bad}; this is a Tenon bug", i.ints);
            body.push(Diag::new("E-INTERNAL", b.line, m).into());
            break;
        }
    }
    r.problems.splice(0..0, body);
    r
}

fn int_names(b: &Block) -> Vec<&str> {
    b.ins.iter().filter(|x| matches!(x.ty, Ty::Int(_))).map(|x| x.name.as_str()).collect()
}
fn nums(kv: impl IntoIterator<Item = (String, u64)>) -> J {
    J::Obj(kv.into_iter().map(|(k, v)| (k, J::Num(v))).collect())
}
fn hex(b: &[u8]) -> J {
    s(b.iter().map(|x| format!("{x:02x}")).collect::<String>())
}
fn mem_json(rs: &[Region], mem: &[Vec<u8>]) -> J {
    J::Obj(rs.iter().zip(mem).map(|(r, m)| (r.name.clone(), hex(m))).collect())
}

fn discharge(b: &Block, flow: &Flow, e: &Entry, small: &[Input], o: &Ob, sv: &mut Solver) -> Option<Problem> {
    let ints = int_names(b);
    let mut show: Vec<T> = ints.iter().map(|n| e.names[*n]).collect();
    show.extend(o.show.iter().map(|x| x.1));
    if let Some(a) = &o.access {
        show.extend([a.off, e.bytes[a.region]]);
    }
    let vals = match sv.prove(&o.facts, o.l0, &o.goal, &o.cands, &show) {
        Verdict::Proved => return None,
        Verdict::Refuted(v) => Some(v),
        Verdict::Unknown(why) => {
            // Running it may still show that the claim is false.
            if real_run(b, flow, small, None, &o.d).is_none() {
                let m = format!("could not decide {} ({}): {why}", o.d.code, o.d.msg);
                return Some(Diag::new("E-UNKNOWN", o.d.line, m).into());
            }
            None
        }
    };
    let mut p = Problem::from(o.d.clone());
    let model: Option<Vec<(String, u64)>> =
        vals.as_ref().map(|v| ints.iter().zip(v).map(|(n, v)| (n.to_string(), *v)).collect());
    let mut put = |k: &str, v: J| p.more.push((k.into(), v));
    let region = |k: usize| s(e.regions[k].name.clone());
    if let Some((i, f)) = real_run(b, flow, small, model.as_deref(), &o.d) {
        if let Some((k, off, size)) = f.access {
            put("region", region(k));
            put("offset", J::Num(off));
            put("size", J::Num(size as u64));
            put("bytes", J::Num(i.mem[k].len() as u64));
        }
        let at: Vec<(String, u64)> = o
            .show
            .iter()
            .filter_map(|x| match (reg(&x.0)?, f.regs[reg(&x.0)?.0 as usize]) {
                ((_, w), V::Int(v)) => Some((x.0.clone(), v & mask(w))),
                _ => None,
            })
            .collect();
        let mut ex = vec![("kind", s("run")), ("in", nums(i.ints.clone()))];
        if i.mem.iter().all(|m| m.len() <= 64) && ["E-INV", "E-GIVE", "E-DEC"].contains(&o.d.code) {
            ex.push(("mem", mem_json(&e.regions, &i.mem)));
        }
        ex.push(("at", nums(at)));
        put("example", obj(ex));
    } else if let Some(v) = vals {
        let rest = &v[ints.len()..];
        if let Some(a) = &o.access {
            let n = o.show.len();
            put("region", region(a.region));
            put("offset", J::Num(rest[n]));
            put("size", J::Num(a.size as u64));
            put("bytes", J::Num(rest[n + 1]));
        }
        let at = nums(o.show.iter().map(|x| x.0.clone()).zip(rest.iter().copied()));
        put("example", obj(vec![("kind", s("step")), ("in", nums(model.unwrap())), ("at", at)]));
    }
    Some(p)
}

/// The smallest input whose run breaks this very rule on this very line.
fn real_run(b: &Block, flow: &Flow, small: &[Input], model: Option<&[(String, u64)]>, d: &Diag) -> Option<(Input, Fail)> {
    let hit = |i: &Input| match interp::run(b, flow, i) {
        Some(Err(f)) if f.code == d.code && f.line == d.line => Some((i.clone(), *f)),
        _ => None,
    };
    small.iter().find_map(hit).or_else(|| {
        let rs = regions(b);
        let mem = interp::fill(&rs, model?, &mut interp::Rng(2), 0)?;
        let i = Input { ints: model?.to_vec(), mem };
        if !interp::cheap(&i) {
            return None;
        }
        interp::allowed(b, &rs, &i).and_then(|_| hit(&i))
    })
}

// ---- contract checks, SPEC section 7 ----

fn contract_checks(b: &Block, e: &Entry, small: &[Input], sv: &mut Solver) -> (&'static str, Vec<Problem>) {
    let first = b.need.first().map_or(b.line, |c| c.line);
    // 2. Defined, for `need`. First, so the next check reads them as written.
    let mut undefined = vec![];
    let mut unknown = vec![];
    let ints = int_names(b);
    let show: Vec<T> = ints.iter().map(|n| e.names[*n]).collect();
    let mut defined = |obs: &[Ob], sv: &mut Solver| {
        for o in obs {
            if undefined.iter().chain(&unknown).any(|p: &Problem| p.d.line == o.d.line) {
                continue;
            }
            match sv.prove(&o.facts, false, &o.goal, &[], &show) {
                Verdict::Proved => {}
                Verdict::Refuted(v) => {
                    let mut p = Problem::from(o.d.clone());
                    let at = nums(ints.iter().map(|n| n.to_string()).zip(v));
                    p.more.push(("example".into(), obj(vec![("kind", s("step")), ("in", at)])));
                    undefined.push(p)
                }
                Verdict::Unknown(why) => unknown.push(Diag::new("E-UNKNOWN", o.d.line, why).into()),
            }
        }
    };
    defined(&e.defined, sv);

    // 1. Possible.
    let quantified = e.facts.iter().any(|f| !f.f.vars.is_empty());
    match sv.prove(&e.facts, false, &Formula::plain(bool(false)), &[], &[]) {
        Verdict::Proved => {
            let d = Diag::new("C-VACUOUS", first, "no input satisfies every `need` line");
            return ("vacuous", vec![d.into()]);
        }
        Verdict::Refuted(_) if !quantified || !small.is_empty() => {}
        _ => {
            let d = Diag::new("E-UNKNOWN", first, "could not find an input that satisfies every `need` line");
            return ("unknown", vec![d.into()]);
        }
    }

    // Two results, A and B, for one input.
    let world = || {
        let mut names = e.names.clone();
        for o in &b.outs {
            names.insert(o.name.clone(), zx(64, var(o.reg.1)));
        }
        let now: Vec<T> = e.regions.iter().zip(&e.mem).map(|(r, m)| if r.mutable { arr_var() } else { *m }).collect();
        (names, now)
    };
    let (na, ma) = world();
    let (nb, mb) = world();
    let mut facts = e.facts.clone();
    let mut later = vec![];
    for (names, now, first) in [(&na, &ma, true), (&nb, &mb, false)] {
        for c in &b.give {
            let cx = Cx { b, regions: &e.regions, names, reg: &|_| unreachable!(), now, entry: &e.mem };
            let (f, def) = cx.formula(&c.e);
            // Each line may rely on the ones above it.
            if first {
                later.extend(def.into_iter().map(|g| symex::undefined(c, g, &facts)));
            }
            facts.push(Fact::new(f));
        }
    }
    defined(&later, sv);
    if !undefined.is_empty() {
        return ("undefined", undefined);
    }
    if !unknown.is_empty() {
        return ("unknown", unknown);
    }

    // 3. Strong.
    let mut goals = vec![];
    for o in &b.outs {
        goals.push((o.name.clone(), Formula::plain(eq(na[&o.name], nb[&o.name]))));
    }
    for (k, r) in e.regions.iter().enumerate().filter(|(_, r)| r.mutable) {
        let i = var(64);
        let at = |m: T| load(m, elem_off(i, r.elem), r.elem);
        let m = implies(ult(i, len_term(&r.len, &e.names)), eq(at(ma[k]), at(mb[k])));
        goals.push((r.name.clone(), Formula { vars: vec![i], m, idx: vec![i] }));
    }
    let outs: Vec<T> = b.outs.iter().flat_map(|o| [na[&o.name], nb[&o.name]]).collect();
    for (name, g) in goals {
        let why = match sv.prove(&facts, false, &g, &outs, &[]) {
            Verdict::Proved => continue,
            Verdict::Unknown(why) => {
                let m = format!("could not decide whether the contract fixes `{name}`: {why}");
                return ("unknown", vec![Diag::new("E-UNKNOWN", b.give[0].line, m).into()]);
            }
            Verdict::Refuted(_) => format!("the contract allows two different results for `{name}` from the same input"),
        };
        return match two_results(b, e, &facts, &g, &outs, [(&na, &ma), (&nb, &mb)], sv) {
            Some(ex) => {
                let mut p = Problem::from(Diag::new("C-WEAK", b.give[0].line, why));
                p.more.push(("example".into(), ex));
                ("weak", vec![p])
            }
            None => {
                let m = format!("could not prove that the contract allows only one result for `{name}`, nor find two");
                ("unknown", vec![Diag::new("C-WEAK", b.give[0].line, m).into()])
            }
        };
    }
    ("strong", vec![])
}

type Side<'a> = (&'a HashMap<String, T>, &'a Vec<T>);

/// Look for a small pair of results, then confirm both by evaluation.
fn two_results(b: &Block, e: &Entry, facts: &[Fact], g: &Formula, outs: &[T], ab: [Side; 2], sv: &mut Solver) -> Option<J> {
    const MAX: u64 = 3;
    let ints = int_names(b);
    let mut facts = facts.to_vec();
    facts.extend(ints.iter().map(|n| Fact::new(Formula::plain(ule(e.names[*n], b64(MAX))))));
    let mut at: Vec<T> = (0..=MAX + 1).map(b64).collect();
    at.extend(outs);
    // Ask for every value and byte that the two results consist of.
    let bytes = |r: &Region| match r.len {
        Len::Num(n) if n > 16 => None,
        Len::Num(n) => Some(n * r.elem as u64),
        _ => Some(MAX * r.elem as u64),
    };
    let sizes: Vec<u64> = e.regions.iter().map(bytes).collect::<Option<_>>()?;
    let mut show: Vec<T> = ints.iter().map(|n| e.names[*n]).collect();
    for m in [&e.mem, ab[0].1, ab[1].1] {
        for (a, n) in m.iter().zip(&sizes) {
            show.extend((0..*n).map(|i| sel(*a, b64(i))));
        }
    }
    show.extend(ab.iter().flat_map(|w| b.outs.iter().map(|o| w.0[&o.name])));
    let Verdict::Refuted(v) = sv.prove(&facts, false, g, &at, &show) else { return None };
    let mut v = v.into_iter();
    let input: Vec<(String, u64)> = ints.iter().map(|n| (n.to_string(), v.next().unwrap())).collect();
    let mut mem = || -> Vec<Vec<u8>> {
        let one = |(r, n): (&Region, &u64)| {
            let mut m: Vec<u8> = (0..*n).map(|_| v.next().unwrap() as u8).collect();
            if let Len::Name(l) = &r.len {
                m.truncate((input.iter().find(|x| x.0 == *l).unwrap().1 * r.elem as u64) as usize);
            }
            m
        };
        e.regions.iter().zip(&sizes).map(one).collect()
    };
    let (entry, a, c) = (mem(), mem(), mem());
    let mut results = vec![];
    for now in [a, c] {
        let outs: Vec<(String, u64)> = b.outs.iter().map(|o| (o.name.clone(), v.next().unwrap())).collect();
        let get = |n: &str| input.iter().chain(&outs).find(|x| x.0 == n).map(|x| x.1);
        let w = World { b, regions: &e.regions, ints: &get, reg: &|_| None, now: &now, entry: &entry };
        if !b.give.iter().all(|c| w.truth(&c.e) == Some(true)) {
            return None;
        }
        let kv = e.regions.iter().zip(&now).filter(|x| x.0.mutable).map(|(r, m)| (r.name.clone(), hex(m)));
        let j: Vec<(String, J)> = outs.iter().map(|(n, v)| (n.clone(), J::Num(*v))).chain(kv).collect();
        results.push(J::Obj(j));
    }
    let i = Input { ints: input, mem: entry };
    interp::allowed(b, &e.regions, &i)?;
    if results[0] == results[1] {
        return None;
    }
    let both = J::Arr(results);
    Some(obj(vec![("in", nums(i.ints)), ("mem", mem_json(&e.regions, &i.mem)), ("results", both)]))
}

// ---- repairs ----

type Edit = (usize, String, String);

/// Single small body changes: another jump condition, or `<` for `<=` in an `inv`.
fn edits(b: &Block) -> Vec<(Edit, Block)> {
    let mut out = vec![];
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Jcc(c, l) => {
                for d in [Cond::B, Cond::Be, Cond::E].into_iter().filter(|d| d != c) {
                    let mut n = b.clone();
                    n.body[i].kind = Kind::Jcc(d, l.clone());
                    out.push(((it.line, print_kind(&it.kind), print_kind(&n.body[i].kind)), n));
                }
            }
            Kind::Loop { inv, .. } => {
                for (k, c) in inv.iter().enumerate() {
                    let mut e = c.e.clone();
                    match &mut e {
                        Expr::Bin(o @ BinOp::Le, ..) => *o = BinOp::Lt,
                        Expr::Bin(o @ BinOp::Lt, ..) => *o = BinOp::Le,
                        _ => continue,
                    }
                    let mut n = b.clone();
                    let edit = (c.line, format!("inv {}", print_expr(&c.e)), format!("inv {}", print_expr(&e)));
                    if let Kind::Loop { inv, .. } = &mut n.body[i].kind {
                        inv[k].e = e;
                    }
                    out.push((edit, n));
                }
            }
            _ => {}
        }
    }
    out
}

/// One or two edits after which the whole block passes. Headers are never touched.
fn repairs(b: &Block, r: &Report, sv: &mut Solver) -> Vec<Vec<Edit>> {
    const TRIES: usize = 6;
    let body_codes = ["E-BOUNDS", "E-INV", "E-DEC", "E-GIVE"];
    if r.contract != Some("strong") || !r.problems.iter().all(|p| body_codes.contains(&p.d.code)) {
        return vec![];
    }
    let small = interp::small_inputs(b);
    let mut tries = 0;
    let mut good = |b: &Block| {
        let Ok(f) = flow::analyze(b) else { return false };
        if tries >= TRIES || !small.iter().all(|i| matches!(interp::run(b, &f, i), Some(Ok(_)))) {
            return false;
        }
        tries += 1;
        verdict(b, sv).problems.is_empty()
    };
    let ones = edits(b);
    let mut fixes: Vec<Vec<Edit>> = ones.iter().filter(|(_, n)| good(n)).map(|(e, _)| vec![e.clone()]).collect();
    if fixes.is_empty() {
        for (e1, n) in &ones {
            for (e2, m) in edits(n).into_iter().filter(|(e2, _)| e2.0 > e1.0) {
                if fixes.is_empty() && good(&m) {
                    fixes.push(vec![e1.clone(), e2]);
                }
            }
        }
    }
    fixes
}

// ---- whole files ----

pub struct Checked {
    pub ok: bool,
    pub json: J,
    pub blocks: Vec<Block>,
    pub reports: Vec<Report>,
}

pub fn check_source(src: &str, sv: &mut Solver) -> Checked {
    let text = |line: usize| s(src.lines().nth(line.wrapping_sub(1)).unwrap_or("").trim());
    let diag = |p: &Problem| {
        let mut kv = vec![
            ("code".to_string(), s(p.d.code)),
            ("line".into(), J::Num(p.d.line as u64)),
            ("text".into(), text(p.d.line)),
            ("message".into(), s(p.d.msg.clone())),
        ];
        kv.extend(p.more.clone());
        if !p.repairs.is_empty() {
            let edit = |(l, a, b): &Edit| {
                obj(vec![("line", J::Num(*l as u64)), ("from", s(a.clone())), ("to", s(b.clone()))])
            };
            let fix = |es: &Vec<Edit>| obj(vec![("edits", J::Arr(es.iter().map(edit).collect())), ("checked", J::Bool(true))]);
            kv.push(("repairs".into(), J::Arr(p.repairs.iter().map(fix).collect())));
        }
        J::Obj(kv)
    };
    let mut errors = vec![];
    let mut canonical = None;
    let blocks = match parse(src) {
        Ok(b) => {
            let want = print(&b);
            if want != src {
                let at = want.lines().zip(src.lines()).position(|(a, b)| a != b);
                let at = at.unwrap_or(want.lines().count().min(src.lines().count()).saturating_sub(1)) + 1;
                errors.push(Problem::from(Diag::new("E-CANON", at, "not the canonical text; use the text in `canonical`")));
                canonical = Some(want);
            }
            b
        }
        Err(d) => {
            errors.push(d.into());
            vec![]
        }
    };
    let reports: Vec<Report> = blocks.iter().map(|b| check_block(b, sv)).collect();
    let ok = errors.is_empty() && reports.iter().all(|r| r.problems.is_empty() && r.level == Level::Proven);
    let block = |r: &Report| {
        obj(vec![
            ("id", s(r.id.clone())),
            ("rev", s(r.rev.clone())),
            ("crev", s(r.crev.clone())),
            (
                "level",
                match r.level {
                    Level::None => J::Null,
                    Level::Safe => s("L0"),
                    Level::Proven => s("L2"),
                },
            ),
            ("contract", r.contract.map_or(J::Null, s)),
            ("errors", J::Arr(r.problems.iter().map(diag).collect())),
        ])
    };
    let mut kv = vec![("v", J::Num(1)), ("ok", J::Bool(ok))];
    if !errors.is_empty() {
        kv.push(("errors", J::Arr(errors.iter().map(diag).collect())));
    }
    if let Some(c) = canonical {
        kv.push(("canonical", s(c)));
    }
    kv.push(("blocks", J::Arr(reports.iter().map(block).collect())));
    kv.push(("trusted", J::Arr(vec![])));
    kv.push(("assumed", J::Arr(TRUSTED_PARTS.iter().map(|x| s(*x)).collect())));
    let json = obj(kv);
    Checked { ok, json, blocks, reports }
}
