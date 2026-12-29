//! Turns one claim into SMT-LIB text and asks Z3, and for `build` also Bitwuzla.
//!
//! TRUSTED, with the solvers themselves. Only the exact answer `unsat` counts as proof.
use crate::contract::Formula;
use crate::symex::Fact;
use crate::term::*;
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const Z3_VERSION: &str = "5.5.0";
/// How many places that moved bytes came from are looked at, for each question.
const MOVES: usize = 32;
/// Solver steps per question. Repeatable, unlike a time limit.
pub const RLIMIT: u64 = 20_000_000;
/// The budget of a first try with few facts.
const SHORT: u64 = 2_000_000;
/// Backstop for a hung solver. It can only turn an answer into "unknown".
const HANG: Duration = Duration::from_secs(60);
/// How long the server may take for an easy question, and to send or take what is ready.
const PROMPT: Duration = Duration::from_secs(2);
/// How often a waiting solver looks whether its answer is still needed.
const LOOK: Duration = Duration::from_millis(20);
pub const BITWUZLA_VERSION: &str = "0.11.1";
/// Bitwuzla has no step budget for this kind of question, so it gets limits in
/// milliseconds and megabytes. They too can only turn an answer into "unknown".
const SECOND_LIMITS: [&str; 4] = ["--time-limit-per", "30000", "--memory-limit", "4000"];

#[derive(Clone, PartialEq, Debug)]
pub enum Verdict {
    Proved,
    /// Not provable as asked, with values for the requested terms.
    Refuted(Vec<u64>),
    Unknown(String),
}

impl Verdict {
    /// The solver used up its steps. It would do so again.
    pub fn out_of_steps() -> Verdict {
        Verdict::Unknown("the step budget ran out".into())
    }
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
pub type Question = (String, Vec<String>);
pub type Answers = HashMap<Question, Verdict>;
pub struct Solver {
    path: String,
    /// Bitwuzla, if every answer needs its agreement.
    second: Option<String>,
    proc: Option<Proc>,
    /// By question and by the values asked for, which an answer carries.
    seen: Answers,
    /// What other solvers answered in the same check. Not asked again: a question is the whole
    /// text that the solver reads, so the same question has the same answer.
    pub before: Arc<Answers>,
    pub queries: usize,
    pub time: Duration,
    /// Changes the solver's choices, not what counts as a proof. For tests of how steady proofs are.
    pub seed: Option<u32>,
    /// Once this is true, there are no more answers. Like a time limit, it can only turn an
    /// answer into "unknown".
    pub halt: Option<Arc<AtomicBool>>,
    /// Where `tenon serve` listens, if it is asked before a solver of our own.
    server: Option<PathBuf>,
    line: Option<UnixStream>,
    /// How many answers the server had already.
    pub remembered: usize,
    /// The step budget of the next question.
    steps: u64,
}

fn find(name: &str, var: &str) -> Result<String, String> {
    let p = std::env::var(var).unwrap_or_else(|_| near(name));
    full(&p).ok_or_else(|| format!("cannot find `{p}` as a program; run tools/get-{name}.sh, or give its path in {var}"))
}
/// The full path of the file that would run under this name. The same name can mean
/// another file later, or in another directory.
fn full(name: &str) -> Option<String> {
    // SAFETY: the name ends in a zero byte and outlives the call.
    let may = |p: &CString| unsafe { libc::faccessat(libc::AT_FDCWD, p.as_ptr(), libc::X_OK, libc::AT_EACCESS) } == 0;
    let runs = |p: &PathBuf| p.is_file() && CString::new(p.as_os_str().as_bytes()).is_ok_and(|p| may(&p));
    let at = if name.contains('/') {
        name.into()
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?).map(|d| Path::new(".").join(d).join(name)).find(runs)?
    };
    std::path::absolute(at).ok()?.into_os_string().into_string().ok()
}
/// Beside this program or in the repository, else just the name.
fn near(name: &str) -> String {
    let mut spots = vec![format!("{}/tools/{name}", env!("CARGO_MANIFEST_DIR"))];
    if let Some(d) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name))) {
        spots.insert(0, d.display().to_string());
    }
    spots.into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or(name.into())
}
/// Refuse any version but the pinned one, which is word `nth` of what `--version` prints.
fn pinned(name: &str, path: &str, nth: usize, want: &str) -> Result<(), String> {
    let out = Command::new(path).arg("--version").output();
    let out = out.map_err(|e| format!("cannot run {name} at `{path}`: {e}; run tools/get-{}.sh", name.to_lowercase()))?;
    let v = String::from_utf8_lossy(&out.stdout).to_string();
    if v.split_whitespace().nth(nth) != Some(want) {
        return Err(format!("need {name} {want}, found `{}`; run tools/get-{}.sh", v.trim(), name.to_lowercase()));
    }
    Ok(())
}

