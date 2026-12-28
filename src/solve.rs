//! Turns one claim into SMT-LIB text and asks Z3.
//!
//! TRUSTED, with Z3 itself. Only the exact answer `unsat` counts as proof.
use crate::contract::Formula;
use crate::symex::Fact;
use crate::term::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const Z3_VERSION: &str = "5.5.0";
/// Solver steps per question. Repeatable, unlike a time limit.
pub const RLIMIT: u64 = 20_000_000;
/// Backstop for a hung solver. It can only turn an answer into "unknown".
const HANG: Duration = Duration::from_secs(60);

#[derive(Clone, PartialEq, Debug)]
pub enum Verdict {
    Proved,
    /// Not provable as asked, with values for the requested terms.
    Refuted(Vec<u64>),
    Unknown(String),
}

struct Proc {
    child: Child,
    to: ChildStdin,
    from: Receiver<String>,
}
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub struct Solver {
    path: String,
    proc: Option<Proc>,
    /// By question and by the values asked for, which an answer carries.
    seen: HashMap<(String, Vec<String>), Verdict>,
    pub queries: usize,
    pub time: Duration,
    /// Changes the solver's choices, not what counts as a proof. For tests of how steady proofs are.
    pub seed: Option<u32>,
}

fn find_z3() -> String {
    if let Ok(p) = std::env::var("TENON_Z3") {
        return p;
    }
    let mut spots = vec![concat!(env!("CARGO_MANIFEST_DIR"), "/tools/z3").to_string()];
    if let Some(d) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("z3"))) {
        spots.insert(0, d.display().to_string());
    }
    spots.into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or("z3".into())
}

impl Solver {
    pub fn new() -> Result<Solver, String> {
        let path = find_z3();
        let out = Command::new(&path).arg("--version").output();
        let out = out.map_err(|e| format!("cannot run Z3 at `{path}`: {e}; run tools/get-z3.sh"))?;
        let v = String::from_utf8_lossy(&out.stdout).to_string();
        if v.split_whitespace().nth(2) != Some(Z3_VERSION) {
            return Err(format!("need Z3 {Z3_VERSION}, found `{}`; run tools/get-z3.sh", v.trim()));
        }
        Ok(Solver { path, proc: None, seen: HashMap::new(), queries: 0, time: Duration::ZERO, seed: None })
    }
    /// A solver process of its own, so that one block's questions cannot affect another's answers.
    pub fn fresh(&self) -> Solver {
        let seed = self.seed;
        Solver { path: self.path.clone(), proc: None, seen: HashMap::new(), queries: 0, time: Duration::ZERO, seed }
    }

    /// End the solver process. The next question starts another.
    pub fn stop(&mut self) {
        self.proc = None;
    }

