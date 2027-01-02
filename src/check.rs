//! Decides each block's level and builds the report.
use crate::calls::{called, flow_of};
use crate::contract::*;
use crate::flow::Flow;
use crate::interp::{self, Fail, Input, V};
use crate::json::{obj, s, J};
use crate::log::State;
use crate::mutate::{self, Score};
use crate::solve::{Solver, Verdict, MEND, RLIMIT};
use crate::symex::{self, Entry, Fact, Ob};
use crate::syntax::*;
use crate::term::*;
use crate::Diag;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const TRUSTED_PARTS: [&str; 8] = [
    "instruction-model",
    "encoder",
    "checker",
    "solver",
    "caller-regions-valid",
    "regions-at-most-2^56-bytes",
    "no-concurrent-writes",
    "stack-available",
];

#[derive(Clone, Debug)]
pub struct Problem {
    pub d: Diag,
    /// Extra report fields: region, example and so on.
    pub more: Vec<(String, J)>,
    pub repairs: Vec<Vec<(usize, String, String)>>,
    /// How many claims with this code and line come before this one, on other paths.
    nth: usize,
}
impl From<Diag> for Problem {
    fn from(d: Diag) -> Problem {
        Problem { d, more: vec![], repairs: vec![], nth: 0 }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    None,
    Safe,
    Tested,
    Proven,
}
/// How the generated tests are drawn.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub seed: u64,
    pub tests: usize,
}
impl Default for Opts {
    fn default() -> Opts {
        Opts { seed: 1, tests: 200 }
    }
}
/// Fewer distinct inputs than this say too little, unless the block has no more.
const MIN_TESTS: usize = 10;
/// Stop testing after this many runs that did not end; they are slow.
const MAX_UNFINISHED: usize = 5;

#[derive(Clone, Debug)]
pub struct Tests {
    pub seed: u64,
    pub passed: usize,
    /// Runs stopped at the step limit. Never a pass.
    pub unfinished: usize,
    /// Runs on which some contract line covered too many numbers to try. Never a pass.
    pub skipped: usize,
    /// Line of the broken rule, and the input.
    pub failed: Option<(usize, Input)>,
}
#[derive(Clone, Debug)]
pub struct Report {
    pub id: String,
    pub rev: String,
    pub crev: String,
    pub level: Level,
    /// strong, weak, vacuous, undefined, unknown, or null if not reached
    pub contract: Option<&'static str>,
    pub tests: Option<Tests>,
    /// The generated tests meet the rules for L1, whatever `level` says.
    pub tested: bool,
    pub mutants: Option<Score>,
    pub problems: Vec<Problem>,
    /// Every `give` is proved, whatever is wrong with the contract itself.
    pub holds: bool,
    /// Safety was proved with the help of what a callee gives.
    pub relies: bool,
    /// Lines whose claims were left open after a few questions, because a run has shown that another claim is false.
    pub undecided: Vec<usize>,
    /// Callees that kept this block from its own level.
    pub held_back_by: Vec<String>,
    /// Callees that were not checked in this run. The level counts only if they are fine.
    pub assumes: Vec<String>,
}