impl Solver {
    pub fn new() -> Result<Solver, String> {
        let path = find("z3", "TENON_Z3")?;
        pinned("Z3", &path, 2, Z3_VERSION)?;
        Ok(Solver { path, second: None, proc: None, seen: HashMap::new(), before: Arc::default(), queries: 0, time: Duration::ZERO, seed: None, halt: None, server: None, line: None, remembered: 0, steps: RLIMIT })
    }
    /// Two solvers that must agree on every answer, for `build`.
    pub fn both() -> Result<Solver, String> {
        let path = find("bitwuzla", "TENON_BITWUZLA")?;
        pinned("Bitwuzla", &path, 0, BITWUZLA_VERSION)?;
        Ok(Solver { second: Some(path), ..Solver::new()? })
    }
    /// Ask the server of this user first, if one is running. Never for `build`.
    pub fn served(self) -> Solver {
        let server = crate::serve::place(self.path()).ok().filter(|_| self.second.is_none());
        let mut sv = Solver { server, ..self };
        // An easy question first. A server that is busy or stopped would only hold us up.
        let easy = (crate::serve::EASY.into(), vec![]);
        let fit = sv.ask_server(&easy, PROMPT) == Some(Verdict::Proved);
        (sv.remembered, sv.server) = (0, sv.server.filter(|_| fit));
        sv
    }
    pub fn path(&self) -> &Path {
        Path::new(&self.path)
    }
    pub fn is_served(&self) -> bool {
        self.server.is_some()
    }
    pub fn names(&self) -> Vec<String> {
        let second = self.second.iter().map(|_| format!("bitwuzla {BITWUZLA_VERSION}"));
        [format!("z3 {Z3_VERSION}")].into_iter().chain(second).collect()
    }
    /// A solver process of its own, so that one block's questions cannot affect another's answers.
    pub fn fresh(&self) -> Solver {
        let (seed, second) = (self.seed, self.second.clone());
        Solver { path: self.path.clone(), second, proc: None, seen: HashMap::new(), before: Arc::default(), queries: 0, time: Duration::ZERO, seed, halt: None, server: self.server.clone(), line: None, remembered: 0, steps: RLIMIT }
    }