    fn start(&mut self) -> Result<&mut Proc, String> {
        if self.proc.is_none() {
            let mut child = Command::new(&self.path)
                .args(["-in", "-smt2"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            let (to, out) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
            let (tx, from) = channel();
            std::thread::spawn(move || {
                for l in BufReader::new(out).lines().map_while(Result::ok) {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
            });
            self.proc = Some(Proc { child, to, from });
        }
        Ok(self.proc.as_mut().unwrap())
    }

    /// Send text, return the lines printed before the marker.
    fn talk(&mut self, text: &str) -> Result<Vec<String>, String> {
        let p = self.start()?;
        let sent = p.to.write_all(text.as_bytes()).and_then(|_| p.to.write_all(b"(echo \"--\")\n"));
        if sent.and_then(|_| p.to.flush()).is_err() {
            self.proc = None;
            return Err("the solver stopped".into());
        }
        let end = Instant::now() + HANG;
        let mut lines = vec![];
        loop {
            match p.from.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(l) if l == "--" => return Ok(lines),
                Ok(l) => lines.push(l),
                Err(_) => {
                    self.proc = None;
                    return Err("the solver stopped or hung".into());
                }
            }
        }
    }

    /// Can `goals` (a conjunction of terms) all be true?
    pub fn sat(&mut self, asserts: &[T], show: &[T]) -> Verdict {
        if asserts.iter().any(|a| as_bool(*a) == Some(false)) {
            return Verdict::Proved;
        }
        let (mut text, names) = smt(asserts, show);
        if let Some(n) = self.seed {
            let set = format!("(reset)\n(set-option :smt.random_seed {n})\n(set-option :sat.random_seed {n})\n");
            text = text.replacen("(reset)\n", &set, 1);
        }
        let key = (text, names);
        if let Some(v) = self.seen.get(&key) {
            return v.clone();
        }
        let t = Instant::now();
        self.queries += 1;
        let v = self.ask(&key.0, &key.1);
        self.time += t.elapsed();
        self.seen.insert(key, v.clone());
        v
    }
    fn ask(&mut self, text: &str, names: &[String]) -> Verdict {
        let lines = match self.talk(text) {
            Ok(l) => l,
            Err(e) => return Verdict::Unknown(e),
        };
        match lines.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
            ["unsat"] => return Verdict::Proved,
            ["sat"] => {}
            ["unknown"] => return Verdict::Unknown("the step budget ran out".into()),
            _ => return Verdict::Unknown(format!("unexpected solver output: {}", lines.join(" "))),
        }
        let mut vals = vec![];
        for n in names {
            // Answer looks like ((n12 #x000000000000000a)); for a constant, both parts are numbers.
            let l = match self.talk(&format!("(get-value ({n}))\n")) {
                Ok(l) => l.join(" "),
                Err(e) => return Verdict::Unknown(e),
            };
            let v = l.rsplit_once('#').map(|x| x.1).and_then(|v| {
                let v = v.trim_end_matches(')');
                u64::from_str_radix(&v[1..], if v.starts_with('x') { 16 } else { 2 }).ok()
            });
            match v {
                Some(v) => vals.push(v),
                None => return Verdict::Unknown(format!("unexpected solver output: {l}")),
            }
        }
        Verdict::Refuted(vals)
    }

    /// Do the facts imply the goal? Facts with `forall` are used only at the
    /// indexes in play, which can miss a proof but never invent one.
    pub fn prove(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Verdict {
        self.prove_at(facts, l0, goal, cands, show, false)
    }

    /// `prove`, but a goal about numbers alone is first tried without the facts
    /// about memory, which can use up the budget. Fewer facts never prove more.
    pub fn prove_numbers(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Verdict {
        let apart = !l0 && !reads_memory(goal.m) && facts.iter().any(|f| f.mem);
        if apart && self.prove(facts, true, goal, cands, &[]) == Verdict::Proved {
            return Verdict::Proved;
        }
        self.prove(facts, l0, goal, cands, show)
    }

    /// `prove`, and if that fails, once more with facts such as
    /// `buf[i + 1] == old buf[i]` also used where they speak of the goal's elements.
    pub fn prove_shifted(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> Verdict {
        let v = self.prove(facts, false, goal, cands, &[]);
        let again = v != Verdict::Proved && facts.iter().any(|f| !shifts(&f.f).is_empty());
        if again && self.prove_at(facts, false, goal, cands, &[], true) == Verdict::Proved {
            return Verdict::Proved;
        }
        v
    }

    fn prove_at(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T], shifted: bool) -> Verdict {
        let fresh: Vec<T> = goal.vars.iter().map(|_| var(64)).collect();
        let g = goal.at(&fresh);
        if as_bool(g.m) == Some(true) {
            return Verdict::Proved;
        }
        let facts: Vec<&Fact> = facts.iter().filter(|f| !(l0 && f.mem)).collect();
        let mut at: Vec<T> = vec![];
        let ground = facts.iter().filter(|f| f.f.vars.is_empty()).flat_map(|f| &f.f.idx);
        for t in fresh.iter().chain(&g.idx).chain(cands).chain(ground) {
            if !at.contains(t) {
                at.push(*t);
            }
        }
        // A promise from a callee can lead to elements that only another promise
        // describes, so those are followed a few steps.
        let rounds = if facts.iter().any(|f| !f.views.is_empty() && !f.f.vars.is_empty()) { 3 } else { 1 };
        let mut asserts = vec![];
        for _ in 0..rounds {
            let mut met = vec![];
            for f in &facts {
                let mut here = at.clone();
                let moved = if shifted { shifts(&f.f) } else { vec![] };
                let moved = moved.iter().flat_map(|k| fresh.iter().map(|t| sub(*t, *k)));
                for t in f.views.iter().flat_map(|v| at.iter().map(|t| v.inward(*t))).chain(moved) {
                    if !here.contains(&t) {
                        here.push(t);
                    }
                }
                for p in tuples(&here, f.f.vars.len()) {
                    let x = f.f.at(&p);
                    if as_bool(x.m) != Some(true) && !asserts.contains(&x.m) {
                        asserts.push(x.m);
                    }
                    if !f.views.is_empty() {
                        met.extend(x.idx);
                    }
                }
            }
            met.retain(|t| !at.contains(t));
            for t in met {
                if at.len() < 48 && !at.contains(&t) {
                    at.push(t);
                }
            }
        }
        asserts.push(not(g.m));
        self.sat(&asserts, show)
    }
}

/// For a formula with one variable `i`: the `k` of each element index `i + k`, except 0.
fn shifts(f: &Formula) -> Vec<T> {
    let [i] = f.vars[..] else { return vec![] };
    let mut out = vec![];
    for ix in &f.idx {
        let k = subst(*ix, &mut HashMap::from([(i, b64(0))]));
        if as_const(k) != Some(0) && add(i, k) == *ix && !out.contains(&k) {
            out.push(k);
        }
    }
    out
}

fn tuples(at: &[T], n: usize) -> Vec<Vec<T>> {
    let mut out = vec![vec![]];
    for _ in 0..n {
        out = out.iter().flat_map(|p| at.iter().map(move |a| [&p[..], &[*a]].concat())).take(4096).collect();
    }
    out
}

/// Names are given in order of first use, so equal questions are equal text.
struct Printer {
    ids: HashMap<T, String>,
    text: String,
    arrays: bool,
}
impl Printer {
    fn put(&mut self, t: T) -> String {
        if let Some(s) = self.ids.get(&t) {
            return s.clone();
        }
        let n = node(t);
        let k: Vec<String> = kids(n).into_iter().map(|x| self.put(x)).collect();
        let name = format!("n{}", self.ids.len());
        let (sort, body) = match n {
            N::Bool(b) => return b.to_string(),
            N::Bv(w, v) => {
                let (hex, bin) = (w as usize / 4, w as usize);
                return if w % 4 == 0 { format!("#x{v:0>hex$x}") } else { format!("#b{v:0>bin$b}") };
            }
            N::Var(w, _) => (format!("(_ BitVec {w})"), None),
            N::ArrVar(_) => (ARR.into(), None),
            _ => {
                let args = k.join(" ");
                let op = match n {
                    N::Add(..) => "bvadd".into(),
                    N::Sub(..) => "bvsub".into(),
                    N::Mul(..) => "bvmul".into(),
                    N::And(..) => "bvand".into(),
                    N::Or(..) => "bvor".into(),
                    N::Xor(..) => "bvxor".into(),
                    N::MulOk(..) => "bvumulo".into(),
                    N::SmulOk(..) => "bvsmulo".into(),
                    N::Eq(..) => "=".into(),
                    N::Ult(..) => "bvult".into(),
                    N::Not(_) => "not".into(),
                    N::Conj(..) => "and".into(),
                    N::Disj(..) => "or".into(),
                    N::Ext(h, l, _) => format!("(_ extract {h} {l})"),
                    N::Cat(..) => "concat".into(),
                    N::Zx(w, a) => format!("(_ zero_extend {})", w - width(a)),
                    N::Sx(w, a) => format!("(_ sign_extend {})", w - width(a)),
                    N::Ite(..) => "ite".into(),
                    N::Store(..) => "store".into(),
                    N::Sel(..) => "select".into(),
                    N::MulHigh(..) => String::new(),
                    _ => unreachable!(),
                };
                let wide = |x: &String| format!("((_ zero_extend 64) {x})");
                let e = match n {
                    N::MulOk(..) | N::SmulOk(..) => format!("(not ({op} {args}))"),
                    N::MulHigh(..) => format!("((_ extract 127 64) (bvmul {} {}))", wide(&k[0]), wide(&k[1])),
                    _ => format!("({op} {args})"),
                };
                let sort = match n {
                    N::Store(..) => ARR.into(),
                    N::MulOk(..) | N::SmulOk(..) | N::Eq(..) | N::Ult(..) => "Bool".into(),
                    N::Not(_) | N::Conj(..) | N::Disj(..) => "Bool".into(),
                    _ => format!("(_ BitVec {})", width(t)),
                };
                (sort, Some(e))
            }
        };
        self.arrays |= matches!(n, N::ArrVar(_));
        self.text += &match body {
            None => format!("(declare-const {name} {sort})\n"),
            Some(e) => format!("(define-fun {name} () {sort} {e})\n"),
        };
        self.ids.insert(t, name.clone());
        name
    }
}
const ARR: &str = "(Array (_ BitVec 64) (_ BitVec 8))";

pub fn smt(asserts: &[T], show: &[T]) -> (String, Vec<String>) {
    let mut p = Printer { ids: HashMap::new(), text: String::new(), arrays: false };
    let names: Vec<String> = asserts.iter().map(|a| p.put(*a)).collect();
    let shown = show.iter().map(|a| p.put(*a)).collect();
    let logic = if p.arrays { "QF_ABV" } else { "QF_BV" };
    let mut s = format!("(reset)\n(set-option :rlimit {RLIMIT})\n(set-logic {logic})\n{}", p.text);
    for n in names {
        s += &format!("(assert {n})\n");
    }
    (s + "(check-sat)\n", shown)
}