fn hash(t: &str) -> String {
    Sha256::digest(t.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Inputs that depend only on the header.
struct Inputs {
    small: Vec<Input>,
    /// All test inputs in execution order.
    all: Vec<Input>,
}

/// `all` is the file that `b` belongs to; only headers of blocks it calls matter for proofs.
pub fn check_block(b: &Block, all: &[Block], o: &Opts, sv: &mut Solver) -> Report {
    let mut i = Inputs { small: vec![], all: vec![] };
    if resolve(b).is_ok() {
        i.small = interp::small_inputs(b);
        i.all = i.small.clone();
        // proposed() can grow i.small later, without growing this prefix.
        let prefix = i.all.len();
        i.all.extend(interp::generated(b, o.seed, o.tests).into_iter().filter(|x| !i.small.contains(x)));
        // A block without any `need` has inputs enough.
        if i.all.len() < FEW && !b.need.is_empty() {
            proposed(b, &mut i, sv);
        }
        // A broken search may exhaust the unfinished-run limit before a
        // late match is tried. Keep these cases ahead of the random draws.
        let search = interp::search_inputs(b);
        if !search.is_empty() {
            // The cross-check and mutation score expect every small input
            // first. Move solver proposals ahead of the random draws too.
            i.all[prefix..].rotate_right(i.small.len() - prefix);
            let mut rest = i.all.split_off(i.small.len());
            for x in search {
                if !i.all.contains(&x) {
                    i.all.push(x);
                }
            }
            rest.retain(|x| !i.all[i.small.len()..].contains(x));
            i.all.extend(rest);
        }
        for x in interp::comparison_inputs(b) {
            if !i.all.contains(&x) {
                i.all.push(x);
            }
        }
    }
    let hard = sv.hard;
    let (mut r, ran) = verdict(b, all, &i, sv);
    let hard = sv.hard > hard;
    if r.level != Level::None && !matches!(r.contract, Some("vacuous" | "undefined")) {
        run_tests(b, all, &i, o, ran, &mut r);
    }
    if !r.problems.is_empty() {
        let fixes = repairs(b, all, &r, &i, hard, sv);
        if let Some(p) = r.problems.iter_mut().find(|p| p.d.code.starts_with("E-")) {
            p.repairs = fixes;
        }
    }
    r
}

/// Inputs that chance does not find, such as a table with given contents: some that the solver names, with different
/// numbers. They count only if evaluating the `need` lines says that they fit.
fn proposed(b: &Block, known: &mut Inputs, sv: &mut Solver) {
    while let (true, Some(i)) = (known.all.len() < FEW, one_more(b, &known.all, sv)) {
        known.small.push(i.clone());
        known.all.push(i);
    }
}
const FEW: usize = 10;
fn one_more(b: &Block, known: &[Input], sv: &mut Solver) -> Option<Input> {
    let e = symex::entry(b);
    let rs = &e.regions;
    // Regions of at most so many elements, unless the header says how many.
    [4, 16, 64].into_iter().find_map(|most: u64| {
        let lens: Vec<T> = rs.iter().map(|r| len_term(&r.len, &e.names)).collect();
        let cap: Vec<u64> = lens.iter().map(|n| as_const(*n).unwrap_or(most)).collect();
        let mut asserts: Vec<T> = lens.iter().zip(&cap).map(|(n, c)| ule(*n, b64(*c))).collect();
        for i in known {
            asserts.push(i.ints.iter().fold(bool(false), |any, (n, v)| disj(any, not(eq(e.names[n], b64(*v))))));
        }
        if cap.iter().any(|c| *c > 256) {
            return None;
        }
        let at: Vec<T> = (0..=most.max(cap.iter().copied().max().unwrap_or(0))).map(b64).collect();
        for f in &e.facts {
            match f.f.vars.len() {
                0 => asserts.push(f.f.m),
                1 => asserts.extend(at.iter().map(|i| f.f.at(&[*i]).m)),
                2 if at.len() <= 65 => asserts.extend(at.iter().flat_map(|i| at.iter().map(|j| f.f.at(&[*i, *j]).m))),
                _ => {}
            }
        }
        let bytes = |k: usize| cap[k] as usize * rs[k].elem as usize;
        let mut show: Vec<T> = int_names(b).iter().map(|n| e.names[*n]).collect();
        let ints = show.len();
        show.extend((0..rs.len()).flat_map(|k| (0..bytes(k)).map(|i| sel(e.mem[k], b64(i as u64))).collect::<Vec<_>>()));
        let Verdict::Refuted(v) = sv.sat(&asserts, &show) else { return None };
        let (numbers, mut rest) = v.split_at(ints);
        let ints: Vec<(String, u64)> = int_names(b).iter().map(|n| n.to_string()).zip(numbers.iter().copied()).collect();
        let mut mem = vec![];
        for (k, r) in rs.iter().enumerate() {
            let (own, more) = rest.split_at(bytes(k));
            rest = more;
            let n = match &r.len {
                Len::Num(n) => *n,
                Len::Name(s) => ints.iter().find(|x| x.0 == *s)?.1,
            };
            mem.push(own[..n as usize * r.elem as usize].iter().map(|x| *x as u8).collect());
        }
        let i = Input { ints, mem };
        interp::allowed(b, rs, &i).map(|_| i)
    })
}

fn internal(b: &Block, r: &mut Report, m: String) {
    r.level = Level::None;
    r.holds = false;
    r.problems.insert(0, Diag::new("E-INTERNAL", b.line, format!("{m}; this is a Tenon bug")).into());
}

/// L1, then the mutation check. Both only run the block on the instruction model.
fn run_tests(b: &Block, all: &[Block], i: &Inputs, o: &Opts, ran: Vec<Run>, r: &mut Report) {
    let Ok(flow) = flow_of(b, all) else { return };
    let mut t = Tests { seed: o.seed, passed: 0, unfinished: 0, skipped: 0, failed: None };
    // A run that also kept every `inv` and `dec` line counts. Any other is made again without them.
    let good = |r: &Run| matches!(r, Some(Ok(d)) if !d.skipped);
    let rest: Vec<Input> = i.all.iter().zip(&ran).filter(|x| !good(x.1)).map(|x| x.0.clone()).collect();
    let mut again = runs(b, &flow, &rest, false).into_iter();
    for (x, ran) in i.all.iter().zip(ran) {
        let r = if good(&ran) { ran } else { again.next().unwrap() };
        match r {
            Some(Ok(d)) if d.skipped => t.skipped += 1,
            Some(Ok(_)) => t.passed += 1,
            // A callee that breaks its own header says nothing about this block.
            Some(Err(f)) if f.callee.is_some() => t.unfinished += 1,
            Some(Err(f)) => t.failed = Some((f.line, x.clone())),
            // Not a pass, but it does not contradict a proof either.
            None => t.unfinished += 1,
        }
        if t.failed.is_some() || t.unfinished == MAX_UNFINISHED {
            break;
        }
    }
    // What a block will write to a port is no choice of the caller, so it is no input.
    let no_inputs = regions(b).iter().filter(|r| r.sent).count() == b.ins.len();
    let enough = t.passed >= MIN_TESTS || (no_inputs && t.passed > 0);
    if t.failed.is_none() && t.unfinished == 0 && enough {
        r.tested = true;
        r.level = r.level.max(Level::Tested);
    }
    let broken = t.failed.clone();
    r.tests = Some(t);
    if let Some((line, x)) = broken {
        if r.level == Level::Proven {
            internal(b, r, format!("this block is proven, but running it on {:?} breaks line {line}", x.ints));
        }
        return;
    }
    r.mutants = mutate::score(b, &flow, &i.small, &i.all[i.small.len()..]);
    let missed = r.mutants.as_ref().map_or(0, |m| m.missed);
    if missed == 0 {
        return;
    }
    match r.contract {
        // C-WEAK already shows two results.
        Some("weak") => {}
        Some("strong") => {
            let m = format!("the contract allows one result, yet {missed} different broken versions satisfy it");
            internal(b, r, m)
        }
        _ => {
            let m = format!("the contract does not notice {missed} broken versions; see `mutants`");
            r.problems.push(Diag::new("C-MUTANT", b.give[0].line, m).into());
        }
    }
}

/// How many ways the proofs of one block are shared out.
const PARTS: usize = 8;

/// What one thread finds out about a block.
#[derive(Default)]
struct Part {
    contract: &'static str,
    /// Number of the obligation, whether it belongs to L0, and what is wrong.
    found: Vec<(usize, bool, Problem)>,
    /// Lines of claims that are left open, because a run has shown that another is false.
    left: Vec<usize>,
    relies: bool,
    /// How many claims there are, and how many of them this part answers for.
    claims: (usize, usize),
    /// The body could not be walked at all.
    stuck: Option<Diag>,
}
impl Part {
    /// With `brief`, a claim that no run has shown false gets a few questions, and if they do not settle it, it is left.
    fn prove<'a>(&mut self, b: &Block, f: &Flow, e: &Entry, seen: &[(Input, Fail)], brief: bool, obs: impl Iterator<Item = (usize, &'a Ob)>, sv: &mut Solver) {
        for (n, o) in obs {
            self.claims.1 += 1;
            if self.found.iter().any(|(_, _, p)| p.d.line == o.d.line && p.d.code == o.d.code) {
                continue;
            }
            let brief = brief && shown(seen, o).is_none();
            sv.left = brief.then_some(BRIEF);
            if let Some(p) = discharge(b, f, e, seen, o, sv, &mut self.relies) {
                if brief && p.d.code == "E-UNKNOWN" {
                    self.left.push(o.d.line);
                    continue;
                }
                self.found.push((n, o.l0, p));
            }
        }
    }
}