    /// A `fresh` solver that also knows every answer so far.
    pub fn informed(&mut self) -> Solver {
        if !self.seen.is_empty() {
            Arc::make_mut(&mut self.before).extend(std::mem::take(&mut self.seen));
        }
        Solver { before: self.before.clone(), ..self.fresh() }
    }
    /// Add what `other` did to the numbers, and with `answers`, what it answered itself.
    pub fn learn(&mut self, other: Solver, answers: bool) {
        self.queries += other.queries;
        self.time += other.time;
        self.remembered += other.remembered;
        if answers {
            self.seen.extend(other.seen);
        }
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
        let halt = self.halt.clone();
        let halted = || halt.as_ref().is_some_and(|h| h.load(Ordering::Relaxed));
        if halted() {
            return Err("no longer needed".into());
        }
        let p = self.start()?;
        let sent = p.to.write_all(text.as_bytes()).and_then(|_| p.to.write_all(b"(echo \"--\")\n"));
        if sent.and_then(|_| p.to.flush()).is_err() {
            self.proc = None;
            return Err("the solver stopped".into());
        }
        let end = Instant::now() + HANG;
        let mut lines = vec![];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match p.from.recv_timeout(if halt.is_some() { left.min(LOOK) } else { left }) {
                Ok(l) if l == "--" => return Ok(lines),
                Ok(l) => lines.push(l),
                Err(RecvTimeoutError::Timeout) if !halted() && Instant::now() < end => {}
                Err(_) => {
                    self.proc = None;
                    return Err("the solver stopped or hung".into());
                }
            }
        }
    }

    /// Can `goals` (a conjunction of terms) all be true?
    pub fn sat(&mut self, asserts: &[T], show: &[T]) -> Verdict {
        let mut memo = words(asserts, show);
        let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| subst(*t, &mut memo)).collect::<Vec<T>>());
        if asserts.iter().any(|a| as_bool(*a) == Some(false)) {
            return Verdict::Proved;
        }
        let (mut text, names) = smt(&asserts, &show, self.steps);
        if let Some(n) = self.seed {
            let set = format!("(reset)\n(set-option :smt.random_seed {n})\n(set-option :sat.random_seed {n})\n");
            text = text.replacen("(reset)\n", &set, 1);
        }
        let key = (text, names);
        if let Some(v) = self.seen.get(&key) {
            return v.clone();
        }
        match self.before.get(&key) {
            None => {}
            Some(Verdict::Proved) => return Verdict::Proved,
            Some(_) => return Verdict::Unknown("not proved before".into()),
        }
        let t = Instant::now();
        self.queries += 1;
        let mut v = self.ask_server(&key, HANG).unwrap_or_else(|| self.ask(&key.0, &key.1));
        if let (Some(b), false) = (&self.second, matches!(v, Verdict::Unknown(_))) {
            let want = if v == Verdict::Proved { "unsat" } else { "sat" };
            let got = ask_second(b, &key.0);
            if got != want {
                v = Verdict::Unknown(format!("the solvers do not agree: Z3 says {want}, Bitwuzla says {got}"));
            }
        }
        self.time += t.elapsed();
        self.seen.insert(key, v.clone());
        v
    }
    /// Nothing if there is no server or it fails. Then a solver of our own answers, also from now on.
    fn ask_server(&mut self, q: &Question, wait: Duration) -> Option<Verdict> {
        let server = self.server.take()?;
        let mut line = self.line.take().or_else(|| UnixStream::connect(&server).ok())?;
        line.set_write_timeout(Some(PROMPT)).ok()?;
        line.write_all(&crate::serve::question(&q.0, &q.1)).ok()?;
        let end = Instant::now() + wait;
        line.set_read_timeout(Some(LOOK)).ok()?;
        let mut first = [0];
        while let Err(e) = line.read_exact(&mut first) {
            if self.halt.as_ref().is_some_and(|h| h.load(Ordering::Relaxed)) {
                return Some(Verdict::Unknown("no longer needed".into()));
            }
            if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) || Instant::now() > end {
                return None;
            }
        }
        line.set_read_timeout(Some(PROMPT)).ok()?;
        let (v, known) = crate::serve::answered(&mut first.chain(&mut line), q.1.len()).ok()?;
        self.remembered += known as usize;
        (self.server, self.line) = (Some(server), Some(line));
        Some(v)
    }
    /// Ask a solver of our own.
    pub fn ask(&mut self, text: &str, names: &[String]) -> Verdict {
        let lines = match self.talk(text) {
            Ok(l) => l,
            Err(e) => return Verdict::Unknown(e),
        };
        match lines.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
            ["unsat"] => return Verdict::Proved,
            ["sat"] => {}
            ["unknown"] => return Verdict::out_of_steps(),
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
        // By what was written first: after a copy, going by what was read asks about twice as many bytes.
        let written = self.prove_written(facts, l0, goal, cands);
        // If one of those bytes fails, the bytes read cannot help. The values of `bsf` still could.
        let more = written.is_none() || facts.iter().any(|f| f.small.is_some());
        if written == Some(true) || more && self.prove_cases(facts, l0, goal, cands) {
            return Verdict::Proved;
        }
        // Fewer facts never prove more, but they can be the easier question.
        let all = self.prove_at(facts, l0, goal, cands, show, Use::All);
        if all == Verdict::out_of_steps() && self.prove_at(facts, l0, goal, cands, &[], Use::Own) == Verdict::Proved {
            return Verdict::Proved;
        }
        all
    }

    /// For one place at a time: a short try with few facts, then all facts, then few again with the whole budget: neither
    /// question is always the easier one. Fewer facts never prove more.
    fn prove_few_first(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T]) -> Verdict {
        self.steps = SHORT;
        let short = self.prove_at(facts, l0, goal, cands, &[], Use::Own);
        self.steps = RLIMIT;
        if short == Verdict::Proved {
            return short;
        }
        let all = self.prove_at(facts, l0, goal, cands, &[], Use::All);
        let again = [&short, &all].iter().all(|v| **v == Verdict::out_of_steps());
        if again && self.prove_at(facts, l0, goal, cands, &[], Use::Own) == Verdict::Proved {
            return Verdict::Proved;
        }
        all
    }

    /// A claim after 16 bytes at a time were read, in pieces: the solver runs out of its
    /// budget when it has to find these cases itself.
    fn prove_cases(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T]) -> bool {
        let usable = |f: &&Fact| !(l0 && f.mem);
        let small = facts.iter().filter(usable).rev().filter_map(|f| f.small).find(|s| mentions(goal.m, s.0));
        let runs = if goal.vars.len() == 1 && facts.iter().any(|f| f.vector) { runs(cands) } else { vec![] };
        let many = runs.iter().map(|r| r.len()).sum::<usize>() > 16;
        if many || small.is_some() && !runs.is_empty() {
            // Each element of the runs that were read, then all others. Where `inside`
            // is false, `t` is in none of the runs, also past 2^64.
            let t = var(64);
            let g = goal.at(&[t]);
            let inside = runs.iter().fold(bool(false), |any, r| disj(any, ult(sub(t, r[0]), b64(r.len() as u64))));
            let rest = Formula { vars: vec![t], m: disj(inside, g.m), idx: g.idx };
            // What was read there says nothing about other places. Fewer facts never prove more.
            let few: Vec<Fact> = facts.iter().filter(|f| !f.vector).cloned().collect();
            let mut ask = |facts: &[Fact], g: &Formula| self.prove_at(facts, l0, g, cands, &[], Use::All) == Verdict::Proved;
            // Most claims that fail do so here, and this is one question instead of one for each byte.
            return (ask(&few, &rest) || ask(facts, &rest)) && runs.concat().iter().all(|j| ask(facts, &goal.at(&[*j])));
        }
        // Each value of a number that `bsf` found. The fact says that it is below `n`.
        let Some((r, n)) = small else { return false };
        (0..n).all(|k| {
            let mut to = HashMap::from([(r, bv(width(r), k as u64))]);
            let mut put = |t: T| subst(t, &mut to);
            let mut with = |f: &Formula| Formula { vars: f.vars.clone(), m: put(f.m), idx: f.idx.iter().map(|i| put(*i)).collect() };
            let goal = with(goal);
            let facts: Vec<Fact> = facts.iter().filter(usable).map(|f| Fact { f: with(&f.f), small: None, ..f.clone() }).collect();
            let cands: Vec<T> = cands.iter().map(|c| put(*c)).collect();
            facts.iter().any(|f| as_bool(f.f.m) == Some(false)) || self.prove_at(&facts, l0, &goal, &cands, &[], Use::All) == Verdict::Proved
        })
    }

    /// A claim about every element, right after bytes were written in one or two runs: ask
    /// for each written byte alone, then for all other places. The solver runs
    /// out of its budget when it has to find these cases itself. `Some(false)` if one of the
    /// written bytes fails, `None` if this way does not fit or does not decide the claim.
    fn prove_written(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T]) -> Option<bool> {
        if goal.vars.len() != 1 {
            return None;
        }
        let t = var(64);
        let g = goal.at(&[t]);
        let mut read = vec![];
        reads_at(g.m, t, &mut HashSet::new(), &mut read);
        // Where the writes went, the newest first.
        let mut at: Vec<T> = vec![];
        for (_, _, stores) in &read {
            for j in stores {
                if !at.contains(j) {
                    at.push(*j);
                }
            }
        }
        let runs = side_by_side(&at);
        if at.len() < 8 && runs.len() != 2 || runs.len() > 2 {
            return None;
        }
        let mut ask = |g: &Formula| self.prove_few_first(facts, l0, g, cands) == Verdict::Proved;
        // A run is every number from its first to first + len - 1, also past 2^64. So where
        // `inside` is false, `t` is in none of the runs before, and no read sees their writes.
        let mut inside = bool(false);
        let mut past: Vec<T> = vec![];
        let mut left = vec![];
        for run in &runs {
            left.push(Formula { vars: vec![t], m: disj(inside, without(g.m, t, &read, &past)), idx: g.idx.clone() });
            inside = disj(inside, ult(sub(t, run[0]), b64(run.len() as u64)));
            past.extend(run);
        }
        // All other places first: one question, and most claims that fail do so here.
        let rest = Formula { vars: vec![t], m: disj(inside, without(g.m, t, &read, &past)), idx: g.idx };
        if !ask(&rest) {
            return None;
        }
        Some(runs.iter().zip(&left).all(|(run, now)| run.iter().all(|j| ask(&now.at(&[*j])))))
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
        if again && self.prove_at(facts, false, goal, cands, &[], Use::Shifted) == Verdict::Proved {
            return Verdict::Proved;
        }
        v
    }

    fn prove_at(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T], pick: Use) -> Verdict {
        let fresh: Vec<T> = goal.vars.iter().map(|_| var(64)).collect();
        let g = goal.at(&fresh);
        if as_bool(g.m) == Some(true) {
            return Verdict::Proved;
        }
        // After `rep movsb`, byte `i` is what byte `i + k` was, so facts are needed there too.
        let from = reads(g.m).into_iter().filter(|r| fresh.iter().any(|i| counts_from(*r, *i))).take(MOVES);
        let from: Vec<T> = from.collect();
        // Of the bytes that were loaded, a claim needs only those that it speaks of, and what is known where they were.
        let loaded = |f: &Fact| match node(f.f.m) {
            N::Eq(a, b) if f.mem && f.f.vars.is_empty() => [a, b].into_iter().find(|v| matches!(node(*v), N::Var(..))),
            _ => None,
        };
        let facts: Vec<&Fact> = facts.iter().filter(|f| !(l0 && f.mem)).collect();
        let (facts, about): (Vec<&Fact>, Vec<T>) = if pick == Use::Own {
            let kept: Vec<&Fact> = facts.into_iter().filter(|f| loaded(f).is_none_or(|v| mentions(g.m, v))).collect();
            let about = kept.iter().filter(|f| loaded(f).is_some()).map(|f| f.f.m).chain([g.m]).collect();
            (kept, about)
        } else {
            (facts, vec![g.m])
        };
        let mut at: Vec<T> = vec![];
        let ground = facts.iter().filter(|f| f.f.vars.is_empty()).flat_map(|f| &f.f.idx);
        let own: Vec<T> = if pick == Use::Own { about.iter().flat_map(|t| reads(*t)).take(MOVES).collect() } else { vec![] };
        let cands = if pick == Use::Own { &own } else { cands };
        for t in fresh.iter().chain(&g.idx).chain(&from).chain(cands).chain(ground) {
            if !at.contains(t) {
                at.push(*t);
            }
        }
        // A promise from a callee can lead to elements that only another promise
        // describes, so those are followed a few steps.
        let rounds = if facts.iter().any(|f| !f.views.is_empty() && !f.f.vars.is_empty()) { 3 } else { 1 };
        let mut asserts = vec![];
        // Those that speak of the goal's memory, or come from facts without `forall`.
        let mut near = vec![];
        let ours: HashSet<T> = about.iter().flat_map(|t| arrays(*t)).collect();
        for _ in 0..rounds {
            let mut met = vec![];
            for f in &facts {
                let mut here = at.clone();
                let moved = if pick == Use::Shifted { shifts(&f.f) } else { vec![] };
                let moved = moved.iter().flat_map(|k| fresh.iter().map(|t| sub(*t, *k)));
                for t in f.views.iter().flat_map(|v| at.iter().map(|t| v.inward(*t))).chain(moved) {
                    if !here.contains(&t) {
                        here.push(t);
                    }
                }
                for p in tuples(&here, f.f.vars.len()) {
                    let x = f.f.at(&p);
                    if pick == Use::Own && !p.is_empty() && !arrays(x.m).is_subset(&ours) {
                        continue;
                    }
                    if as_bool(x.m) != Some(true) && !asserts.contains(&x.m) {
                        asserts.push(x.m);
                        if f.f.vars.is_empty() || !ours.is_disjoint(&arrays(x.m)) {
                            near.push(x.m);
                        }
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
        near.push(not(g.m));
        asserts.push(not(g.m));
        // Most proofs need one step of a sequence, but eight steps for each byte are common too.
        for steps in [1, 8] {
            for few in [true, false] {
                let facts = if few { &near } else { &asserts };
                let (facts, more) = with_steps(facts, steps);
                let last = !few && (steps == 8 || !more);
                if last {
                    return self.sat(&facts, show);
                }
                // The far facts can use up the budget. Fewer facts never prove more.
                if (few && near.len() < asserts.len() || !few) && self.sat(&facts, &[]) == Verdict::Proved {
                    return Verdict::Proved;
                }
            }
        }
        unreachable!()
    }
}

/// Which facts with `forall` a question gets, and at which indexes.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// All of them, at every index in play.
    All,
    /// Also where a fact such as `buf[i + 1] == old buf[i]` speaks of the goal's elements.
    Shifted,
    /// Only those about the memory that the goal reads, where the goal reads it.
    Own,
}

/// The places in runs in which each is one more than the place before. `at` starts with the newest write.
/// Runs come by their oldest write, the newest first: one late write can lie beside a run that is older than the other.
fn side_by_side(at: &[T]) -> Vec<Vec<T>> {
    let mut all: Vec<(usize, i64, T)> = vec![];
    for j in at {
        let (base, k) = base_plus(*j);
        all.push((at.iter().position(|x| base_plus(*x).0 == base).unwrap(), k as i64, *j));
    }
    all.sort_by_key(|x| (x.0, x.1));
    let mut runs: Vec<Vec<T>> = vec![];
    for (k, x) in all.iter().enumerate() {
        match runs.last_mut() {
            Some(r) if (all[k - 1].0, all[k - 1].1.wrapping_add(1)) == (x.0, x.1) => r.push(x.2),
            _ => runs.push(vec![x.2]),
        }
    }
    runs.sort_by_key(|r| at.iter().rposition(|j| r.contains(j)));
    runs
}

/// `g` at a place `t` that is none of `past`: each of these reads without the writes that went there.
fn without(g: T, t: T, read: &[(T, T, Vec<T>)], past: &[T]) -> T {
    let mut to = HashMap::new();
    for (r, below, _) in read {
        let N::Sel(mut m, _) = node(*r) else { unreachable!() };
        let mut kept = vec![];
        while let (true, N::Store(b, j, v)) = (m != *below, node(m)) {
            if !past.contains(&j) {
                kept.push((j, v));
            }
            m = b;
        }
        to.insert(*r, sel(kept.into_iter().rev().fold(m, |m, (j, v)| store(m, j, v)), t));
    }
    subst(g, &mut to)
}

/// Is `t` the number `i` with others added or taken away?
fn counts_from(t: T, i: T) -> bool {
    t == i
        || match node(t) {
            N::Add(a, b) => counts_from(a, i) || counts_from(b, i),
            N::Sub(a, _) => counts_from(a, i),
            _ => false,
        }
}
/// The pieces of the list, of 8 terms or more, in which each term is one more than the term before.
fn runs(all: &[T]) -> Vec<Vec<T>> {
    let mut out: Vec<Vec<T>> = vec![];
    for t in all {
        match out.last_mut() {
            Some(r) if *t == add(r[0], b64(r.len() as u64)) => r.push(*t),
            _ => out.push(vec![*t]),
        }
    }
    out.retain(|r| r.len() >= 8);
    out
}
fn mentions(t: T, x: T) -> bool {
    let (mut todo, mut seen) = (vec![t], HashSet::new());
    while let Some(t) = todo.pop() {
        if t == x {
            return true;
        }
        if seen.insert(t) {
            todo.extend(kids(node(t)));
        }
    }
    false
}
/// The byte offsets that a term reads.
fn reads(t: T) -> Vec<T> {
    let (mut todo, mut seen, mut out) = (vec![t], HashSet::new(), vec![]);
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            out.extend(if let N::Sel(_, i) = node(t) { Some(i) } else { None });
            todo.extend(kids(node(t)));
        }
    }
    out
}
/// The memory variables in a term.
fn arrays(t: T) -> HashSet<T> {
    let (mut todo, mut seen, mut out) = (vec![t], HashSet::new(), HashSet::new());
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            if let N::ArrVar(_) = node(t) {
                out.insert(t);
            }
            todo.extend(kids(node(t)));
        }
    }
    out
}