fn verdict(b: &Block, all: &[Block], inputs: &Inputs, sv: &mut Solver) -> (Report, Vec<Run>) {
    let mut r = Report {
        id: b.name.clone(),
        rev: hash(&print_block(b)),
        crev: hash(&print_header(b)),
        level: Level::None,
        contract: None,
        tests: None,
        tested: false,
        mutants: None,
        problems: vec![],
        holds: false,
        relies: false,
        undecided: vec![],
        held_back_by: vec![],
        assumes: vec![],
    };
    if let Err(d) = resolve(b) {
        r.problems.push(d.into());
        return (r, vec![]);
    }
    let flow = flow_of(b, all);
    let ran = flow.as_ref().map_or(vec![], |f| runs(b, f, &inputs.all, true));
    let mut seen = broken(&inputs.all, &ran);
    // Where a line of a loop is false, the results of the same run may be wrong too. That it also leaves a region then
    // says no more than the line does.
    if let Ok(f) = &flow {
        let past: Vec<Input> = seen.iter().filter(|x| ["E-INV", "E-DEC"].contains(&x.1.code)).map(|x| x.0.clone()).collect();
        let on = runs(b, f, &past, false);
        for x in broken(&past, &on).into_iter().filter(|x| x.1.code == "E-GIVE") {
            if !seen.iter().any(|y| (y.1.code, y.1.line, &y.1.place) == (x.1.code, x.1.line, &x.1.place)) {
                seen.push(x);
            }
        }
    }
    // A bad store in an unrolled loop can break a loop invariant only
    // on a back edge, even when shorter runs already fail at return.
    // 257 bytes leave a byte past two 128-byte chunks.
    if let (Ok(f), Some((failed, _))) = (&flow, seen.first()) {
        if let Some(input) = interp::wide_store(b, failed, 257) {
            if let Some(Err(fail)) = interp::run(b, f, &input) {
                seen.push((input, *fail));
            }
        }
    }
    // Part 0 checks the contract, the next ones whether the body is safe, and the last ones
    // everything else, each a share of the claims. The number of parts is fixed, and each has a
    // solver of its own, so the answers are the same on every machine. Terms belong to one
    // thread, so each part builds its own.
    let solvers: Vec<Mutex<Solver>> = (0..=2 * PARTS).map(|_| Mutex::new(sv.fresh())).collect();
    // Code that is not safe gets no further. So one claim about safety that fails ends the last
    // parts, wherever they are. What they found then depends on their speed and is not used.
    let not_safe = Arc::new(AtomicBool::new(false));
    let mut parts = in_parallel(if flow.is_ok() { 2 * PARTS + 1 } else { 1 }, |k| {
        let mut sv = solvers[k].lock().unwrap();
        let mut part = Part::default();
        let l0 = k <= PARTS;
        if !l0 {
            sv.halt = Some(not_safe.clone());
            if not_safe.load(Ordering::Relaxed) {
                return part;
            }
        }
        let e = symex::entry(b);
        let mut claims = vec![];
        match &flow {
            _ if k == 0 => {
                let (c, found) = contract_checks(b, &e, &inputs.all, &mut sv);
                (part.contract, part.found) = (c, found.into_iter().map(|p| (0, true, p)).collect());
            }
            Ok(f) => match symex::run(b, f, &e) {
                Ok(obs) => {
                    part.claims.0 = obs.len();
                    let mine = obs.iter().enumerate().skip((k - 1) % PARTS).step_by(PARTS).filter(|o| o.1.l0 == l0);
                    // The block is refused in any case. What is wrong besides is worth a few questions, not minutes.
                    let brief = !l0 && obs.iter().any(|o| !o.l0 && shown(&seen, o).is_some());
                    part.prove(b, f, &e, &seen, brief, mine, &mut sv);
                    for (n, _, p) in &mut part.found {
                        p.nth = obs[..*n].iter().filter(|o| (o.d.code, o.d.line) == (p.d.code, p.d.line)).count();
                    }
                    claims = obs;
                }
                Err(d) => part.stuck = Some(d),
            },
            Err(_) => unreachable!(),
        }
        if k > 0 && l0 && !(part.found.is_empty() && part.stuck.is_none()) {
            not_safe.store(true, Ordering::Relaxed);
            // Only now, so that the other parts do not wait for it.
            part.found.iter_mut().for_each(|(n, _, p)| explain(&claims[*n], p, &mut sv));
        }
        sv.stop();
        part
    });
    let safe = !not_safe.load(Ordering::Relaxed);
    if !safe {
        parts.truncate(PARTS + 1);
    }
    for (k, x) in solvers.into_iter().enumerate() {
        sv.learn(x.into_inner().unwrap(), safe || k <= PARTS);
    }
    let first = parts.remove(0);
    let contract = first.contract;
    r.contract = Some(contract);
    r.problems = first.found.into_iter().map(|f| f.2).collect();
    if let Err(ds) = flow {
        r.problems.splice(0..0, ds.into_iter().map(Problem::from));
        return (r, ran);
    }
    if let Some(d) = parts.iter_mut().find_map(|p| p.stuck.take()) {
        r.problems.insert(0, d.into());
        return (r, ran);
    }
    let sum: usize = parts.iter().map(|p| p.claims.1).sum();
    // Claims may only be left out behind a claim about safety that failed.
    let left_out = parts.iter().any(|p| p.claims.0 != sum);
    if left_out && (safe || parts.iter().all(|p| p.found.is_empty())) {
        internal(b, &mut r, "the parts of the proof do not add up".into());
        return (r, ran);
    }
    r.relies = parts.iter().any(|p| p.relies);
    r.undecided = parts.iter().flat_map(|p| p.left.iter().copied()).collect();
    r.undecided.sort();
    r.undecided.dedup();
    if !r.undecided.is_empty() && !parts.iter().any(|p| p.found.iter().any(|f| !f.1)) {
        internal(b, &mut r, "claims were left open although no run has shown one to be false".into());
        return (r, ran);
    }
    let mut found: Vec<(usize, bool, Problem)> = parts.into_iter().flat_map(|p| p.found).collect();
    found.sort_by_key(|f| f.0);
    r.undecided.retain(|l| !found.iter().any(|f| f.2.d.line == *l));
    let mut body: Vec<Problem> = vec![];
    for l0 in [true, false] {
        for (_, _, p) in found.iter().filter(|f| f.1 == l0) {
            if !body.iter().any(|q| p.d.line == q.d.line && p.d.code == q.d.code) {
                body.push(p.clone());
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
    r.holds = r.level == Level::Proven && ["strong", "weak"].contains(&contract);
    if r.level == Level::Proven && contract != "strong" {
        r.level = Level::Safe;
    }
    // Cross-check: an accepted block must not misbehave when simply run.
    if r.level != Level::None {
        let mut unfinished = 0;
        for (n, (i, ran)) in inputs.all.iter().zip(&ran).enumerate() {
            if unfinished == MAX_UNFINISHED {
                break;
            }
            let bad = match ran {
                Some(Ok(_)) => continue,
                Some(Err(f)) if f.callee.is_some() => continue,
                Some(Err(f)) if r.level == Level::Safe && !f.l0 => continue,
                Some(Err(f)) => format!("{} at line {}", f.code, f.line),
                None if r.level == Level::Safe || n >= inputs.small.len() => {
                    unfinished += 1;
                    continue;
                }
                None => "no `ret` reached".into(),
            };
            internal(b, &mut r, format!("the solver accepted this block but running it on {:?} gave {bad}", i.ints));
            break;
        }
    }
    r.problems.splice(0..0, body);
    (r, ran)
}

fn tests_json(r: &Report, t: &Tests, blocks: &[Block]) -> J {
    let mut kv = vec![("seed", J::Num(t.seed)), ("passed", J::Num(t.passed as u64))];
    if t.unfinished > 0 {
        kv.push(("unfinished", J::Num(t.unfinished as u64)));
    }
    if t.skipped > 0 {
        kv.push(("skipped", J::Num(t.skipped as u64)));
    }
    if let Some((line, i)) = &t.failed {
        let rs = blocks.iter().find(|b| b.name == r.id).map(regions).unwrap_or_default();
        let mut f = vec![];
        f.push(("line", J::Num(*line as u64)));
        f.extend(mutate::input_json(&rs, i));
        kv.push(("failed", obj(f)));
    }
    obj(kv)
}

fn int_names(b: &Block) -> Vec<&str> {
    b.ins.iter().filter(|x| x.ty.number().is_some()).map(|x| x.name.as_str()).collect()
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

/// The run that shows this very claim to be false.
fn shown<'a>(seen: &'a [(Input, Fail)], o: &Ob) -> Option<&'a (Input, Fail)> {
    seen.iter().find(|x| (x.1.code, x.1.line) == (o.d.code, o.d.line) && x.1.place.as_ref().is_some_and(|p| o.d.msg.ends_with(p.as_str())))
}
/// How many questions there are about a claim that does not decide whether the block passes.
const BRIEF: usize = 8;
/// And how many to find a better message.
const HINTS: usize = 2;

fn discharge(b: &Block, flow: &Flow, e: &Entry, seen: &[(Input, Fail)], o: &Ob, sv: &mut Solver, relies: &mut bool) -> Option<Problem> {
    let ints = int_names(b);
    let mut show: Vec<T> = ints.iter().map(|n| e.names[*n]).collect();
    show.extend(o.show.iter().map(|x| x.1));
    if let Some(a) = &o.access {
        show.extend([a.off, e.bytes[a.region]]);
    }
    // A claim that a run has shown to be false needs no solver.
    let here = shown(seen, o);
    let sure = here.is_some();
    let ran = here.or_else(|| seen.iter().find(|x| (x.1.code, x.1.line) == (o.d.code, o.d.line)));
    // Safety should not hang on a promise that may turn out false, so first try without.
    let promised = !sure && o.l0 && o.facts.iter().any(|f| f.promised && !f.mem);
    sv.odd = None;
    if promised {
        let own: Vec<Fact> = o.facts.iter().filter(|f| !f.promised).cloned().collect();
        if sv.prove(&own, true, &o.goal, &o.cands, &[]) == Verdict::Proved {
            return None;
        }
    }
    let mut vals = None;
    if !sure {
        let v = sv.prove_numbers(&o.facts, o.l0, &o.goal, &o.cands, &show);
        // An example that came first would have been tried once more with other facts, if there were questions left.
        let cut = sv.left == Some(0) && v != Verdict::Proved;
        match if cut { Verdict::no_more() } else { v } {
            Verdict::Proved => {
                *relies |= promised;
                return None;
            }
            Verdict::Refuted(v) => vals = Some(v),
            // A run has shown that the claim is false on some path, if not on this one. After a few questions that is too rash.
            Verdict::Unknown(_) if ran.is_some() && sv.left.is_none() => {}
            Verdict::Unknown(why) => {
                let why = sv.odd.take().unwrap_or(why);
                let m = format!("could not decide {} ({}): {why}", o.d.code, o.d.msg);
                return Some(Diag::new("E-UNKNOWN", o.d.line, m).into());
            }
        }
    }
    let mut p = Problem::from(o.d.clone());
    let model: Option<Vec<(String, u64)>> =
        vals.as_ref().map(|v| ints.iter().zip(v).map(|(n, v)| (n.to_string(), *v)).collect());
    let ran = ran.cloned().or_else(|| run_model(b, flow, model.as_ref()?, &o.d));
    let mut put = |k: &str, v: J| p.more.push((k.into(), v));
    let region = |k: usize| s(e.regions[k].name.clone());
    if let Some((i, f)) = ran {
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
        if i.mem.iter().all(|m| m.len() <= 64) && ["E-INV", "E-GIVE", "E-DEC", "E-CALL"].contains(&o.d.code) {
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
        if o.d.msg.contains("exists ") {
            p.d.msg += "; only elements that the code or the contract names were tried for `exists`, so the example may be wrong";
        } else if !o.l0 && !o.goal.vars.is_empty() && o.facts.iter().any(crate::solve::tried_at_few) {
            p.d.msg += "; a line such as `forall i in 0..n: d[p + i] == 1` was used for few elements only, so the example may be wrong: write it as `forall i in p..p + n: d[i] == 1`";
        }
    }
    Some(p)
}

/// If safety failed at a state that only the solver knows, and facts about memory would rule it
/// out, say so. The claim has failed either way. One question, and none in the search for repairs.
fn explain(o: &Ob, p: &mut Problem, sv: &mut Solver) {
    let step = p.more.iter().any(|(k, v)| k == "example" && matches!(v, J::Obj(x) if x.contains(&("kind".into(), s("step")))));
    let helps = ["E-INV", "E-BOUNDS", "E-CALL", "E-NULL", "E-DIV"].contains(&o.d.code) && o.facts.iter().any(|f| f.mem);
    sv.left = Some(HINTS);
    if o.l0 && step && helps && sv.proved_by_all(&o.facts, &o.goal, &o.cands) {
        p.d.msg += "; that this cannot happen follows only from a fact about memory contents, which does not count for safety, so test it in code before this line";
    }
}

/// None: too many steps.
type Run = Option<Result<interp::Done, Box<Fail>>>;

const RUN_CHUNK: usize = 32;

/// Inputs left out after too many endless runs count as endless too.
fn run_chunk<'a>(b: &'a Block, flow: &'a Flow, inputs: &'a [Input], proofs: bool) -> impl Iterator<Item = Run> + 'a {
    let mut unfinished = 0;
    inputs.iter().map(move |i| {
        let r = if unfinished < MAX_UNFINISHED { interp::run_with(b, flow, i, proofs) } else { None };
        unfinished += r.is_none() as usize;
        r
    })
}

/// Run the block on every input, in fixed pieces that are put together again in order.
fn runs(b: &Block, flow: &Flow, inputs: &[Input], proofs: bool) -> Vec<Run> {
    let pieces: Vec<&[Input]> = inputs.chunks(RUN_CHUNK).collect();
    let one = |k: usize| run_chunk(b, flow, pieces[k], proofs).collect::<Vec<Run>>();
    in_parallel(pieces.len(), one).into_iter().flatten().collect()
}
/// The claims that runs show to be false, each with the smallest input that does. A run stops at the first place with some.
fn broken(inputs: &[Input], runs: &[Run]) -> Vec<(Input, Fail)> {
    let mut out: Vec<(Input, Fail)> = vec![];
    for (i, r) in inputs.iter().zip(runs) {
        if let Some(Err(f)) = r {
            for line in [f.line].into_iter().chain(f.with.iter().copied()) {
                if !out.iter().any(|x| (x.1.code, x.1.line, &x.1.place) == (f.code, line, &f.place)) {
                    out.push((i.clone(), Fail { line, with: vec![], ..(**f).clone() }));
                }
            }
        }
    }
    out
}
/// Does the solver's input really break this rule, with some contents of the memory?
fn run_model(b: &Block, flow: &Flow, model: &[(String, u64)], d: &Diag) -> Option<(Input, Fail)> {
    let rs = regions(b);
    let mem = interp::fill(&rs, model, &mut interp::Rng(2), 0)?;
    let i = Input { ints: model.to_vec(), mem };
    if !interp::cheap(&i) || interp::allowed(b, &rs, &i).is_none() {
        return None;
    }
    let ran = [interp::run(b, flow, &i)];
    broken(&[i], &ran).into_iter().find(|x| (x.1.code, x.1.line) == (d.code, d.line))
}

// ---- contract checks, SPEC section 7 ----

fn contract_checks(b: &Block, e: &Entry, inputs: &[Input], sv: &mut Solver) -> (&'static str, Vec<Problem>) {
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
            sv.odd = None;
            match sv.prove_numbers(&o.facts, false, &o.goal, &[], &show) {
                Verdict::Proved => {}
                Verdict::Refuted(v) => {
                    let mut p = Problem::from(o.d.clone());
                    let at = nums(ints.iter().map(|n| n.to_string()).zip(v));
                    p.more.push(("example".into(), obj(vec![("kind", s("step")), ("in", at)])));
                    undefined.push(p)
                }
                Verdict::Unknown(why) => unknown.push(Diag::new("E-UNKNOWN", o.d.line, sv.odd.take().unwrap_or(why)).into()),
            }
        }
    };
    defined(&e.defined, sv);

    // 1. Possible.
    let quantified = e.facts.iter().any(|f| !f.f.vars.is_empty());
    sv.odd = None;
    match sv.prove(&e.facts, false, &Formula::plain(bool(false)), &[], &[]) {
        Verdict::Proved => {
            let d = Diag::new("C-VACUOUS", first, "no input satisfies every `need` line");
            return ("vacuous", vec![d.into()]);
        }
        Verdict::Refuted(_) if !quantified || !inputs.is_empty() => {}
        _ => {
            let why = sv.odd.take().map_or(String::new(), |w| format!(": {w}"));
            let d = Diag::new("E-UNKNOWN", first, format!("could not find an input that satisfies every `need` line{why}"));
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
        // `ret` checks this at L0.
        for (o, k) in b.outs.iter().filter_map(|o| Some((o, points_into(&e.regions, &o.ty)?))) {
            facts.push(Fact::new(Formula::plain(pointer_fits(names[&o.name], len_term(&e.regions[k].len, &e.names)))));
        }
        for c in &b.give {
            let cx = Cx { b, regions: &e.regions, names, reg: &|_| unreachable!(), now, entry: &e.mem, view: &[] };
            let (f, def) = cx.formula(&c.e);
            // Each line may rely on the ones above it.
            if first {
                later.extend(def.into_iter().map(|g| symex::undefined(c, g, &facts)));
            }
            facts.push(Fact::new(f));
        }
    }
    // The definition of a sequence must make sense at every index.
    for q in &b.seqs {
        let cx = Cx { b, regions: &e.regions, names: &e.names, reg: &|_| unreachable!(), now: &e.mem, entry: &e.mem, view: &[] };
        let m = format!("`{}` can overflow or read outside a region", print_seq(q));
        later.extend(cx.sequence(q).1.into_iter().map(|g| Ob {
            d: Diag::new("C-UNDEF", q.line, m.clone()),
            ..symex::undefined(&b.give[0], g, &e.facts)
        }));
    }
    // A `loose` range must be defined and stay inside its region.
    for l in &b.loose {
        let Some((lo, hi)) = &l.range else { continue };
        let cx = Cx { b, regions: &e.regions, names: &na, reg: &|_| unreachable!(), now: &ma, entry: &e.mem, view: &[] };
        let ((_, d1), (hi, d2)) = (cx.int(lo), cx.int(hi));
        let len = &e.regions.iter().find(|r| r.name == l.name).unwrap().len;
        let inside = Formula::plain(ule(hi, len_term(len, &e.names)));
        let m = format!("`{}` can overflow or pass the end of `{}`", print_loose(l), l.name);
        let given: Vec<Fact> = facts[..e.facts.len() + b.give.len()].to_vec();
        later.extend(d1.into_iter().chain(d2).chain([inside]).map(|g| Ob {
            d: Diag::new("C-UNDEF", l.line, m.clone()),
            ..symex::undefined(&b.give[0], g, &given)
        }));
    }
    defined(&later, sv);
    if !undefined.is_empty() {
        return ("undefined", undefined);
    }
    if !unknown.is_empty() {
        return ("unknown", unknown);
    }

    // 3. Strong.
    let mut goals = one_result(b, e, &b.loose.iter().collect::<Vec<_>>(), [(&na, &ma), (&nb, &mb)]);
    let outs: Vec<T> = b.outs.iter().flat_map(|o| [na[&o.name], nb[&o.name]]).collect();
    // An `out` can depend on single elements, or they on it. So first the elements that are fixed without it.
    // What stays open here can be the reason why a later result is not fixed.
    sv.odd = None;
    goals.retain(|(_, g)| {
        let short = g.vars.is_empty() && !g.idx.is_empty();
        let fixed = short && sv.prove(&facts, false, g, &outs, &[]) == Verdict::Proved;
        if fixed {
            facts.push(Fact::new(g.clone()));
        }
        !fixed
    });
    // The regions whose elements were not yet taken in order.
    let mut long: Vec<usize> = (0..goals.len()).filter(|k| !goals[*k].1.vars.is_empty()).collect();
    let mut k = 0;
    while k < goals.len() {
        let (name, g) = &goals[k];
        let said = match sv.prove_shifted(&facts, g, &outs) {
            Verdict::Proved => {
                // What is fixed helps to show the rest.
                if g.vars.is_empty() {
                    facts.push(Fact::new(g.clone()));
                }
                k += 1;
                continue;
            }
            Verdict::Unknown(why) => Err(why),
            Verdict::Refuted(_) => Ok(two_results(b, e, &facts, g, &outs, [(&na, &ma), (&nb, &mb)], sv)),
        };
        if let Ok(Some(ex)) = said {
            let m = format!("the contract allows two different results for `{name}` from the same input");
            let mut p = Problem::from(Diag::new("C-WEAK", b.give[0].line, m));
            p.more.push(("example".into(), ex));
            return ("weak", vec![p]);
        }
        // Each element may depend on those before it, and this result on them all.
        if let Some(at) = long.iter().position(|r| in_order(&facts, &goals[*r].1, &outs, sv)) {
            facts.push(Fact::new(goals[long.remove(at)].1.clone()));
            continue;
        }
        let d = match sv.odd.take().map_or(said, Err) {
            Err(why) => Diag::new("E-UNKNOWN", b.give[0].line, format!("could not decide whether the contract fixes `{name}`: {why}")),
            Ok(_) => Diag::new("C-WEAK", b.give[0].line, format!("could not prove that the contract allows only one result for `{name}`, nor find two; rules about entry values (`old d[i]`) are easier to show than rules about new ones, and an element may build on those before it, not on those after it")),
        };
        return ("unknown", vec![d.into()]);
    }
    // Each `loose` line must free something that the `give` lines do not fix already.
    for l in &b.loose {
        let others: Vec<&Loose> = b.loose.iter().filter(|x| !std::ptr::eq(*x, l)).collect();
        sv.odd = None;
        let mut without = one_result(b, e, &others, [(&na, &ma), (&nb, &mb)]).into_iter().filter(|g| g.0 == l.name);
        if without.all(|(_, g)| sv.prove_shifted(&facts, &g, &outs) == Verdict::Proved || !g.vars.is_empty() && in_order(&facts, &g, &outs, sv)) {
            let m = format!("the `give` lines fix `{}` without `{}`; remove the line", l.name, print_loose(l));
            return ("strong", vec![Diag::new("C-LOOSE", l.line, m).into()]);
        }
        if let Some(why) = sv.odd.take() {
            let m = format!("could not decide whether `{}` is needed: {why}", print_loose(l));
            return ("unknown", vec![Diag::new("E-UNKNOWN", l.line, m).into()]);
        }
    }
    ("strong", vec![])
}

type Side<'a> = (&'a HashMap<String, T>, &'a Vec<T>);

/// Regions of at most so many elements are shown to be fixed one element at a time.
const SHORT_REGION: u64 = 16;
/// For each result, by name: two worlds that both satisfy the contract agree on it, except where
/// `loose` frees it in both.
fn one_result(b: &Block, e: &Entry, loose: &[&Loose], [(na, ma), (nb, mb)]: [Side; 2]) -> Vec<(String, Formula)> {
    let mut goals = vec![];
    let all_loose = |n: &str| loose.iter().any(|l| l.name == n && l.range.is_none());
    for o in b.outs.iter().filter(|o| !all_loose(&o.name)) {
        goals.push((o.name.clone(), Formula::plain(eq(na[&o.name], nb[&o.name]))));
    }
    for (k, r) in e.regions.iter().enumerate().filter(|(_, r)| r.mutable && !r.ghost && !all_loose(&r.name)) {
        // The elements of a short region one by one: what is fixed helps to show the next.
        let each: Vec<Option<u64>> = match r.len {
            Len::Num(n) if n <= SHORT_REGION => (0..n).map(Some).collect(),
            _ => vec![None],
        };
        for one in each {
            let i = one.map_or_else(|| var(64), b64);
            // Loose only where both results say so.
            let mut fixed = ult(i, len_term(&r.len, &e.names));
            for l in loose.iter().filter(|l| l.name == r.name) {
                let (lo, hi) = l.range.as_ref().unwrap();
                let within = |names: &HashMap<String, T>, now: &Vec<T>| {
                    let cx = Cx { b, regions: &e.regions, names, reg: &|_| unreachable!(), now, entry: &e.mem, view: &[] };
                    conj(ule(cx.int(lo).0, i), ult(i, cx.int(hi).0))
                };
                fixed = conj(fixed, not(conj(within(na, ma), within(nb, mb))));
            }
            let at = |m: T| load(m, elem_off(i, r.elem), r.elem);
            let m = implies(fixed, eq(at(ma[k]), at(mb[k])));
            goals.push((r.name.clone(), Formula { vars: if one.is_some() { vec![] } else { vec![i] }, m, idx: vec![i] }));
        }
    }
    goals
}