/// Memory that the question reads only at fixed places, such as a region of two words,
/// is no more than a few free numbers. For each byte read there, the same byte of a
/// 64-bit variable for its word. Other arrays are left out: their bytes can be one and the same.
fn words(asserts: &[T], show: &[T]) -> HashMap<T, T> {
    let mut todo: Vec<T> = asserts.iter().chain(show).copied().collect();
    let mut seen = HashSet::new();
    let mut fixed: Vec<(T, T, u64)> = vec![];
    let mut other = HashSet::new();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        match node(t) {
            N::Sel(a, i) if as_const(i).is_some() && matches!(node(a), N::ArrVar(_)) => {
                fixed.push((t, a, as_const(i).unwrap()));
            }
            // Reached on its own, so by some other use than the one above.
            N::ArrVar(_) => {
                other.insert(t);
            }
            n => todo.extend(kids(n)),
        }
    }
    let mut word = HashMap::new();
    let mut out = HashMap::new();
    for (t, a, i) in fixed.into_iter().filter(|f| !other.contains(&f.1)) {
        let w = *word.entry((a, i / 8)).or_insert_with(|| var(64));
        let k = 8 * (i % 8) as u8;
        out.insert(t, ext(k + 7, k, w));
    }
    out
}

/// The whole answer of Bitwuzla to the question that Z3 got, or what went wrong.
fn ask_second(path: &str, text: &str) -> String {
    let Some((_, q)) = text.split_once("(set-logic") else { return "nothing".into() };
    let run = || -> std::io::Result<String> {
        let mut c = Command::new(path)
            .args(SECOND_LIMITS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        // It reads everything before it answers, so this cannot block both sides.
        let sent = c.stdin.take().unwrap().write_all(format!("(set-logic{q}").as_bytes());
        let out = c.wait_with_output()?;
        sent?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    match run() {
        Ok(a) if a.is_empty() => "nothing".into(),
        Ok(a) => a,
        Err(e) => e.to_string(),
    }
}

/// The facts, and what the definitions of their sequences say about each element in them, up
/// to `steps` elements back. Also whether more steps would add anything.
fn with_steps(facts: &[T], steps: usize) -> (Vec<T>, bool) {
    const MOST: usize = 400;
    let mut out = facts.to_vec();
    let mut seen = HashSet::new();
    let mut from = 0;
    for _ in 0..steps {
        let found = elements(&out[from..], &mut seen);
        from = out.len();
        out.extend(found.into_iter().take(MOST).map(unfold).filter(|t| as_bool(*t) != Some(true)));
    }
    let more = !elements(&out[from..], &mut seen).is_empty();
    (out, more)
}
/// Elements of sequences in these terms, apart from those already seen.
fn elements(terms: &[T], seen: &mut HashSet<T>) -> Vec<T> {
    let mut todo: Vec<T> = terms.iter().rev().copied().collect();
    let mut out = vec![];
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            if let N::Seq(..) = node(t) {
                out.push(t);
            }
            todo.extend(kids(node(t)));
        }
    }
    out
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

/// Every read of written memory at exactly `i`: the read, the memory below all
/// the writes, and where they went.
fn reads_at(t: T, i: T, seen: &mut HashSet<T>, out: &mut Vec<(T, T, Vec<T>)>) {
    if !seen.insert(t) {
        return;
    }
    if let N::Sel(mut m, k) = node(t) {
        let mut stores = vec![];
        while let (true, N::Store(below, j, _)) = (k == i, node(m)) {
            stores.push(j);
            m = below;
        }
        if !stores.is_empty() {
            out.push((t, m, stores));
        }
    }
    for k in kids(node(t)) {
        reads_at(k, i, seen, out);
    }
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
    seqs: Vec<u32>,
}
impl Printer {
    /// A sequence is a function that nothing is known about, apart from what `unfold` says.
    fn sequence(&mut self, d: u32) -> usize {
        self.seqs.iter().position(|x| *x == d).unwrap_or_else(|| {
            self.text += &format!("(declare-fun s{} ((_ BitVec 64)) (_ BitVec 64))\n", self.seqs.len());
            self.seqs.push(d);
            self.seqs.len() - 1
        })
    }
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
                    N::Lshr(..) => "bvlshr".into(),
                    N::Seq(d, _) => format!("s{}", self.sequence(d)),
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

pub fn smt(asserts: &[T], show: &[T], steps: u64) -> (String, Vec<String>) {
    let mut p = Printer { ids: HashMap::new(), text: String::new(), arrays: false, seqs: vec![] };
    let names: Vec<String> = asserts.iter().map(|a| p.put(*a)).collect();
    let shown = show.iter().map(|a| p.put(*a)).collect();
    let logic = match (p.arrays, p.seqs.is_empty()) {
        (true, true) => "QF_ABV",
        (false, true) => "QF_BV",
        (true, false) => "QF_AUFBV",
        (false, false) => "QF_UFBV",
    };
    let mut s = format!("(reset)\n(set-option :rlimit {steps})\n(set-logic {logic})\n{}", p.text);
    for n in names {
        s += &format!("(assert {n})\n");
    }
    (s + "(check-sat)\n", shown)
}