/// Induction over the elements of a region: if two results that agree on all elements before `t` agree on `t` too,
/// for any `t`, they agree on every element.
fn in_order(facts: &[Fact], g: &Formula, outs: &[T], sv: &mut Solver) -> bool {
    let t = var(64);
    let mut facts = facts.to_vec();
    facts.push(Fact::new(Formula { m: implies(ult(g.vars[0], t), g.m), ..g.clone() }));
    let around: Vec<T> = [t].iter().chain(outs).flat_map(|p| crate::solve::beside(&facts, *p)).chain(outs.iter().copied()).collect();
    sv.prove(&facts, false, &g.at(&[t]), &around, &[]) == Verdict::Proved
}

/// Look for a small pair of results, then confirm both by evaluation.
fn two_results(b: &Block, e: &Entry, facts: &[Fact], g: &Formula, outs: &[T], ab: [Side; 2], sv: &mut Solver) -> Option<J> {
    const MAX: u64 = 3;
    let ints = int_names(b);
    let mut facts = facts.to_vec();
    facts.extend(ints.iter().map(|n| Fact::new(Formula::plain(ule(e.names[*n], b64(MAX))))));
    // A `forall` is tried at every place of a region with a fixed length. The others have at most `MAX` elements here.
    let last = e.regions.iter().filter_map(|r| if let Len::Num(n) = r.len { Some(n) } else { None }).max().unwrap_or(0);
    let mut at: Vec<T> = (0..=last.clamp(MAX + 1, SHORT_REGION)).map(b64).collect();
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
    let mut raw = vec![];
    for now in [a, c] {
        let outs: Vec<(String, u64)> = b.outs.iter().map(|o| (o.name.clone(), v.next().unwrap())).collect();
        let get = |n: &str| input.iter().chain(&outs).find(|x| x.0 == n).map(|x| x.1);
        let w = World { b, regions: &e.regions, ints: &get, reg: &|_| None, now: &now, entry: &entry, seqs: &Default::default() };
        if !b.give.iter().all(|c| w.truth(&c.e) == Ok(true)) {
            return None;
        }
        let kv = e.regions.iter().zip(&now).filter(|x| x.0.mutable).map(|(r, m)| (r.name.clone(), hex(m)));
        let j: Vec<(String, J)> = outs.iter().map(|(n, v)| (n.clone(), J::Num(*v))).chain(kv).collect();
        results.push(J::Obj(j));
        raw.push((outs, now));
    }
    let i = Input { ints: input, mem: entry };
    interp::allowed(b, &e.regions, &i)?;
    let [x, y] = [0, 1].map(|k| Outcome { outs: &raw[k].0, mem: &raw[k].1 });
    if compare(b, &e.regions, &i.ints, &i.mem, &x, &y) != Diff::Fixed {
        return None;
    }
    let both = J::Arr(results);
    Some(obj(vec![("in", nums(i.ints)), ("mem", mem_json(&e.regions, &i.mem)), ("results", both)]))
}

// ---- repairs ----

/// `n` solvers that know what `sv` knows.
fn informed(n: usize, sv: &mut Solver) -> Vec<Mutex<Solver>> {
    (0..n).map(|_| Mutex::new(sv.informed())).collect()
}

/// Is every claim about this body proved, or with `only`, every claim that `only` had failed
/// before, each question with this budget? `None` if the solver ran out of it. For a block whose
/// contract is fine and whose runs went well. The first claim that fails ends the work.
fn passes(b: &Block, all: &[Block], only: Option<(&Report, u64)>, sv: &mut Solver) -> Option<bool> {
    let Ok(flow) = flow_of(b, all) else { return Some(false) };
    let solvers = informed(PARTS, sv);
    // How many claims there are and how many were proved, or whether one was left open.
    let done = in_parallel(if only.is_some() { 1 } else { PARTS }, |k| {
        let mut sv = solvers[k].lock().unwrap();
        sv.again = false;
        sv.most = only.map_or(RLIMIT, |o| o.1);
        let e = symex::entry(b);
        let obs = symex::run(b, &flow, &e).map_err(|_| false)?;
        let mine: Vec<&Ob> = match only {
            None => obs.iter().skip(k).step_by(PARTS).collect(),
            Some((r, _)) => {
                let of = |p: &Problem| obs.iter().filter(|o| (p.d.code, p.d.line) == (o.d.code, o.d.line)).collect::<Vec<_>>();
                let mut all: Vec<Vec<&Ob>> = r.problems.iter().map(of).collect();
                // The path that failed comes first. Most edits leave the paths in place and do not help there.
                let first: Vec<&Ob> = all.iter_mut().zip(&r.problems).filter(|(o, p)| p.nth < o.len()).map(|(o, p)| o.remove(p.nth)).collect();
                first.into_iter().chain(all.concat()).collect()
            }
        };
        for o in &mine {
            if let Some(p) = discharge(b, &flow, &e, &[], o, &mut sv, &mut false) {
                return Err(p.d.code == "E-UNKNOWN");
            }
        }
        Ok((obs.len(), mine.len()))
    });
    let sum: usize = done.iter().flatten().map(|c| c.1).sum();
    let ok = done.iter().all(|c| c.is_ok_and(|c| only.is_some() || c.0 == sum));
    // No part stops another, so what they asked, and whether it ran out of steps, is the same on every machine.
    for x in solvers {
        sv.learn(x.into_inner().unwrap(), true);
    }
    if done.contains(&Err(true)) && !done.contains(&Err(false)) { None } else { Some(ok) }
}

type Edit = (usize, String, String);

/// Single small body changes: another jump condition, or `<` for `<=` in an `inv`.
fn edits(b: &Block) -> Vec<(Edit, Block)> {
    let mut out = vec![];
    for (i, it) in b.body.iter().enumerate() {
        match &it.kind {
            Kind::Jcc(c, l) => {
                for d in c.near() {
                    let mut n = b.clone();
                    n.body[i].kind = Kind::Jcc(*d, l.clone());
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

/// One or two edits after which the whole block passes. Headers are never touched. `hard` if a
/// question about the block as it is ran out of the whole budget.
fn repairs(b: &Block, all: &[Block], r: &Report, inputs: &Inputs, hard: bool, sv: &mut Solver) -> Vec<Vec<Edit>> {
    const TRIES: usize = 12;
    const GROUP: usize = 4;
    let body_codes = ["E-BOUNDS", "E-NULL", "E-INV", "E-DEC", "E-GIVE", "E-CALL"];
    if r.contract != Some("strong") || !r.problems.iter().all(|p| body_codes.contains(&p.d.code)) {
        return vec![];
    }
    // Try the chunk containing the original counterexample first. A candidate
    // may loop on earlier inputs, so respect the same cutoff as runs().
    let failed = r.tests.as_ref().and_then(|t| t.failed.as_ref());
    let first = failed.and_then(|(_, x)| inputs.all.chunks(RUN_CHUNK).find(|chunk| chunk.contains(x)));
    // A changed jump can send every short test to the long-buffer path.
    // Check the other side too before trying a proof of the repair.
    let long = failed.and_then(|(_, x)| interp::wide_store(b, x, 2048));
    let runs_well = |b: &Block| flow_of(b, all).is_ok_and(|f| {
        if first.is_some_and(|chunk| run_chunk(b, &f, chunk, true).any(|r| matches!(r, Some(Err(_))))) {
            return false;
        }
        if long.as_ref().is_some_and(|x| matches!(interp::run(b, &f, x), Some(Err(_)))) {
            return false;
        }
        // Only the small inputs must finish. A longer loop can hit the step limit.
        runs(b, &f, &inputs.small, true).iter().all(|r| matches!(r, Some(Ok(_))))
            && runs(b, &f, &inputs.all, true).iter().all(|r| !matches!(r, Some(Err(_))))
    });
    // The first few that run well, and of those, the ones that mend what was wrong.
    let some = |n: usize, from: &mut dyn Iterator<Item = (Vec<Edit>, Block)>, sv: &mut Solver| -> (usize, Vec<(Vec<Edit>, Block)>) {
        let c: Vec<_> = from.filter(|x| runs_well(&x.1)).take(n).collect();
        let solvers = informed(c.len(), sv);
        // A small budget is enough to see that most edits do not help.
        let mut mends = in_parallel(c.len(), |k| passes(&c[k].1, all, Some((r, MEND)), &mut solvers[k].lock().unwrap()));
        solvers.into_iter().for_each(|x| sv.learn(x.into_inner().unwrap(), true));
        // If none does, the first that was left open gets the whole one, unless that was too little for the block itself.
        if let (false, false, Some(k)) = (hard, mends.contains(&Some(true)), mends.iter().position(|m| m.is_none())) {
            mends[k] = passes(&c[k].1, all, Some((r, RLIMIT)), sv);
        }
        (c.len(), c.into_iter().zip(mends).filter(|x| x.1 == Some(true)).map(|x| x.0).collect())
    };
    let ones = edits(b);
    let dry = sv.dry;
    let (used, good) = some(TRIES, &mut ones.iter().map(|(e, n)| (vec![e.clone()], n.clone())), sv);
    let fixes: Vec<Vec<Edit>> = good.into_iter().filter(|x| passes(&x.1, all, None, sv) == Some(true)).map(|x| x.0).collect();
    if !fixes.is_empty() {
        return fixes;
    }
    // Where single edits already exhaust the solver, pairs would do so many times over.
    if sv.dry > dry {
        return vec![];
    }
    let mut twos = ones.iter().flat_map(|(e1, n)| {
        let later = edits(n).into_iter().filter(|(e2, _)| e2.0 > e1.0);
        later.map(|(e2, m)| (vec![e1.clone(), e2], m))
    });
    // Only the first pair that passes is reported, so the later ones are not tried once it is found.
    // The groups have the same size on every machine, and so the report is the same.
    let mut left = TRIES - used;
    while left > 0 {
        let (n, good) = some(left.min(GROUP), &mut twos, sv);
        if let Some(x) = good.into_iter().find(|x| passes(&x.1, all, None, sv) == Some(true)) {
            return vec![x.0];
        }
        if n < GROUP {
            break;
        }
        left -= n;
    }
    vec![]
}

// ---- whole files ----

pub struct Checked {
    pub ok: bool,
    pub json: J,
    /// Is this how `tenon fmt` writes it?
    pub canonical: bool,
    pub blocks: Vec<Block>,
    pub reports: Vec<Report>,
}

pub fn check_source(src: &str, sv: &mut Solver) -> Checked {
    check_logged(src, None, &Opts::default(), sv)
}
pub fn check_logged(src: &str, logged: Option<&Logged>, opts: &Opts, sv: &mut Solver) -> Checked {
    check_part(src, &Scope::default(), logged, opts, sv)
}

/// What to check, and where the called blocks are.
#[derive(Default)]
pub struct Scope<'a> {
    /// Check only these blocks. The report says which ones were left out.
    pub only: Option<&'a [&'a str]>,
    /// The rest of the file, when the text is only part of it.
    pub rest: &'a [Block],
    pub sets: &'a [Defs],
}

/// Run `f` on 0..n, on as many threads as the machine has, and keep the order.
/// Each call gets a thread of its own, so nothing carries over from one to the next.
pub fn in_parallel<X: Send>(n: usize, f: impl Fn(usize) -> X + Sync) -> Vec<X> {
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<X>>> = (0..n).map(|_| Mutex::new(None)).collect();
    let workers = std::thread::available_parallelism().map_or(1, |w| w.get()).min(n);
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        if i >= n {
            return;
        }
        std::thread::scope(|s| {
            let t = std::thread::Builder::new().stack_size(256 << 20).spawn_scoped(s, || f(i));
            let x = t.expect("cannot start a thread").join();
            *done[i].lock().unwrap() = Some(x.unwrap_or_else(|p| std::panic::resume_unwind(p)));
        });
    };
    std::thread::scope(|s| (0..workers).for_each(|_| drop(s.spawn(work))));
    done.into_iter().map(|x| x.into_inner().unwrap().unwrap()).collect()
}

/// A block is no better than the blocks it calls.
fn hold_back(blocks: &[Block], reports: &mut [Report]) {
    type Seen = HashMap<String, (Level, bool)>;
    fn settle(id: &str, blocks: &[Block], reports: &mut [Report], seen: &mut Seen) -> Option<(Level, bool)> {
        if let Some(x) = seen.get(id) {
            return Some(*x);
        }
        let k = reports.iter().position(|r| r.id == id)?;
        // Blocks that call each other in a circle have no level at all.
        seen.insert(id.into(), (Level::None, false));
        let (own, relies, tested) = (reports[k].level, reports[k].relies, reports[k].tested);
        let (mut level, mut holds) = (own, reports[k].holds);
        for c in called(blocks.iter().find(|b| b.name == id)?) {
            let Some((l, h)) = settle(c, blocks, reports, seen) else {
                reports[k].assumes.push(c.into());
                continue;
            };
            holds &= h;
            let most = if relies && !h { Level::None } else { l };
            if most < own {
                reports[k].held_back_by.push(c.into());
            }
            level = level.min(most);
        }
        if level == Level::Tested && !tested {
            level = Level::Safe;
        }
        reports[k].level = level;
        seen.insert(id.into(), (level, holds));
        Some((level, holds))
    }
    let mut seen = Seen::new();
    for b in blocks {
        settle(&b.name, blocks, reports, &mut seen);
    }
}

/// This block and all that it calls, directly or not.
fn reached<'a>(b: &'a Block, all: &'a [Block]) -> Vec<&'a Block> {
    let mut reached: Vec<&Block> = vec![b];
    let mut k = 0;
    while let Some(b) = reached.get(k).copied() {
        let more = called(b).into_iter().filter_map(|n| all.iter().find(|x| x.name == n));
        for c in more {
            if !reached.iter().any(|r| r.name == c.name) {
                reached.push(c);
            }
        }
        k += 1;
    }
    reached
}
/// What is taken for granted about a device by this block and all that it calls, each with the trusted block that says so.
pub fn granted(b: &Block, all: &[Block]) -> Vec<String> {
    reached(b, all).iter().flat_map(|b| b.assume.iter().map(|a| format!("{}: {}", b.name, a.0))).collect()
}
/// A trusted block counts only as another agent approved it, also where this run does not check it but a caller of it.
fn hold_unapproved(blocks: &[Block], all: &[Block], log: Option<&State>, reports: &mut [Report]) {
    for (b, r) in blocks.iter().zip(reports) {
        let approved = |c: &Block| log.is_some_and(|l| l.header(&c.name) == Some(&print_header(c)));
        for c in reached(b, all).into_iter().skip(1).filter(|c| c.trusted() && !approved(c)) {
            r.level = r.level.min(if r.tested { Level::Tested } else { Level::Safe });
            if !r.held_back_by.contains(&c.name) {
                r.held_back_by.push(c.name.clone());
            }
        }
    }
}

/// The approval log, and whether `src` is the whole file or one block of it.
pub struct Logged<'a> {
    pub log: &'a State,
    pub whole: bool,
}

/// What the approval log says about these headers (SPEC section 9).
fn audit(blocks: &[Block], reports: &mut [Report], logged: Option<&Logged>, errors: &mut Vec<Problem>) {
    let cap = |r: &mut Report, p: Problem| {
        r.level = r.level.min(if r.tested { Level::Tested } else { Level::Safe });
        r.problems.push(p);
    };
    let Some(Logged { log, whole }) = logged else {
        for (b, r) in blocks.iter().zip(reports) {
            if let Some((line, word)) = gives_up(b) {
                let code = if word == "trusted" { "E-TRUSTED" } else { "E-APPROVAL" };
                cap(r, Diag::new(code, line, format!("`{word}` needs another agent's approval; submit the block with `tenon edit`")).into());
            }
        }
        return;
    };
    for (b, r) in blocks.iter().zip(reports) {
        let head = print_header(b);
        if log.header(&b.name) != Some(&head) {
            let (code, what) = if b.trusted() { ("E-TRUSTED", "trusted block, with its code,") } else { ("E-APPROVAL", "header") };
            cap(r, Diag::new(code, b.line, format!("this {what} is not the approved one; submit the change with `tenon edit --why`")).into());
        }
        for (n, c) in log.open_challenges(&b.name).filter(|x| x.1.header == head) {
            let mut p = Problem::from(Diag::new("C-CHALLENGED", b.line, c.why.clone()));
            p.more = vec![("challenge".into(), J::Num(n)), ("example".into(), c.claim.clone())];
            cap(r, p);
        }
    }
    for id in log.ids().filter(|id| *whole && !blocks.iter().any(|b| b.name == **id)) {
        let m = format!("block `{id}` is in the approval log but not in the file; remove it with `tenon remove`");
        errors.push(Diag::new("E-APPROVAL", 1, m).into());
    }
}

pub fn check_part(src: &str, scope: &Scope, logged: Option<&Logged>, opts: &Opts, sv: &mut Solver) -> Checked {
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
    let mut spelling = None;
    let blocks = match read(src, scope.sets) {
        // That nothing was checked must not look like a pass.
        Ok(f) if f.blocks.is_empty() => {
            errors.push(Diag::new("E-PARSE", 1, "no blocks").into());
            vec![]
        }
        Ok(f) => {
            let want = print_source(&f);
            if want != src {
                let at = want.lines().zip(src.lines()).position(|(a, b)| a != b);
                let at = at.unwrap_or(want.lines().count().min(src.lines().count()).saturating_sub(1)) + 1;
                errors.push(Problem::from(Diag::new("E-CANON", at, "not the canonical text; `tenon fmt FILE` rewrites it")));
                spelling = Some(crate::edit::respelled(src, &want));
            }
            f.blocks
        }
        Err(d) => {
            errors.push(d.into());
            vec![]
        }
    };
    let mut all = blocks.clone();
    all.extend(scope.rest.iter().filter(|r| !blocks.iter().any(|b| b.name == r.name)).cloned());
    let (picked, left): (Vec<Block>, Vec<Block>) =
        blocks.iter().cloned().partition(|b| scope.only.is_none_or(|o| o.contains(&b.name.as_str())));
    let solvers: Vec<Mutex<Solver>> = picked.iter().map(|_| Mutex::new(sv.fresh())).collect();
    let mut reports = in_parallel(picked.len(), |i| {
        let mut own = solvers[i].lock().unwrap();
        let r = check_block(&picked[i], &all, opts, &mut own);
        own.stop();
        r
    });
    solvers.into_iter().for_each(|x| sv.learn(x.into_inner().unwrap(), false));
    let log = logged.map(|l| l.log);
    if !blocks.is_empty() {
        let logged = logged.map(|l| Logged { log: l.log, whole: l.whole && left.is_empty() });
        audit(&picked, &mut reports, logged.as_ref(), &mut errors);
    }
    hold_back(&picked, &mut reports);
    hold_unapproved(&picked, &all, log, &mut reports);
    let ok = errors.is_empty() && reports.iter().all(|r| r.problems.is_empty() && r.level == Level::Proven);
    let names = |v: &[String]| J::Arr(v.iter().map(s).collect());
    let block = |r: &Report| {
        let granted = picked.iter().find(|b| b.name == r.id).map_or(vec![], |b| granted(b, &all));
        let mut kv = vec![
            ("id", s(r.id.clone())),
            ("rev", s(r.rev.clone())),
            ("crev", s(r.crev.clone())),
            (
                "level",
                match r.level {
                    Level::None => J::Null,
                    Level::Safe => s("L0"),
                    Level::Tested => s("L1"),
                    // Never plain L2: what the device does is believed and not proven.
                    Level::Proven if !granted.is_empty() => s("L2-if"),
                    Level::Proven => s("L2"),
                },
            ),
            ("contract", r.contract.map_or(J::Null, s)),
            ("tests", r.tests.as_ref().map_or(J::Null, |t| tests_json(r, t, &blocks))),
            ("mutants", r.mutants.as_ref().map_or(J::Null, |m| m.json())),
        ];
        for (k, v) in [("if", &granted), ("held_back_by", &r.held_back_by), ("assumes", &r.assumes)] {
            if !v.is_empty() {
                kv.push((k, names(v)));
            }
        }
        kv.push(("errors", J::Arr(r.problems.iter().map(diag).collect())));
        if !r.undecided.is_empty() {
            kv.push(("undecided", J::Arr(r.undecided.iter().map(|l| J::Num(*l as u64)).collect())));
        }
        obj(kv)
    };
    let mut kv = vec![("v", J::Num(1)), ("ok", J::Bool(ok))];
    if !errors.is_empty() {
        kv.push(("errors", J::Arr(errors.iter().map(diag).collect())));
    }
    let canonical = spelling.is_none();
    if let Some(j) = spelling {
        kv.push(("respelled", j));
    }
    kv.push(("blocks", J::Arr(reports.iter().map(block).collect())));
    if !left.is_empty() {
        kv.push(("unchecked", J::Arr(left.iter().map(|b| s(&b.name)).collect())));
    }
    let named = |b: &Block| obj(vec![("id", s(&b.name)), ("rev", s(crate::edit::rev(b))), ("assume", J::Arr(b.assume.iter().map(|a| s(&a.0)).collect()))]);
    kv.push(("trusted", J::Arr(blocks.iter().filter(|b| b.trusted()).map(named).collect())));
    // Without a log nobody has vouched for the headers. With one, names are claims or certified.
    let issuer = logged.and_then(|l| l.log.issuer.as_ref());
    let headers = match (logged, issuer) {
        (None, _) => "headers-unlogged",
        (_, None) => "agent-names",
        _ => "key-issuer",
    };
    // That an instruction takes as long for one number as for another is up to the CPU.
    let timing = blocks.iter().any(|b| !b.secret.is_empty()).then_some("timing-independent-of-values");
    // The C ABI promises it. Only `rep` looks at it.
    let up = blocks.iter().any(|b| b.body.iter().any(|i| matches!(i.kind, Kind::Rep { .. }))).then_some("direction-flag-clear");
    let null = blocks.iter().any(|b| b.ins.iter().chain(&b.outs).any(|x| matches!(x.ty, Ty::Ptr(_)))).then_some("no-region-holds-address-0");
    let ghosts = blocks.iter().any(|b| regions(b).iter().any(|r| r.ghost)).then_some("c-passes-only-data-that-the-blocks-set-up");
    let port = if blocks.iter().any(|b| b.trusted()) { vec!["device-ports-may-be-used", "no-one-else-uses-the-device"] } else { vec![] };
    let cpus = [(Cpu::Avx2, "cpu-has-avx2"), (Cpu::Sha, "cpu-has-sha")].into_iter().filter(|(c, _)| blocks.iter().any(|b| b.cpu.is_some_and(|x| x.0 == *c))).map(|c| c.1);
    let served = sv.is_served().then_some("tenon-serve");
    kv.push(("solvers", J::Arr(sv.names().into_iter().map(s).collect())));
    kv.push(("assumed", J::Arr(TRUSTED_PARTS.into_iter().chain(timing).chain(up).chain(null).chain(ghosts).chain(cpus).chain(port).chain(served).chain([headers]).map(s).collect())));
    if let Some(i) = issuer {
        kv.push(("issuer", s(i)));
    }
    let json = obj(kv);
    Checked { ok, json, canonical, blocks, reports }
}
