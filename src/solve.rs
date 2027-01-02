//! Turns one claim into SMT-LIB text and asks Z3, and for `build` also Bitwuzla.
//!
//! TRUSTED, with the solvers themselves. Only the exact answer `unsat` counts as proof.
use crate::algebra::{one_form, Ring};
use crate::bits::Bits;
use crate::contract::Formula;
use crate::long::*;
use crate::symex::{element_at, Fact};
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
/// The longest question. The budget does not count the time to read one: 8 MB took minutes, and gave no answer.
const LARGEST: usize = 2_000_000;
/// Where the solver has no answer to a question as long as this, the next one about the same claim can take minutes.
const LARGE: usize = 100_000;
/// More remainders of long numbers than this mostly use up the budget.
const RESTS: usize = 2;
/// The same for remainders of sums of numbers that are no products.
const SUMS: usize = 6;
/// A sequence that ends after so many steps is written out.
const FEW: u64 = 4;
/// Claims with more parts than this are taken apart by `swept` first.
const SWEEP: usize = 50;
/// For questions that are easy or else of no use.
const QUICK: u64 = 300_000;
/// The budget of a first try with few facts.
const SHORT: u64 = 2_000_000;
/// The budget of each question while repairs are compared. Not `SHORT`, whose tries do not count as a budget that ran out.
pub const MEND: u64 = 3_000_000;
/// For a claim that has failed, but maybe only for want of the right elements. Simple loops need about 5 million.
const SHIFTED: u64 = 10_000_000;
/// How long a solver may work on one question, in processor time of its own: what else the machine does
/// must not decide an answer. A backstop: the slowest question so far takes 10 s. It can only turn an answer into "unknown".
pub const WORK: Duration = Duration::from_secs(120);
/// A solver that got no processor time at all for this long hangs.
pub const HANG: Duration = Duration::from_secs(60);
/// How long the server may take for an easy question, and to send or take what is ready.
const PROMPT: Duration = Duration::from_secs(2);
/// How often a waiting solver looks whether its answer is still needed.
const LOOK: Duration = Duration::from_millis(20);
pub const BITWUZLA_VERSION: &str = "0.11.1";
/// In megabytes. Bitwuzla has no step budget for this kind of question. Its own time limits go by the clock,
/// so a busy machine would decide the answer: only `WORK` limits its time.
const SECOND_LIMITS: [&str; 2] = ["--memory-limit", "4000"];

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
    /// The claim has had all the questions it gets.
    pub fn no_more() -> Verdict {
        Verdict::Unknown("no more questions about this claim".into())
    }
}

/// A running solver.
pub struct Proc {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<std::io::Result<String>>,
}
impl Proc {
    pub fn start(path: &str, args: &[&str]) -> std::io::Result<Proc> {
        let mut c = Command::new(path);
        let mut child = c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let (to, out) = (child.stdin.take(), child.stdout.take().unwrap());
        let (tx, from) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                // An error is passed on, and is the last thing: what follows is not known.
                let last = l.is_err();
                if tx.send(l).is_err() || last {
                    break;
                }
            }
        });
        Ok(Proc { child, to, from })
    }
    pub fn send(&mut self, text: &str) -> std::io::Result<()> {
        let to = self.to.as_mut().ok_or(ErrorKind::BrokenPipe)?;
        to.write_all(text.as_bytes())?;
        to.flush()
    }
    /// Nothing more will be sent.
    pub fn close(&mut self) {
        self.to = None;
    }
    /// The processor time that it has used so far.
    fn used(&self) -> Option<Duration> {
        let mut clock = 0;
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: both calls only write to these two variables. The process is our child and not yet waited for.
        let ok = unsafe { libc::clock_getcpuclockid(self.child.id() as _, &mut clock) == 0 && libc::clock_gettime(clock, &mut t) == 0 };
        ok.then(|| Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
    }
    /// The lines that it prints before the marker. After `close`, all that it prints until it ends, which must be
    /// without a failure. An error once `halt` is true, after `work` of processor time, or if it gets none for as
    /// long as `hang`.
    pub fn lines(&mut self, halt: &Option<Arc<AtomicBool>>, work: Duration, hang: Duration) -> Result<Vec<String>, String> {
        let start = self.used();
        let mut last = (start, Instant::now());
        let mut lines = vec![];
        loop {
            match self.from.recv_timeout(LOOK) {
                Ok(Ok(l)) if l == "--" && self.to.is_some() => return Ok(lines),
                Ok(Ok(l)) => {
                    lines.push(l);
                    continue;
                }
                Ok(Err(e)) => return Err(format!("the solver's output cannot be read: {e}")),
                Err(RecvTimeoutError::Disconnected) if self.to.is_some() => return Err("the solver stopped".into()),
                Err(RecvTimeoutError::Disconnected) => match self.child.try_wait() {
                    Ok(Some(end)) if end.success() => return Ok(lines),
                    Ok(Some(end)) => return Err(format!("the solver failed with {end}")),
                    Ok(None) => std::thread::sleep(Duration::from_millis(1)),
                    Err(e) => return Err(e.to_string()),
                },
                Err(RecvTimeoutError::Timeout) => {}
            }
            if halt.as_ref().is_some_and(|h| h.load(Ordering::Relaxed)) {
                return Err("no longer needed".into());
            }
            let now = self.used();
            if now.zip(start).is_some_and(|(n, s)| n.saturating_sub(s) > work) {
                return Err(format!("no answer after {} s of processor time", work.as_secs()));
            }
            if now != last.0 {
                last = (now, Instant::now());
            } else if last.1.elapsed() > hang {
                return Err("the solver hung".into());
            }
        }
    }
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
    /// The whole budget of a question. Less than `RLIMIT` can only turn an answer into "unknown".
    pub most: u64,
    /// How many more questions there are answers for, if that is limited. It can only turn an answer into "unknown".
    pub left: Option<usize>,
    /// Whether the last question was a long one, but not too long to ask.
    large: bool,
    /// How many questions ran out of the whole budget.
    pub dry: usize,
    /// How many ran out in the first of their two forms.
    pub hard: usize,
    /// The first reason other than the step budget why a question has no answer, since this was last cleared.
    /// What is tried next may run out of steps, and that would hide it.
    pub odd: Option<String>,
    /// Ask a failed claim once more with lines about `d[p + i]`? Not in the search for repairs, where it takes too long.
    pub again: bool,
    /// With remainders of more long numbers than this, a question is only asked with free numbers in their place.
    /// For tests with numbers that are known.
    pub rests: usize,
    /// Elements of sequences are any numbers for now: no step is worked out.
    closed: bool,
    /// `back_to_known` also takes a single step.
    one: bool,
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
        Ok(Solver { path, second: None, proc: None, seen: HashMap::new(), before: Arc::default(), queries: 0, time: Duration::ZERO, seed: None, halt: None, server: None, line: None, remembered: 0, steps: RLIMIT, most: RLIMIT, left: None, large: false, dry: 0, hard: 0, odd: None, again: true, closed: false, one: false, rests: RESTS })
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
        Solver { path: self.path.clone(), second, proc: None, seen: HashMap::new(), before: Arc::default(), queries: 0, time: Duration::ZERO, seed, halt: None, server: self.server.clone(), line: None, remembered: 0, steps: RLIMIT, most: RLIMIT, left: None, large: false, dry: 0, hard: 0, odd: None, again: true, closed: false, one: false, rests: RESTS }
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
        self.dry += other.dry;
        self.time += other.time;
        self.remembered += other.remembered;
        if answers {
            self.hard += other.hard;
            self.seen.extend(other.seen);
        }
    }

    /// End the solver process. The next question starts another.
    pub fn stop(&mut self) {
        self.proc = None;
    }

    /// Send text, return the lines printed before the marker.
    fn talk(&mut self, text: &str) -> Result<Vec<String>, String> {
        if self.halt.as_ref().is_some_and(|h| h.load(Ordering::Relaxed)) {
            return Err("no longer needed".into());
        }
        let mut p = match self.proc.take() {
            Some(p) => p,
            None => Proc::start(&self.path, &["-in", "-smt2"]).map_err(|e| e.to_string())?,
        };
        p.send(text).and_then(|_| p.send("(echo \"--\")\n")).map_err(|_| "the solver stopped")?;
        let lines = p.lines(&self.halt, WORK, HANG)?;
        // Only one that answered is asked again.
        self.proc = Some(p);
        Ok(lines)
    }

    /// Can `goals` (a conjunction of terms) all be true?
    pub fn sat(&mut self, asserts: &[T], show: &[T]) -> Verdict {
        if self.left == Some(0) {
            return Verdict::no_more();
        }
        let (free, count) = without_rests(asserts, false);
        if count > 0 {
            // As with products: if no numbers in place of the remainders fit, the remainders do not either.
            if self.sat(&free, &[]) == Verdict::Proved {
                return Verdict::Proved;
            }
            // Remainders of sums are no trouble. So a number below the divisor is known by its remainder.
            let (free, left) = without_rests(asserts, true);
            if left < count && count - left <= SUMS {
                let mut memo = HashMap::new();
                if self.sat(&free.iter().map(|t| written(*t, &mut memo)).collect::<Vec<T>>(), &[]) == Verdict::Proved {
                    return Verdict::Proved;
                }
            }
            if count > self.rests {
                return Verdict::Unknown(format!("remainders of {count} long numbers are too many for the solver"));
            }
            let mut memo = HashMap::new();
            let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| written(*t, &mut memo)).collect::<Vec<T>>());
            return self.sat(&asserts, &show);
        }
        if let Some(free) = without_products(asserts, show) {
            if free.exact {
                return self.sat(&free.asserts, &free.show);
            }
            // If no numbers in place of the products fit, the products do not either.
            if self.sat(&free.asserts, &[]) == Verdict::Proved {
                return Verdict::Proved;
            }
        }
        // Bytes as an array are mostly the quicker question, but not always: ring buffers need the other one.
        let mut v = self.sat_with(asserts, show, false);
        if matches!(v, Verdict::Unknown(_)) && self.left.is_some() && self.large {
            self.left = Some(0);
        } else if v == Verdict::out_of_steps() {
            self.hard += (self.steps >= self.most) as usize;
            v = self.sat_with(asserts, show, true);
        }
        let dry = v == Verdict::out_of_steps();
        self.dry += (self.steps >= self.most && dry) as usize;
        match &v {
            Verdict::Unknown(why) if !dry && self.odd.is_none() => self.odd = Some(why.clone()),
            _ => {}
        }
        v
    }

    /// `sat`, with memory as an array, or if `bytes`, as a function of the place, also where no whole elements are read.
    pub fn sat_with(&mut self, asserts: &[T], show: &[T], bytes: bool) -> Verdict {
        if self.left == Some(0) {
            return Verdict::no_more();
        }
        let mut memo = HashMap::new();
        let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| without_stores(*t, bytes, &mut memo)).collect::<Vec<T>>());
        let mut memo = words(&asserts, &show, bytes);
        let [asserts, show] = [asserts, show].map(|v| v.iter().map(|t| subst(*t, &mut memo)).collect::<Vec<T>>());
        if asserts.iter().any(|a| as_bool(*a) == Some(false)) {
            return Verdict::Proved;
        }
        let steps = self.steps.min(self.most);
        let (mut text, names) = smt(&asserts, &show, steps);
        self.large = (LARGE..=LARGEST).contains(&text.len());
        if text.len() > LARGEST {
            self.left = self.left.map(|n| n.saturating_sub(1));
            return Verdict::out_of_steps();
        }
        if let Some(n) = self.seed {
            let set = format!("(reset)\n(set-option :smt.random_seed {n})\n(set-option :sat.random_seed {n})\n");
            text = text.replacen("(reset)\n", &set, 1);
        }
        // The same question with the whole budget. A proof found with less is one for it too, and one found for it counts here.
        let whole = (steps == self.most && steps < RLIMIT)
            .then(|| (text.replacen(&format!(":rlimit {steps})"), &format!(":rlimit {RLIMIT})"), 1), names.clone()));
        if whole.as_ref().is_some_and(|w| [&self.seen, &*self.before].iter().any(|k| k.get(w) == Some(&Verdict::Proved))) {
            return Verdict::Proved;
        }
        let key = (text, names);
        if let Some(v) = self.seen.get(&key) {
            return v.clone();
        }
        match self.before.get(&key) {
            None => {}
            Some(v) if *v == Verdict::Proved || *v == Verdict::out_of_steps() => return v.clone(),
            Some(_) => return Verdict::Unknown("not proved before".into()),
        }
        self.left = self.left.map(|n| n.saturating_sub(1));
        let t = Instant::now();
        self.queries += 1;
        let mut v = self.ask_server(&key, HANG).unwrap_or_else(|| self.ask(&key.0, &key.1));
        if let (Some(b), false) = (&self.second, matches!(v, Verdict::Unknown(_))) {
            let want = if v == Verdict::Proved { "unsat" } else { "sat" };
            match ask_second(b, &key.0, &self.halt) {
                Ok(got) if got == want => {}
                Ok(got) if got == "sat" || got == "unsat" => {
                    v = Verdict::Unknown(format!("the solvers do not agree: Z3 says {want}, Bitwuzla says {got}"));
                }
                Ok(got) => v = Verdict::Unknown(format!("Z3 says {want}, but Bitwuzla gave no clear answer: it said `{got}`")),
                Err(e) => v = Verdict::Unknown(format!("Z3 says {want}, but Bitwuzla gave no answer: {e}")),
            }
        }
        self.time += t.elapsed();
        if let Some(w) = whole.filter(|_| v == Verdict::Proved) {
            self.seen.insert(w, Verdict::Proved);
        }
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
        if !l0 && self.prove_worked_out(facts, goal) {
            return Verdict::Proved;
        }
        // What stays as it was has nothing to do with the steps of a sequence, and those can use up the budget.
        if !l0 && !goal.vars.is_empty() && self.left.is_none() && !is_about_steps(goal.m) {
            let few: Vec<Fact> = facts.iter().filter(|f| !is_about_steps(f.f.m)).cloned().collect();
            if few.len() < facts.len() {
                self.steps = SHORT;
                let v = self.prove(&few, l0, goal, cands, &[]);
                self.steps = self.most;
                if v == Verdict::Proved {
                    return v;
                }
            }
        }
        // By what was written first: after a copy, going by what was read asks about twice as many bytes.
        let written = self.prove_written(facts, l0, goal, cands, show);
        // If one of those bytes fails, the bytes read cannot help. The values of `bsf` still could.
        let found = match written {
            Some(v) if v == Verdict::Proved || !facts.iter().any(|f| f.small.is_some()) => Some(v),
            _ => self.prove_cases(facts, l0, goal, cands, show),
        };
        // If other places than those written or read are false with all facts, so is the claim, and nothing else is asked.
        match found {
            Some(v) if !matches!(v, Verdict::Unknown(_)) => return v,
            _ => {}
        }
        // Fewer facts never prove more, but they can be the easier question.
        let all = self.prove_at(facts, l0, goal, cands, show, Use::All);
        let own = |me: &mut Solver| me.prove_at(facts, l0, goal, cands, &[], Use::Own) == Verdict::Proved;
        if all == Verdict::out_of_steps() && (own(self) || self.prove_apart(facts, l0, goal, cands)) {
            return Verdict::Proved;
        }
        all
    }

    /// A long claim about numbers that were loaded: two ways to work out the same, with what was loaded put in.
    fn prove_worked_out(&mut self, facts: &[Fact], goal: &Formula) -> bool {
        if !goal.vars.is_empty() || self.left.is_some() {
            return false;
        }
        let loaded = facts.iter().filter(|f| f.f.vars.is_empty()).filter_map(|f| match node(f.f.m) {
            N::Eq(v, is) if matches!(node(v), N::Var(..)) && !any_node(is, |n| matches!(n, N::Var(8 | 16 | 32, _))) => Some((v, is)),
            _ => None,
        });
        let claim = subst(goal.m, &mut loaded.collect());
        if nodes(claim).len() <= SWEEP {
            return false;
        }
        // Most claims that need more than their own numbers are false for one of a few inputs.
        let leaves: Vec<T> = inner_first(claim, is_leaf).into_iter().filter(|t| is_leaf(*t)).collect();
        let always = made_up(&leaves).iter_mut().all(|i| as_bool(subst(claim, i)) == Some(true));
        always && as_bool(self.swept(claim)) == Some(true)
    }

    /// A claim about every place, in cases: it is one of a few places near which the facts read, or none of them.
    /// With many reads around each place, the solver runs out of its budget when it has to find these cases itself.
    pub fn prove_apart(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T]) -> bool {
        if goal.vars.len() != 1 {
            return false;
        }
        let ground = facts.iter().filter(|f| !(l0 && f.mem) && f.f.vars.is_empty()).flat_map(|f| &f.f.idx);
        let mut places: Vec<T> = vec![];
        for p in ground.filter_map(|ix| base_plus(*ix).0) {
            if matches!(node(p), N::Var(..)) && !places.contains(&p) {
                places.push(p);
            }
        }
        if places.is_empty() || places.len() > 6 {
            return false;
        }
        let t = var(64);
        let g = goal.at(&[t]);
        // True where `t` is one of them, so this claim is about all others.
        let rest = Formula { vars: vec![t], m: places.iter().fold(g.m, |m, p| disj(eq(t, *p), m)), idx: g.idx };
        places.iter().all(|p| self.prove_at(facts, l0, &goal.at(&[*p]), cands, &[], Use::All) == Verdict::Proved)
            && self.prove_at(facts, l0, &rest, cands, &[], Use::Here) == Verdict::Proved
    }

    /// For one place at a time: a short try with few facts, then all facts, then few again with the whole budget: neither
    /// question is always the easier one. Fewer facts never prove more.
    fn prove_few_first(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Verdict {
        self.steps = SHORT;
        let short = self.prove_at(facts, l0, goal, cands, &[], Use::Own);
        self.steps = self.most;
        if short == Verdict::Proved {
            return short;
        }
        let all = self.prove_at(facts, l0, goal, cands, show, Use::All);
        let again = [&short, &all].iter().all(|v| **v == Verdict::out_of_steps());
        if again && self.prove_at(facts, l0, goal, cands, &[], Use::Own) == Verdict::Proved {
            return Verdict::Proved;
        }
        all
    }

    /// A claim after 16 bytes at a time were read, in pieces: the solver runs out of its
    /// budget when it has to find these cases itself. `None` if this way does not fit or does
    /// not decide the claim.
    fn prove_cases(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Option<Verdict> {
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
            // Most claims that fail do so here, and this is one question instead of one for each byte.
            if self.prove_at(&few, l0, &rest, cands, &[], Use::All) != Verdict::Proved {
                let v = self.prove_at(facts, l0, &rest, cands, show, Use::All);
                if v != Verdict::Proved {
                    return Some(v);
                }
            }
            // A byte that was just read often needs only the facts without
            // forall. Try those first, without instantiating loop invariants
            // at every vector lane. A failed shortcut proves nothing.
            let ground: Vec<_> = facts.iter().filter(|f| f.f.vars.is_empty()).cloned().collect();
            let quick = !l0 && ground.len() < facts.len();
            // After bsf, try four positions together with just their loads and
            // bit facts. If this fails, keep the original per-byte proofs.
            let group = quick && small.is_some();
            // Keep ground order and duplicates. Only membership is shared across groups.
            let bits: Vec<_> = ground.iter().filter(|f| group && f.vector && !f.mem)
                .map(|f| (f, variables(f.f.m, |n| matches!(n, N::Var(..))))).collect();
            for chunk in runs.concat().chunks(if group { 4 } else { 1 }) {
                let bytes: Vec<_> = chunk.iter().map(|j| goal.at(&[*j])).collect();
                if group && self.prove_lanes(&ground, &bits, &bytes) {
                    continue;
                }
                for byte in &bytes {
                    if quick && self.proved_by_all(&ground, byte, &[]) {
                        continue;
                    }
                    // Not the last word if it is false: a fact about `i + 8` is tried for the whole claim, not for one byte.
                    if self.prove_at(facts, l0, byte, cands, &[], Use::All) != Verdict::Proved {
                        return None;
                    }
                }
            }
            return Some(Verdict::Proved);
        }
        // Each value of a number that `bsf` found. The fact says that it is below `n`.
        let (r, n) = small?;
        // For a bound on the result, the range alone often suffices.
        if !reads_memory(goal.m) {
            let bounds: Vec<_> = facts.iter().filter(usable).filter(|f| !f.vector).cloned().collect();
            if self.proved_by_all(&bounds, goal, &[]) {
                return Some(Verdict::Proved);
            }
        }
        let every = (0..n).all(|k| {
            let mut to = HashMap::from([(r, bv(width(r), k as u64))]);
            let mut put = |t: T| subst(t, &mut to);
            let mut with = |f: &Formula| Formula { vars: f.vars.clone(), m: put(f.m), idx: f.idx.iter().map(|i| put(*i)).collect() };
            let goal = with(goal);
            let facts: Vec<Fact> = facts.iter().filter(usable).map(|f| Fact { f: with(&f.f), small: None, ..f.clone() }).collect();
            let cands: Vec<T> = cands.iter().map(|c| put(*c)).collect();
            facts.iter().any(|f| as_bool(f.f.m) == Some(false)) || self.prove_at(&facts, l0, &goal, &cands, &[], Use::All) == Verdict::Proved
        });
        every.then_some(Verdict::Proved)
    }

    /// Only drops premises. Every position in the group remains in the goal.
    fn prove_lanes(&mut self, ground: &[Fact], bits: &[(&Fact, HashSet<T>)], bytes: &[Formula]) -> bool {
        let goal = Formula::plain(all(&bytes.iter().map(|b| b.m).collect::<Vec<_>>()));
        let positions = reads(goal.m);
        let mut facts: Vec<_> = ground.iter().filter(|f| {
            !f.vector || f.mem && reads(f.f.m).iter().any(|i| positions.contains(i))
        }).cloned().collect();
        // A vector load equates a fresh variable with the byte at its offset.
        let loads: Vec<_> = facts.iter().filter(|f| f.vector).flat_map(|f| kids(node(f.f.m)))
            .filter(|v| matches!(node(*v), N::Var(..))).collect();
        facts.extend(bits.iter().filter(|(_, vars)| loads.iter().any(|v| vars.contains(v)))
            .map(|(f, _)| (*f).clone()));
        self.proved_by_all(&facts, &goal, &[])
    }

    /// A claim about every element, right after bytes were written in one or two runs: ask
    /// for each written byte alone, then for all other places. The solver runs
    /// out of its budget when it has to find these cases itself. Refuted if the other places are, unknown
    /// if only a written byte fails, `None` if this way does not fit or does not decide the other places.
    fn prove_written(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Option<Verdict> {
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
        let mut ask = |g: &Formula, show: &[T]| self.prove_few_first(facts, l0, g, cands, show);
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
        match ask(&rest, show) {
            Verdict::Proved => {}
            Verdict::Unknown(_) => return None,
            v => return Some(v),
        }
        // A byte that fails is not the last word, as in `prove_cases`.
        let each = runs.iter().zip(&left).all(|(run, now)| run.iter().all(|j| ask(&now.at(&[*j]), &[]) == Verdict::Proved));
        Some(if each { Verdict::Proved } else { Verdict::Unknown("a byte that was written".into()) })
    }

    /// `prove_written` for elements of several bytes: after many of them were written, each of those, and all others.
    pub fn prove_elements(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        const LEAST: usize = 8;
        const MOST: usize = 64;
        if goal.vars.len() != 1 {
            return false;
        }
        let t = var(64);
        let g = goal.at(&[t]);
        let (mut at, mut clash, mut below): (Vec<T>, T, HashMap<T, T>) = (vec![], bool(false), HashMap::new());
        for r in inner_first(g.m, |_| false) {
            let N::Sel(mut m, i) = node(r) else { continue };
            let Some(k) = (1..=3).find(|k| element_at(i, *k) == t) else { continue };
            while let N::Store(before, j, _) = node(m) {
                let e = element_at(j, k);
                if !at.contains(&e) {
                    at.push(e);
                }
                clash = disj(clash, eq(i, j));
                m = before;
            }
            below.insert(r, sel(m, i));
        }
        if !(LEAST..=MOST).contains(&at.len()) {
            return false;
        }
        let steps = is_about_steps(goal.m);
        let mut facts: Vec<Fact> = facts.iter().filter(|f| steps || !is_about_steps(f.f.m)).cloned().collect();
        // Where no byte that the claim reads was written, it is about the memory before. What was loaded says nothing there.
        let before = |f: &&Fact| !f.vector && !any_node(f.f.m, |n| matches!(n, N::Store(..)));
        let few: Vec<Fact> = facts.iter().filter(before).cloned().collect();
        let rest = Formula { vars: vec![t], m: disj(clash, subst(g.m, &mut below)), idx: g.idx.clone() };
        // All others are in one of these elements, or the claim is not about them.
        let numbers: Vec<Fact> = facts.iter().filter(|f| !reads_memory(f.f.m)).cloned().collect();
        let other = at.iter().map(|e| eq(t, *e)).chain(either(g.m).into_iter().filter(|m| !reads_memory(*m))).fold(not(clash), disj);
        let inside = Formula { vars: vec![t], m: other, idx: g.idx };
        // What was written first can be what the next were worked out from.
        self.within(SHORT, &few, &rest, &[], Use::Here)
            && self.within(SHORT, &numbers, &inside, &[], Use::Here)
            && at.iter().rev().all(|e| {
                let one = goal.at(&[*e]);
                let ok = steps && self.one_step(&facts, &one, cands) || self.prove_one(&facts, false, &one, cands, &[]) == Verdict::Proved;
                facts.push(Fact::new(one));
                ok
            })
    }

    /// `prove_back`, also for an element right after those that the facts speak of.
    fn one_step(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        self.one = true;
        let v = self.prove_back(facts, goal, cands);
        self.one = false;
        v == Verdict::Proved
    }

    /// `prove`, but a goal about numbers alone is first tried without the facts
    /// about memory, which can use up the budget. Fewer facts never prove more.
    pub fn prove_numbers(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Verdict {
        let same = if l0 { None } else { self.one_sequence(facts, goal, cands) };
        self.prove_one(same.as_deref().unwrap_or(facts), l0, goal, cands, show)
    }
    fn prove_one(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T]) -> Verdict {
        if each_place(goal) {
            return Verdict::Proved;
        }
        if !l0 && goal.vars.is_empty() && self.worked_out(facts, goal, cands) {
            return Verdict::Proved;
        }
        if !l0 && goal.vars.is_empty() && self.prove_at(facts, false, goal, cands, &[], Use::Bits) == Verdict::Proved {
            return Verdict::Proved;
        }
        if !l0 && goal.vars.is_empty() && any_node(goal.m, |n| matches!(n, N::Mod(..))) && self.prove_at(facts, false, goal, cands, &[], Use::Back) == Verdict::Proved {
            return Verdict::Proved;
        }
        // Element by element, each with what is known about the ones below: long sums and products.
        let parts = conjuncts(goal.m);
        if goal.vars.is_empty() && parts.len() > 1 && multiplies(goal.m) {
            let mut facts = facts.to_vec();
            let each = parts.iter().all(|p| {
                let g = Formula { vars: vec![], m: *p, idx: goal.idx.clone() };
                let ok = self.prove_at(&facts, l0, &g, cands, &[], Use::All) == Verdict::Proved;
                facts.push(Fact::new(g));
                ok
            });
            if each {
                return Verdict::Proved;
            }
        }
        if !l0 && self.left.is_none() && self.prove_elements(facts, goal, cands) {
            return Verdict::Proved;
        }
        let apart = !l0 && !reads_memory(goal.m) && facts.iter().any(|f| f.mem);
        if apart && self.prove(facts, true, goal, cands, &[]) == Verdict::Proved {
            return Verdict::Proved;
        }
        if !l0 && !elements(&[goal.m], &mut HashSet::new()).is_empty() {
            // The lines before this one may have said all that it needs. Not with few questions left: see `left`.
            if goal.vars.is_empty() && self.left.is_none() {
                let said: Vec<Fact> = facts.iter().filter(|f| f.f.vars.is_empty()).cloned().collect();
                if self.within(SHORT, &said, goal, &[], Use::Few) {
                    return Verdict::Proved;
                }
            }
            let back = self.prove_back(facts, goal, cands);
            if back == Verdict::Proved {
                return back;
            }
            // What a callee or a line of a loop says about elements is often enough, whatever they are.
            if self.prove_closed(facts, goal, cands) {
                return Verdict::Proved;
            }
            // It was a matter of these steps, so the other ways seldom help and would use up their budgets.
            if matches!(back, Verdict::Refuted(_)) {
                if follows(goal) && self.prove_onwards(facts, goal, cands) || self.within(SHORT, facts, goal, cands, Use::All) {
                    return Verdict::Proved;
                }
                return self.prove_at(facts, l0, goal, cands, show, Use::Once);
            }
        }
        // A state after a stretch of any length needs induction. All other ways would first use up their budgets,
        // so in the search for repairs only the shortest of them is tried.
        if !l0 && follows(goal) {
            if self.prove_onwards(facts, goal, cands) {
                return Verdict::Proved;
            }
            if !self.again {
                return self.prove_at(facts, l0, goal, cands, show, Use::Once);
            }
        }
        let v = self.prove(facts, l0, goal, cands, show);
        // The example may be wrong if it breaks a line about `d[p + i]` at the goal's own element.
        let more = self.again && matches!(v, Verdict::Refuted(_)) && !l0 && !goal.vars.is_empty() && facts.iter().any(tried_at_few);
        if more && self.within(SHIFTED, facts, goal, cands, Use::Shifted) {
            return Verdict::Proved;
        }
        v
    }

    /// The facts with the elements of the claim's sequences in place of those of callees, where they are the same.
    /// A callee defines its results by sequences of its own, from what it is given, and promises them for any numbers that
    /// fit its definitions. So if one of ours fits, up to the end of theirs, then the promise is about ours.
    /// None if there is nothing to replace.
    fn one_sequence(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> Option<Vec<Fact>> {
        let all = |ts: &[T]| {
            let mut all: Vec<u32> = ts.iter().flat_map(|t| sequences(*t)).filter_map(defined).map(|d| d.0).collect();
            all.sort();
            all.dedup();
            all
        };
        let mut ours = all(&[goal.m]);
        if ours.is_empty() && rests_in(goal.m).is_empty() {
            return None;
        }
        let promised: Vec<T> = facts.iter().filter(|f| f.promised).map(|f| f.f.m).collect();
        let theirs: Vec<u32> = all(&promised).into_iter().filter(|a| !ours.contains(a)).collect();
        // In the order of their definitions, which can speak of earlier ones.
        let mut same: HashMap<u32, u32> = HashMap::new();
        let mut now = facts.to_vec();
        let mut found = false;
        for a in theirs {
            let parts = defined(a)?.1.len() as u32;
            // Those that share the most with it are the likeliest.
            let of = |b: u32| nodes(of_ours(step_at(&defined(a).unwrap().1[0], seq_index(), b), &same));
            let apart = |b: &u32| of(*b).difference(&nodes(step_at(&defined(*b).unwrap().1[0], seq_index(), *b))).count();
            ours.sort_by_cached_key(apart);
            if let Some(b) = ours.iter().copied().find(|b| self.fits(&now, a, *b, &same, cands)) {
                same.extend((0..parts).map(|j| (a + j, b + j)));
                for f in &mut now {
                    f.f = Formula { vars: f.f.vars.clone(), m: of_ours(f.f.m, &same), idx: f.f.idx.iter().map(|t| of_ours(*t, &same)).collect() };
                }
                found = true;
            }
        }
        // One that ends after a few steps, whatever the input is, is written out.
        let mut values: HashMap<T, T> = HashMap::new();
        for e in elements(&promised, &mut HashSet::new()) {
            if let N::Seq(k, i) = node(e) {
                let end = defined(k).and_then(|d| as_const(d.1[0].end));
                if let (Some(n), Some(end), false) = (as_const(i), end, same.contains_key(&k)) {
                    if n <= end.min(FEW) && defined(k).is_some_and(|d| d.1.len() > 1) {
                        values.insert(e, of_ours(value_at(k, n), &same));
                    }
                }
            }
        }
        found |= !values.is_empty();
        now.iter_mut().for_each(|f| f.f.m = subst(f.f.m, &mut values.clone()));
        found.then_some(now)
    }
    /// A quick try, where the elements of sequences are any numbers.
    fn holds_closed(&mut self, steps: u64, facts: &[Fact], vars: Vec<T>, m: T, cands: &[T]) -> bool {
        self.closed = true;
        let ok = self.within(steps, facts, &Formula { vars, m, idx: vec![] }, cands, Use::Here);
        self.closed = false;
        ok
    }
    /// The same, with what the facts say about these places.
    fn holds_there(&mut self, steps: u64, facts: &[Fact], m: T, places: &[T]) -> bool {
        self.closed = true;
        let ok = self.within(steps, facts, &Formula::plain(m), places, Use::Given);
        self.closed = false;
        ok
    }
    /// A claim with long remainders that a callee worked out in the same way, from the same numbers.
    fn worked_out(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        let theirs: Vec<T> = facts.iter().filter(|f| f.promised && f.f.vars.is_empty()).flat_map(|f| rests_in(f.f.m)).collect();
        let parts = |m: T| if let N::Mod(k, ..) = node(m) { (0..parts_for(k)).map(|j| part(j as u8, m)).collect() } else { vec![] };
        let mut to = HashMap::new();
        for m in rests_in(goal.m) {
            let same = theirs.iter().find(|t| {
                let all = parts(m).into_iter().zip(parts(**t)).map(|(a, b)| eq(a, b)).fold(bool(true), conj);
                part_by_part(all).is_some_and(|m| as_bool(m) != Some(false) && self.holds_closed(QUICK, facts, vec![], m, cands))
            });
            if let Some(t) = same {
                to.extend(parts(m).into_iter().zip(parts(*t)));
            }
        }
        !to.is_empty() && self.holds_closed(SHORT, facts, vec![], subst(goal.m, &mut to), cands)
    }
    /// Do the numbers of sequence `b` fit the definition of sequence `a`?
    fn fits(&mut self, facts: &[Fact], a: u32, b: u32, same: &HashMap<u32, u32>, cands: &[T]) -> bool {
        let (Some((_, x)), Some((_, y))) = (defined(a), defined(b)) else { return false };
        if x.len() != y.len() {
            return false;
        }
        let k = var(64);
        let [from_x, from_y] = [&x, &y].map(|parts| parts.iter().map(|d| of_ours(step_at(d, k, b), same)).collect::<Vec<T>>());
        // Mostly they are alike only if they go on from the same elements, and from no others.
        let [met_x, met_y] = [&from_x, &from_y].map(|steps| elements(steps, &mut HashSet::new()));
        let own = |e: &T| matches!(node(*e), N::Seq(s, _) if (b..b + y.len() as u32).contains(&s));
        if met_y.iter().any(|e| own(e) && !met_x.contains(e)) || met_x.iter().any(|e| !met_y.contains(e)) {
            return false;
        }
        // The earlier elements are any numbers here.
        let mut any: HashMap<T, T> = met_y.into_iter().filter(own).map(|e| (e, var(64))).collect();
        let equal = |x: Vec<T>, y: Vec<T>| x.into_iter().zip(y).map(|(x, y)| eq(x, y)).fold(bool(true), conj);
        let firsts = equal(x.iter().map(|d| of_ours(d.first, same)).collect(), y.iter().map(|d| d.first).collect());
        let steps = subst(equal(from_x, from_y), &mut any);
        let inside = ult(k, x[0].end);
        [(None, ule(x[0].end, y[0].end)), (None, firsts), (Some(inside), steps)].into_iter().all(|(inside, m)| {
            let mut closed = |steps: u64, m: T| {
                let m = inside.map_or(m, |i| implies(i, m));
                // What is known about memory can matter, at this place and where the steps read.
                if !reads_memory(m) {
                    return self.holds_closed(steps, facts, vec![], m, cands);
                }
                // First without what is said about other memory, which can use up the budget.
                let ours = arrays(m);
                let near: Vec<Fact> = facts.iter().filter(|f| !reads_memory(f.f.m) || !ours.is_disjoint(&arrays(f.f.m))).cloned().collect();
                let tries: [&[Fact]; 2] = [&near, facts];
                tries.iter().any(|facts| {
                    self.holds_closed(steps, facts, vec![], m, cands) || inside.is_some() && self.holds_closed(steps, facts, vec![k], m, cands) || self.holds_there(steps, facts, m, &places(m))
                })
            };
            as_bool(m) == Some(true) || match any_node(m, |n| matches!(n, N::Mod(..))) {
                false => {
                    let pieces = piece_by_piece(m);
                    !pieces.is_empty() && pieces.iter().all(|m| closed(QUICK, *m)) || closed(QUICK, m)
                }
                true => part_by_part(m).is_some_and(|m| closed(SHORT, m)) || {
                    let given = inside.map(|m| Fact::new(Formula::plain(m)));
                    let facts: Vec<Fact> = facts.iter().cloned().chain(given).collect();
                    self.within(self.most, &facts, &Formula::plain(m), cands, Use::Back)
                }
            }
        })
    }

    /// A claim about any element that follows from lines about any element, at the place that it is about, with elements as
    /// numbers of which nothing else is known.
    fn prove_closed(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        let of = |t: T| elements(&[t], &mut HashSet::new()).into_iter().filter_map(|e| match node(e) {
            N::Seq(s, _) => Some(s),
            _ => None,
        }).collect::<HashSet<u32>>();
        let ours = of(goal.m);
        if goal.vars.is_empty() || !facts.iter().any(|f| !f.f.vars.is_empty() && !f.views.is_empty() && !of(f.f.m).is_disjoint(&ours)) {
            return false;
        }
        self.closed = true;
        let proved = self.within(SHIFTED, facts, goal, cands, Use::Here);
        self.closed = false;
        proved
    }

    /// A claim about elements a few steps after those that the facts speak of: each round of a cipher, say. One about
    /// a few elements in a row is proved for each.
    fn prove_back(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> Verdict {
        const MOST: u64 = 64;
        let none = Verdict::Unknown("not a matter of a few steps".into());
        match goal.vars[..] {
            [] => self.prove_at(facts, false, goal, cands, &[], Use::Back),
            [v] => match bound(goal.m, v, false).and_then(as_const) {
                Some(n @ 1..=MOST) => {
                    let each = (0..n).map(|k| self.prove_back(facts, &goal.at(&[b64(k)]), cands));
                    each.into_iter().find(|v| *v != Verdict::Proved).unwrap_or(Verdict::Proved)
                }
                _ => none,
            },
            _ => none,
        }
    }

    /// That two sequences go the same way, `x[i] == y[64 * j + i]` for all `i` in a range: by complete induction, the two
    /// steps to any place are compared piece by piece. What they are worked out from are any numbers here, of which the
    /// facts and the claim at the places before may say that they are equal.
    fn in_step(&mut self, facts: &[Fact], goal: &Formula) -> bool {
        let [v] = goal.vars[..] else { return false };
        let t = var(64);
        parts(goal.at(&[t]).m).into_iter().all(|m| {
            let elements = |c: &T| matches!(node(*c), N::Eq(a, b) if [a, b].iter().all(|e| matches!(node(*e), N::Seq(..))));
            let (same, when): (Vec<T>, Vec<T>) = either(m).into_iter().partition(elements);
            let [same] = same[..] else { return false };
            let N::Eq(a, b) = node(same) else { return false };
            let mut facts = facts.to_vec();
            facts.extend(when.into_iter().map(|c| Fact::new(Formula::plain(not(c)))));
            let numbers: Vec<T> = facts.iter().filter(|f| f.f.vars.is_empty() && !reads_memory(f.f.m)).map(|f| f.f.m).collect();
            facts.push(Fact::new(Formula { m: implies(ult(v, t), goal.m), ..goal.clone() }));
            let Some((in_a, a)) = worked_from(a) else { return false };
            let Some((in_b, b)) = worked_from(b) else { return false };
            // Beyond its end a sequence is any numbers.
            self.holds(&numbers, conj(in_a, in_b)) && self.same_steps(&facts, numbers, a, b, 4)
        })
    }
    /// The two are equal, each with its cases settled by the facts, or else in both cases of the first open one.
    fn same_steps(&mut self, facts: &[Fact], mut numbers: Vec<T>, a: T, b: T, splits: usize) -> bool {
        let mut cases = self.cases(&numbers, &[a, b], true);
        let (a, b) = (subst(a, &mut cases), subst(b, &mut cases));
        let open = [a, b].into_iter().find_map(|t| if let N::Ite(c, ..) = node(t) { Some(c) } else { None });
        if let (Some(c), true) = (open, splits > 0) {
            return [c, not(c)].into_iter().all(|c| {
                let mut facts = facts.to_vec();
                facts.push(Fact::new(Formula::plain(c)));
                numbers.push(c);
                let ok = self.same_steps(&facts, numbers.clone(), a, b, splits - 1);
                numbers.pop();
                ok
            });
        }
        let claim = eq(a, b);
        let pieces = piece_by_piece(claim);
        let pieces = if pieces.is_empty() { vec![claim] } else { pieces };
        pieces.into_iter().all(|m| {
            if as_bool(m) == Some(true) {
                return true;
            }
            // First without what is said about other elements and other memory, which can use up the budget.
            let ours = elements_of(m);
            let near: Vec<Fact> = facts.iter().filter(|f| !reads_memory(f.f.m) || !ours.is_disjoint(&elements_of(f.f.m))).cloned().collect();
            // Least of all the results of a callee, one by one.
            let few: Vec<Fact> = near.iter().filter(|f| !f.f.vars.is_empty() || !reads_memory(f.f.m)).cloned().collect();
            let tries: [&[Fact]; 3] = [&few, &near, facts];
            tries[usize::from(few.len() == near.len())..].iter().any(|facts| self.holds_there(SHORT, facts, m, &places(m)))
        })
    }
    /// A claim about every element of a sequence in a range, by complete induction: it holds at `t` if it holds
    /// at all places before, for any `t`. So a state is followed over a stretch of any length.
    pub fn prove_onwards(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        if self.left.is_none() && self.in_step(facts, goal) {
            return true;
        }
        let [v] = goal.vars[..] else { return false };
        // The newest place has most of the news, and knowing it by its name makes the question small.
        let newest = bound(goal.m, v, false).map(|end| add(end, b64(u64::MAX)));
        let any = var(64);
        newest.into_iter().chain([any]).all(|t| {
            let mut facts = facts.to_vec();
            facts.push(Fact::new(Formula { m: implies(ult(v, t), goal.m), ..goal.clone() }));
            if let (true, Some(l)) = (t == any, newest) {
                facts.push(Fact::new(Formula::plain(not(eq(t, l)))));
            }
            let step = [t, add(t, b64(u64::MAX))];
            let around: Vec<T> = step.iter().chain(cands).copied().collect();
            // Each part of the claim is a question of its own, with the whole claim known at the places before.
            // What is known at the place and right before it, about the sequences in this part, is mostly enough,
            // and a much smaller question.
            let g = goal.at(&[t]);
            parts(g.m).into_iter().all(|m| {
                let g = Formula { m, ..g.clone() };
                self.within(SHIFTED, &facts, &g, &step, Use::Few)
                    || self.within(SHIFTED, &facts, &g, &step, Use::Given)
                    || self.again && self.within(SHIFTED, &facts, &g, &around, Use::All)
            })
        })
    }

    /// `prove`, and if that fails, once more with facts such as
    /// `buf[i + 1] == old buf[i]` also used where they speak of the goal's elements.
    pub fn prove_shifted(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> Verdict {
        // With long remainders the numbers of the sequences themselves are too much, and two results mostly speak of the same.
        if facts.iter().any(|f| any_node(f.f.m, |n| matches!(n, N::Mod(..)))) {
            self.closed = true;
            let proved = self.within(SHIFTED, facts, goal, cands, Use::Here);
            self.closed = false;
            if proved {
                return Verdict::Proved;
            }
        }
        let v = self.prove(facts, false, goal, cands, &[]);
        let again = v != Verdict::Proved && facts.iter().any(|f| !shifts(&f.f, b64(0)).is_empty());
        if again && self.prove_at(facts, false, goal, cands, &[], Use::Shifted) == Verdict::Proved {
            return Verdict::Proved;
        }
        v
    }

    /// One question with a short budget: do all facts, also those about memory, imply the goal?
    pub fn proved_by_all(&mut self, facts: &[Fact], goal: &Formula, cands: &[T]) -> bool {
        self.within(SHORT, facts, goal, cands, Use::All)
    }
    fn within(&mut self, steps: u64, facts: &[Fact], goal: &Formula, cands: &[T], pick: Use) -> bool {
        self.steps = steps;
        let v = self.prove_at(facts, false, goal, cands, &[], pick);
        self.steps = self.most;
        v == Verdict::Proved
    }

    fn prove_at(&mut self, facts: &[Fact], l0: bool, goal: &Formula, cands: &[T], show: &[T], pick: Use) -> Verdict {
        let fresh: Vec<T> = goal.vars.iter().map(|_| var(64)).collect();
        let g = goal.at(&fresh);
        if as_bool(g.m) == Some(true) {
            return Verdict::Proved;
        }
        if self.left == Some(0) {
            return Verdict::no_more();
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
        if pick == Use::Here {
            at.clone_from(&fresh);
        }
        let given = matches!(pick, Use::Given | Use::Few);
        if given {
            at = cands.to_vec();
        }
        // A promise from a callee can lead to elements that only another promise
        // describes, so those are followed a few steps.
        let follow = !given && facts.iter().any(|f| !f.views.is_empty() && !f.f.vars.is_empty());
        let rounds = match follow {
            true if pick == Use::Here && self.closed => 2,
            true => 3,
            false => 1,
        };
        let mut asserts = vec![];
        // Those that speak of the goal's memory, or come from facts without `forall`.
        let mut near = vec![];
        let ours: HashSet<T> = about.iter().flat_map(|t| arrays(*t)).collect();
        for _ in 0..rounds {
            let mut met = vec![];
            for f in &facts {
                let mut here = at.clone();
                let rest = f.views.iter().flat_map(|v| fresh.iter().chain(&g.idx).flat_map(|t| v.rest(*t)));
                let moved = fresh.iter().filter(|_| pick == Use::Shifted).flat_map(|t| shifts(&f.f, *t));
                for t in f.views.iter().flat_map(|v| at.iter().map(|t| v.inward(*t))).chain(moved).chain(rest) {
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
        // The claim is about some sequences, so the steps of others would only make the question larger.
        let wanted = (pick == Use::Few).then(|| sequences(g.m));
        if pick == Use::Back {
            let given = self.pinned(&asserts);
            let four: HashSet<T> = facts.iter().filter(|f| f.vector).flat_map(|f| kids(node(f.f.m))).filter(|v| matches!(node(*v), N::Var(..))).collect();
            let given = self.by_names(given, &four);
            return self.back_to_known(&given, 64, 3, false);
        }
        // Most proofs need one step of a sequence, but eight steps for each byte are common too.
        if pick == Use::Bits {
            return if self.sums_of_bits(&asserts) { Verdict::Proved } else { Verdict::Unknown("no sum of bits".into()) };
        }
        if self.closed {
            return self.sat(&asserts, &[]);
        }
        for steps in [1, 8] {
            for few in [true, false] {
                let facts = if few { &near } else { &asserts };
                let (facts, more) = with_steps(facts, steps, wanted.as_ref());
                let last = !few && (steps == 8 || !more || given || pick == Use::Once);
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

    /// Is the claim, whose opposite is the last of these terms, a sum of what the others say, bit by bit? They count
    /// only where the solver shows that their conditions hold.
    fn sums_of_bits(&mut self, asserts: &[T]) -> bool {
        let Some((goal, facts)) = asserts.split_last() else { return false };
        let N::Not(goal) = node(*goal) else { return false };
        let N::Eq(a, _) = node(goal) else { return false };
        if !is_bits(a) || elements(&[goal], &mut HashSet::new()).is_empty() {
            return false;
        }
        let mut memo = HashMap::new();
        let sums = |terms: &[T]| terms.iter().any(|t| any_node(*t, |n| matches!(n, N::Xor(..))));
        if !sums(&with_steps(asserts, 1, None).0) {
            return false;
        }
        let numbers: Vec<T> = facts.iter().copied().filter(|t| !reads_memory(*t)).collect();
        // After a loop the claim is about element `n`, and the code has come to `i + 8`, which it compared with `n`.
        let mut asserts = asserts.to_vec();
        for e in elements(&[goal], &mut HashSet::new()) {
            let N::Seq(s, n) = node(e) else { continue };
            let same = comparisons(&numbers).into_iter().filter_map(|c| match node(c) {
                N::Ult(a, b) | N::Eq(a, b) if a == n || b == n => Some(if a == n { b } else { a }),
                _ => None,
            }).find(|i| self.holds(&numbers, eq(*i, n)));
            asserts.extend(same.map(|i| eq(e, element(s, i))));
        }
        let all: Vec<T> = with_steps(&asserts, 8, None).0.into_iter().map(|t| one_form(t, &mut memo)).collect();
        // `all` starts with `asserts`, so the opposite of the claim stands at the same place, and is no fact.
        let N::Eq(a, b) = node(one_form(goal, &mut memo)) else { return false };
        // Each an equation, and what must not be the case for it to hold.
        let mut known: Vec<(Vec<T>, (T, T))> = vec![];
        for f in all.iter().enumerate().filter(|(k, _)| *k != facts.len()).flat_map(|(_, f)| conjuncts(*f)) {
            let mut cases = disjuncts(f);
            let equation = |t: &T| matches!(node(*t), N::Eq(a, _) if is_bits(a));
            if let Some(at) = cases.iter().rposition(equation) {
                let N::Eq(a, b) = node(cases.remove(at)) else { unreachable!() };
                known.push((cases, (a, b)));
            } else if let Some(top) = <[T; 1]>::try_from(&cases[..]).ok().and_then(|[c]| no_bits_above(c)) {
                known.push((vec![], (top, bv(width(top), 0))));
            }
        }
        // Most facts are about elements in another range. A few inputs show that, and the solver has to prove the others.
        let conditions: Vec<T> = known.iter().flat_map(|k| k.0.clone()).collect();
        let mut leaves: Vec<T> = conditions.iter().flat_map(|c| inner_first(*c, is_leaf)).filter(|t| is_leaf(*t)).collect();
        leaves.sort();
        leaves.dedup();
        let mut inputs = made_up(&leaves);
        known.retain(|k| k.0.iter().all(|c| inputs.iter_mut().any(|i| as_bool(subst(*c, i)) != Some(true))));
        let equal: Vec<(T, T)> = known.iter().map(|k| k.1).collect();
        let Some(used) = Bits::default().follows(&equal, a, b) else { return false };
        used.into_iter().all(|k| known[k].0.iter().all(|c| self.holds(&numbers, not(*c))))
    }

    /// The facts, and the steps that lead from the elements in the goal, the last of these terms, back to elements that the
    /// other facts speak of, if some of them are more than one step apart. Where the facts say which case of a step
    /// applies, only that case is there, so the solver can put in the element what it is.
    /// A comparison that they do not settle, such as whether a place is 0, makes two questions, up to `splits` deep.
    fn back_to_known(&mut self, given: &[T], most: usize, splits: usize, began: bool) -> Verdict {
        let none = Verdict::Unknown("not a matter of a few steps".into());
        let Some((goal, rest)) = given.split_last() else { return none };
        let rests = any_node(*goal, |n| matches!(n, N::Mod(..)));
        // `algebra` compares sums as they are written, and has its own way with their lowest bits.
        let tidy: Tidy = if rests { one_form } else { narrow };
        let mut memo = written_out(given, tidy);
        let values: Vec<T> = memo.values().copied().collect();
        let held: HashSet<T> = elements(&values, &mut HashSet::new()).into_iter().collect();
        let known = elements(rest, &mut HashSet::new());
        let mut known: HashSet<T> = known.into_iter().map(|t| match node(t) {
            N::Seq(k, i) => element(k, tidy(i, &mut memo)),
            _ => t,
        }).collect();
        let facts: Vec<T> = given.iter().map(|t| tidy(*t, &mut memo)).filter(|t| as_bool(*t) != Some(true)).collect();
        let Some((goal, rest)) = facts.split_last() else { return none };
        let numbers: Vec<T> = rest.iter().filter(|t| !reads_memory(**t)).copied().collect();
        // What was shown before about the same pass of a loop speaks of its last elements, too. Those that stand for a
        // variable are the ones that it began with.
        let first: HashSet<T> = known.intersection(&held).copied().collect();
        let from_first = !rests && first.len() < known.len() && leads_back(*goal, &first, most, self.one);
        let only_first = !rests && (began || !leads_back(*goal, &known, most, self.one));
        if only_first {
            if !from_first {
                return none;
            }
            known = first;
        }
        let again = from_first && !only_first;
        let mut seen = known.clone();
        let now = elements(&[*goal], &mut seen);
        // A long number is known part by part, in one line.
        let split = |t: &T| if rests { conjuncts(*t) } else { vec![*t] };
        let (mut means, mut rest) = (HashMap::new(), facts.iter().flat_map(split).collect::<Vec<T>>());
        let mut order: Vec<T> = vec![];
        let mut settled = HashMap::new();
        let same = |now: Vec<T>, means: &mut HashMap<T, T>, me: &mut Solver| match rests {
            true => me.not_known(now, &known, &numbers, means),
            false => (now, vec![]),
        };
        let (mut now, found) = same(now, &mut means, self);
        order.extend(found);
        for _ in 0..most {
            let says = if rests { self.unfolded(&now, &known, &numbers) } else { now.iter().map(|t| unfold(*t)).collect() };
            let mut cases = self.cases(&numbers, &says, rests);
            let steps: Vec<T> = says.iter().map(|t| subst(*t, &mut cases)).collect();
            // In a remainder, a number that depends on a case can stay as it is, if both sides have it.
            let clear = rests && steps.iter().all(|s| matches!(node(*s), N::Eq(..)));
            if let (Some(c), true) = (comparisons(&steps).first(), splits > 0 && !clear) {
                return self.each_case(given, *c, most, splits, began);
            }
            for (e, says) in now.iter().zip(&steps) {
                // Its place may depend on a case, too.
                let is = subst(*e, &mut cases);
                seen.insert(is);
                match node(*says) {
                    N::Eq(a, v) if a == is => {
                        means.insert(*e, v);
                    },
                    N::Eq(v, a) if a == is => {
                        means.insert(*e, v);
                    },
                    _ => rest.push(*says),
                }
            }
            settled.extend(cases);
            order.extend(&now);
            let (left, found) = same(elements(&steps, &mut seen), &mut means, self);
            order.extend(found);
            now = left;
            if now.is_empty() {
                break;
            }
        }
        // The furthest back come first, so that each element is written out all the way.
        let mut memo = HashMap::new();
        for t in &known {
            let is = rest.iter().find_map(|f| match node(*f) {
                N::Eq(a, v) if a == *t && elements(&[v], &mut HashSet::new()).is_empty() => Some(v),
                N::Eq(v, a) if a == *t && elements(&[v], &mut HashSet::new()).is_empty() => Some(v),
                _ => None,
            });
            if let Some(v) = is {
                memo.insert(*t, v);
            }
        }
        for e in order.into_iter().rev() {
            write_out(e, &mut means, &mut memo, tidy);
        }
        let goal = not(tidy(*goal, &mut memo));
        let mut facts: Vec<T> = rest.into_iter().map(|t| tidy(t, &mut memo)).collect();
        if rests {
            facts.retain(|f| *f != not(goal));
            for f in facts.iter().filter(|f| rests_in(**f).is_empty()) {
                match node(*f) {
                    N::Eq(..) | N::Ult(..) => settled.insert(*f, bool(true)),
                    N::Not(c) => settled.insert(c, bool(false)),
                    _ => None,
                };
            }
            // The steps were written with these cases settled, so the claim and what is known about remainders are, too.
            for f in facts.iter_mut().filter(|f| !rests_in(**f).is_empty()) {
                *f = subst(*f, &mut settled);
            }
            let goal = subst(goal, &mut settled);
            let v = self.same_rests(facts, goal);
            let case = if v == Verdict::Proved || splits == 0 { None } else { one_sided(goal) };
            return match case {
                Some(c) => self.each_case(given, c, most, splits, began),
                None => v,
            };
        }
        if nodes(goal).len() > SWEEP && as_bool(self.swept(goal)) == Some(true) {
            return Verdict::Proved;
        }
        // Of an element that was shown before, often only a part is known.
        if again && nodes(goal).len() > SWEEP && self.back_to_known(given, most, splits, true) == Verdict::Proved {
            return Verdict::Proved;
        }
        self.sat(&facts, &[])
    }
    /// The claim with one term in place of those that are always equal to it. In a long computation that was done in two ways,
    /// each middle result is then a short question, where the whole would be too much. Which terms may be equal is a guess:
    /// those that are so for a few inputs. The solver has to prove each.
    fn swept(&mut self, claim: T) -> T {
        // Where one middle result has no partner, those after it often do not match either, and each is a hard question.
        const MISSES: u64 = 4;
        let mut misses = 0;
        let order = inner_first(claim, is_leaf);
        let leaves: Vec<T> = order.iter().copied().filter(|t| is_leaf(*t)).collect();
        let mut inputs = made_up(&leaves);
        let mut is: HashMap<T, T> = leaves.iter().map(|t| (*t, *t)).collect();
        let mut first: HashMap<Vec<u64>, T> = HashMap::new();
        for t in order {
            let now = subst(t, &mut is);
            if !is_bits(now) || as_const(now).is_some() {
                continue;
            }
            let Some(values) = inputs.iter_mut().map(|i| as_const(subst(t, i))).collect::<Option<Vec<u64>>>() else { continue };
            // A contract works with 64 bits where the code may have only the 32 that count.
            let like = match (*first.entry(values).or_insert(now), width(now)) {
                (like, w) if width(like) < w => zx(w, like),
                (like, w) => ext(w - 1, 0, like),
            };
            if like != now {
                // `b & c` can be in both as a whole, and then its parts are needed: `b ^ ((a ^ b) & (b ^ c))`.
                let mut tries = [Some(false), Some(true), None].into_iter().take(if misses < MISSES { 3 } else { 2 });
                let steps = if misses < MISSES { SHORT } else { QUICK };
                if tries.any(|open| {
                    let (a, b) = open.map_or((now, like), |o| loosened(now, like, o));
                    self.holds_in(steps, &[], eq(a, b))
                }) {
                    is.insert(t, like);
                } else {
                    misses += 1;
                }
            }
        }
        subst(claim, &mut is)
    }
    /// `back_to_known` where `c` holds, and where it does not.
    fn each_case(&mut self, given: &[T], c: T, most: usize, splits: usize, began: bool) -> Verdict {
        for c in [c, not(c)] {
            let mut facts = given.to_vec();
            facts.insert(facts.len() - 1, c);
            let facts = self.pinned(&facts);
            let v = self.back_to_known(&facts, most, splits - 1, began);
            if v != Verdict::Proved {
                return v;
            }
        }
        Verdict::Proved
    }
    /// `unfold` for each, with the place before written as in a known element, if the facts make the two the same. What the
    /// step reads there then has the names that the facts have for it.
    fn unfolded(&mut self, now: &[T], known: &HashSet<T>, numbers: &[T]) -> Vec<T> {
        let mut places: Vec<T> = known.iter().filter_map(|k| if let N::Seq(_, j) = node(*k) { Some(j) } else { None }).collect();
        places.sort();
        places.dedup();
        let mut before: HashMap<T, T> = HashMap::new();
        now.iter().map(|t| {
            let N::Seq(_, i) = node(*t) else { unreachable!() };
            let p = *before.entry(i).or_insert_with(|| {
                let p = add(i, b64(u64::MAX));
                places.iter().copied().find(|j| self.holds(numbers, eq(p, *j))).unwrap_or(p)
            });
            one_form(unfold_after(*t, p), &mut HashMap::new())
        }).collect()
    }
    /// One question with a short budget.
    fn holds(&mut self, facts: &[T], claim: T) -> bool {
        self.holds_in(SHORT, facts, claim)
    }
    fn holds_in(&mut self, steps: u64, facts: &[T], claim: T) -> bool {
        let ask: Vec<T> = facts.iter().copied().chain([not(claim)]).collect();
        self.steps = steps;
        let v = self.sat(&ask, &[]);
        self.steps = self.most;
        v == Verdict::Proved
    }
    /// Of these elements, those that the facts make the same as a known one, though its place is written in another way, go
    /// into `means`. Gives the others, and those.
    fn not_known(&mut self, now: Vec<T>, known: &HashSet<T>, numbers: &[T], means: &mut HashMap<T, T>) -> (Vec<T>, Vec<T>) {
        let mut known: Vec<T> = known.iter().copied().collect();
        known.sort();
        let mut places: HashMap<(T, T), bool> = HashMap::new();
        now.into_iter().partition(|e| {
            let N::Seq(s, i) = node(*e) else { return true };
            let is = known.iter().find(|k| match node(**k) {
                N::Seq(s2, j) if s2 == s => *places.entry((i, j)).or_insert_with(|| self.holds(numbers, eq(i, j))),
                _ => false,
            });
            is.map(|k| means.insert(*e, *k));
            is.is_none()
        })
    }
    /// A claim that remainders are equal, mostly by algebra. Other parts of it go to the solver, one by one.
    fn same_rests(&mut self, mut facts: Vec<T>, goal: T) -> Verdict {
        let mut done: Vec<(T, T)> = vec![];
        let equal = equal_rests(&facts);
        // A long remainder in the claim is often one of numbers that a fact names, such as the results of a call.
        let mut short: Vec<T> = equal.iter().flat_map(|(a, b)| [*a, *b]).filter(|m| {
            let N::Mod(_, _, x) = node(*m) else { unreachable!() };
            parts_of(x).iter().all(|x| matches!(node(*x), N::Var(..) | N::Bv(..)))
        }).collect();
        short.sort();
        short.dedup();
        for claim in conjuncts(goal) {
            let same = match node(claim) {
                N::Eq(a, b) => match (node(a), node(b)) {
                    (N::Part(i, a), N::Part(j, b)) if i == j => Some((a, b)),
                    _ => None,
                },
                _ => None,
            };
            if same.is_some_and(|s| done.contains(&s)) {
                continue;
            }
            if let Some((a, b)) = same {
                if self.congruent(&facts, &equal, a, b) {
                    done.push((a, b));
                    continue;
                }
            }
            let mut claim = claim;
            for m in rests_in(claim) {
                let is = short.iter().rev().find(|s| **s != m && !short.contains(&m) && self.congruent(&facts, &equal, m, **s));
                if let (Some(is), N::Mod(k, ..)) = (is, node(m)) {
                    let parts = (0..parts_for(k)).map(|j| (part(j as u8, m), part(j as u8, *is)));
                    let mut to = parts.chain([(m, *is)]).collect();
                    claim = subst(claim, &mut to);
                }
            }
            // What is known about other remainders does not help here, and there may be too many of them.
            let ours = rests_in(claim);
            let near = facts.iter().copied().filter(|f| rests_in(*f).iter().all(|m| ours.contains(m)));
            let ask: Vec<T> = near.chain([not(claim)]).collect();
            match self.sat(&ask, &[]) {
                Verdict::Proved => facts.push(claim),
                v => return v,
            }
        }
        Verdict::Proved
    }
    /// Do the facts make the numbers in two remainders differ by a multiple of the divisor? What a sum drops when it
    /// passes 2^64 is an unknown of its own here. The solver is only asked whether those that are left can be other than 0.
    fn congruent(&mut self, facts: &[T], equal: &[(T, T)], a: T, b: T) -> bool {
        let (N::Mod(k, c, a), N::Mod(k2, c2, b)) = (node(a), node(b)) else { return false };
        let same = (k, c) == (k2, c2);
        let mut ring = Ring::new(k, c);
        let Some(left) = same.then(|| ring.difference(a, b)).flatten() else { return false };
        let equal: Vec<(T, T)> = equal.iter().filter_map(|(a, b)| match (node(*a), node(*b)) {
            (N::Mod(k2, c2, a), N::Mod(_, _, b)) if (k, c) == (k2, c2) => Some((a, b)),
            _ => None,
        }).collect();
        let Some(mut left) = ring.settled(left, &equal) else { return false };
        let mut open: Vec<T> = left.keys().flatten().copied().collect();
        open.sort();
        open.dedup();
        let may = |t: &T| matches!(node(*t), N::Ite(..) | N::MulHigh(..) | N::Ext(..));
        if !left.keys().all(|p| p.iter().any(may)) {
            return false;
        }
        for t in open.into_iter().filter(may) {
            if left.keys().any(|p| p.contains(&t)) && self.is_zero(facts, t) {
                left.retain(|p, _| !p.contains(&t));
            }
        }
        left.is_empty()
    }
    fn is_zero(&mut self, facts: &[T], t: T) -> bool {
        let mut memo = HashMap::new();
        let ask: Vec<T> = facts.iter().copied().chain([not(eq(t, bv(width(t), 0)))]).map(|t| written(t, &mut memo)).collect();
        self.steps = SHIFTED;
        // With any numbers in place of products, as in `sat`. The products themselves would only use up the budget.
        let v = match without_products(&ask, &[]) {
            Some(free) => self.sat_with(&free.asserts, &[], false),
            None => self.sat(&ask, &[]),
        };
        self.steps = self.most;
        v == Verdict::Proved
    }
    /// The facts with the name of a number that was loaded with others, one of `four`, in place of what it was loaded from. A line such as `work[64] == low(r[i])`
    /// then gives the number a value, as `rax == low(r[i])` does for a register. What follows is only what was known.
    fn by_names(&mut self, facts: Vec<T>, four: &HashSet<T>) -> Vec<T> {
        let loaded = |f: &T| match node(*f) {
            N::Eq(v, from) if matches!(node(v), N::Var(32, _)) && matches!(node(from), N::Cat(..)) && reads_memory(from) => Some((from, v)),
            _ => None,
        };
        let mut names: HashMap<T, T> = HashMap::new();
        for (from, v) in facts.iter().filter_map(loaded).filter(|(_, v)| four.contains(v)) {
            names.entry(from).or_insert(v);
        }
        if names.is_empty() {
            return facts;
        }
        let Some((goal, known)) = facts.split_last() else { return facts };
        // `work[i] == old work[i]` for the places that were read, without the condition that they are in the range.
        let numbers: Vec<T> = known.iter().filter(|t| !reads_memory(**t)).copied().collect();
        let about: Vec<T> = known.iter().filter(|t| matches!(node(**t), N::Disj(..)) && any_node(**t, |n| matches!(n, N::Cat(..))) && reads_memory(**t)).copied().collect();
        let mut settled = self.cases(&numbers, &about, false);
        let mut valued = HashSet::new();
        let mut out: Vec<T> = vec![];
        let first = |f: &T| loaded(f).is_some_and(|(from, v)| names.get(&from) == Some(&v));
        let mut by_name = names.clone();
        for f in known.iter().filter(|f| !first(f)) {
            let now = if matches!(node(*f), N::Disj(..)) { subst(*f, &mut settled) } else { *f };
            let now = subst(now, &mut by_name);
            if let N::Eq(a, b) = node(now) {
                for (v, is) in [(a, b), (b, a)] {
                    if let N::Zx(64, v) = node(v) {
                        if matches!(node(v), N::Var(32, _)) && !variables(is, |n| matches!(n, N::Var(..))).contains(&v) && valued.insert(v) {
                            out.push(eq(v, ext(31, 0, is)));
                            break;
                        }
                    }
                }
            }
            out.push(now);
        }
        // Without a better value it is what was loaded.
        let others = known.iter().filter(|f| first(f) && loaded(f).is_some_and(|(_, v)| !valued.contains(&v)));
        others.copied().chain(out).chain([subst(*goal, &mut by_name)]).collect()
    }
    /// The same facts, with the numbers in places of elements that can have one value only written as that value: after the
    /// last pass of a loop, `k < 10` and `k + 1 >= 10` make `k` 9.
    fn pinned(&mut self, facts: &[T]) -> Vec<T> {
        // A product would only make the question hard: places are found without them.
        let numbers: Vec<T> = facts.iter().filter(|t| !reads_memory(**t) && !multiplies(**t)).copied().collect();
        let places = elements(facts, &mut HashSet::new()).into_iter().flat_map(|e| kids(node(e)));
        let vars: HashSet<T> = places.flat_map(|i| variables(i, |n| matches!(n, N::Var(64, _)))).collect();
        let mut vars: Vec<T> = vars.into_iter().collect();
        if vars.is_empty() {
            return facts.to_vec();
        }
        vars.sort();
        let Verdict::Refuted(guess) = self.sat(&numbers, &vars) else { return facts.to_vec() };
        let mut memo = HashMap::new();
        for (v, k) in vars.into_iter().zip(guess) {
            let mut ask = numbers.clone();
            ask.push(not(eq(v, b64(k))));
            if self.sat(&ask, &[]) == Verdict::Proved {
                memo.insert(v, b64(k));
            }
        }
        facts.iter().map(|t| subst(*t, &mut memo)).filter(|t| as_bool(*t) != Some(true)).collect()
    }
    /// The comparisons of numbers in these terms whose answer the facts settle, with the answer. If all together are too
    /// much for the solver, then one by one, but only if `each`.
    fn cases(&mut self, facts: &[T], terms: &[T], each: bool) -> HashMap<T, T> {
        let open = comparisons(terms);
        if open.is_empty() {
            return HashMap::new();
        }
        // What holds in one case that fits the facts is the guess, for all at once.
        let show: Vec<T> = open.iter().map(|c| ite(*c, b64(1), b64(0))).collect();
        let Verdict::Refuted(guess) = self.sat(facts, &show) else { return HashMap::new() };
        let mut says: Vec<(T, bool)> = open.into_iter().zip(guess).map(|(c, v)| (c, v == 1)).collect();
        loop {
            let all = says.iter().map(|(c, yes)| if *yes { *c } else { not(*c) }).fold(bool(true), conj);
            let mut ask = facts.to_vec();
            ask.push(not(all));
            let show: Vec<T> = says.iter().map(|(c, _)| ite(*c, b64(1), b64(0))).collect();
            match self.sat(&ask, &show) {
                Verdict::Proved => break,
                // Those that are otherwise in another case are not settled.
                Verdict::Refuted(now) => {
                    let mut now = now.into_iter();
                    says.retain(|(_, yes)| now.next() == Some(*yes as u64));
                }
                _ if each => {
                    says.retain(|(c, yes)| self.holds(facts, if *yes { *c } else { not(*c) }));
                    break;
                }
                _ => return HashMap::new(),
            }
        }
        says.into_iter().map(|(c, yes)| (c, bool(yes))).collect()
    }
}

/// Which facts with `forall` a question gets, and at which indexes.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// All of them, at every index in play.
    All,
    /// The same, but only one step of each sequence is worked out.
    Once,
    /// Also where a fact such as `buf[i + 1] == old buf[i]` speaks of the goal's elements.
    Shifted,
    /// Only those about the memory that the goal reads, where the goal reads it.
    Own,
    /// Only at the place that the goal is about.
    Here,
    /// Only at the places that are handed over.
    Given,
    /// The same, and only the steps of sequences that the goal needs.
    Few,
    /// All of them, and only the steps from the goal's elements back to those that the facts speak of.
    Back,
    /// All of them, and only to see whether the claim is a sum of what they say about bits.
    Bits,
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
/// Is it a claim about every element of a sequence in a range?
fn follows(g: &Formula) -> bool {
    matches!(g.vars[..], [v] if any_node(g.m, |n| matches!(n, N::Seq(_, i) if mentions(i, v))))
}

/// The end of the range in a claim about all `v` in `a..b`: `b` in the condition `v < b`. The range is the first condition
/// of every `forall`, and this takes the first that it finds, so nothing may be put before it: see `prove_back`.
fn bound(t: T, v: T, condition: bool) -> Option<T> {
    match node(t) {
        N::Ult(a, b) => (condition && a == v && !mentions(b, v)).then_some(b),
        N::Not(a) => bound(a, v, !condition),
        N::Conj(a, b) | N::Disj(a, b) => bound(a, v, condition).or_else(|| bound(b, v, condition)),
        _ => None,
    }
}
/// Whether a claim about a few hundred places at most is true at each of them by arithmetic alone.
fn each_place(goal: &Formula) -> bool {
    const MOST: u64 = 256;
    let [v] = goal.vars[..] else { return false };
    let end = either(goal.m).into_iter().find_map(|t| match node(t) {
        N::Not(c) => match node(c) {
            N::Ult(a, b) if a == v => as_const(b),
            _ => None,
        },
        _ => None,
    });
    end.is_some_and(|end| end <= MOST && (0..end).all(|k| as_bool(goal.at(&[bv(64, k)]).m) == Some(true)))
}
/// The claims of which one is to hold.
fn either(t: T) -> Vec<T> {
    match node(t) {
        N::Disj(a, b) => [either(a), either(b)].concat(),
        N::Not(a) => match node(a) {
            N::Conj(b, c) => [either(not(b)), either(not(c))].concat(),
            _ => vec![t],
        },
        _ => vec![t],
    }
}
/// Claims that together say the same as `t`: `a => b && c` is `a => b` and `a => c`.
fn parts(t: T) -> Vec<T> {
    match node(t) {
        N::Conj(a, b) => [parts(a), parts(b)].concat(),
        N::Disj(a, b) => match (parts(a), parts(b)) {
            (a, b) if a.len() * b.len() <= 16 => a.iter().flat_map(|a| b.iter().map(|b| disj(*a, *b))).collect(),
            _ => vec![t],
        },
        _ => vec![t],
    }
}
fn any_node(t: T, is: impl Fn(N) -> bool) -> bool {
    let (mut todo, mut seen) = (vec![t], HashSet::new());
    while let Some(t) = todo.pop() {
        if is(node(t)) {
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
/// The places of the elements that a term reads. Where a place is a number, its size is not known, so it is tried as
/// that of a byte and of 4 or 8 bytes. Also the places of its elements of sequences.
fn places(t: T) -> Vec<T> {
    let mut out = vec![];
    for at in reads(t) {
        let (base, n) = base_plus(at);
        let found = match base {
            None => [0, 2, 3].into_iter().filter(|k| n % (1 << k) == 0).map(|k| b64(n >> k)).collect(),
            Some(p) => match node(p) {
                N::Cat(high, none) if as_const(none) == Some(0) => match node(high) {
                    N::Ext(_, 0, x) if n % (1 << width(none)) == 0 => vec![add(x, b64((n as i64 >> width(none)) as u64))],
                    // A later byte of an element.
                    N::Ext(_, 0, _) => vec![],
                    _ => vec![at],
                },
                _ if n != 0 && n < 8 => vec![],
                _ => vec![at],
            },
        };
        for p in found {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    for e in elements(&[t], &mut HashSet::new()) {
        if let N::Seq(_, i) = node(e) {
            if !out.contains(&i) {
                out.push(i);
            }
        }
    }
    out
}
/// The memory variables in a term.
fn arrays(t: T) -> HashSet<T> {
    variables(t, |n| matches!(n, N::ArrVar(_)))
}

fn variables(t: T, include: impl Fn(N) -> bool) -> HashSet<T> {
    let (mut todo, mut seen, mut out) = (vec![t], HashSet::new(), HashSet::new());
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            if include(node(t)) {
                out.insert(t);
            }
            todo.extend(kids(node(t)));
        }
    }
    out
}

/// If the claim is that a number is below 2^k, as `x <= 0xffffffff` is, the bits from k on.
fn no_bits_above(claim: T) -> Option<T> {
    let (x, most) = match node(claim) {
        N::Ult(x, end) => (x, as_const(end)?.checked_sub(1)?),
        N::Not(c) => match node(c) {
            N::Ult(most, x) => (x, as_const(most)?),
            _ => return None,
        },
        _ => return None,
    };
    let k = most.count_ones() as u8;
    (most == mask(k.max(1)) && k > 0 && k < width(x)).then(|| ext(width(x) - 1, k, x))
}
/// The parts of `a || b || c`, in this order.
fn disjuncts(t: T) -> Vec<T> {
    let (mut todo, mut out) = (vec![t], vec![]);
    while let Some(t) = todo.pop() {
        match node(t) {
            N::Disj(a, b) => todo.extend([b, a]),
            _ => out.push(t),
        }
    }
    out
}
/// The parts of `a && b && c`, in this order.
pub fn conjuncts(t: T) -> Vec<T> {
    let (mut todo, mut out) = (vec![t], vec![]);
    while let Some(t) = todo.pop() {
        match node(t) {
            N::Conj(a, b) => todo.extend([b, a]),
            _ => out.push(t),
        }
    }
    out
}

/// Is there a product of two unknown numbers in it, or a division?
fn multiplies(t: T) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![t];
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            match node(t) {
                N::Mul(a, b) | N::MulHigh(a, b) if as_const(a).or(as_const(b)).is_none() => return true,
                N::Udiv(..) | N::Urem(..) => return true,
                n => todo.extend(kids(n)),
            }
        }
    }
    false
}

/// What is true of the upper half of a product, and of its lower half: (2^64 - 1)^2 is
/// 2^64 - 2 in the upper one and 1 in the lower one, and nothing is larger.
pub fn of_product(low: Option<T>, high: T) -> Vec<T> {
    let most = b64(u64::MAX - 1);
    let mut all = vec![ule(high, most)];
    all.extend(low.map(|low| implies(eq(high, most), ule(low, b64(1)))));
    all
}
/// How many of the highest bits are 0, by the way it is written or by a fact about it.
pub fn high_zeros(t: T, facts: &[T]) -> u8 {
    let above = |m: T| as_const(m).map_or(0, |m| m.leading_zeros() as u8);
    let written = match node(t) {
        N::And(a, m) => above(m).max(above(a)),
        N::Zx(_, x) => 64 - width(x),
        _ => 0,
    };
    let said = facts.iter().map(|f| match node(*f) {
        // `t & m == t`
        N::Eq(a, b) => [(a, b), (b, a)].into_iter().map(|(a, b)| match node(a) {
            N::And(x, m) if b == t && x == t => above(m),
            _ => 0,
        }).max().unwrap(),
        N::Ult(a, m) if a == t => above(m),
        N::Not(f) => match node(f) {
            N::Ult(m, a) if a == t => above(m),
            _ => 0,
        },
        _ => 0,
    });
    said.fold(written, u8::max)
}
/// What is true of a product if the highest `k` bits of `b` are 0. It then is no more than `a` moved up.
pub fn of_small(a: T, b: T, k: u8, low: Option<T>, high: Option<T>) -> Vec<T> {
    assert!(width(a) == 64 && width(b) == 64);
    if !(1..64).contains(&k) {
        return vec![];
    }
    let small = eq(shr(a, k), b64(0));
    let low = low.map(|low| implies(small, ule(low, shl(a, 64 - k))));
    high.map(|high| ule(high, shr(a, k))).into_iter().chain(low).collect()
}
/// What is true of the quotient and the remainder of a by b.
/// By a constant, nothing else is.
pub fn of_division(a: T, b: T, quot: T, rem: T) -> Vec<T> {
    let zero = b64(0);
    if let Some(c) = as_const(b).filter(|c| *c > 0) {
        return vec![ule(quot, b64(u64::MAX / c)), ult(rem, b), eq(a, add(mul(quot, b), rem)), ule(mul(quot, b), a)];
    }
    let real = not(eq(b, zero));
    vec![
        implies(real, conj(ult(rem, b), ule(quot, a))),
        implies(conj(ult(b64(1), b), not(eq(a, zero))), ult(quot, a)),
        // A quotient of 0 is one of a smaller number by a larger one.
        implies(ult(a, b), conj(eq(quot, zero), eq(rem, a))),
        implies(conj(real, eq(quot, zero)), ult(a, b)),
    ]
}

/// The remainders in a term, and those in them after them.
fn rests_in(t: T) -> Vec<T> {
    let (mut todo, mut seen, mut out) = (vec![t], HashSet::new(), vec![]);
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            if let N::Mod(..) = node(t) {
                out.push(t);
            }
            todo.extend(kids(node(t)));
        }
    }
    out
}
/// The remainders that the facts call equal, in all their parts.
fn equal_rests(facts: &[T]) -> Vec<(T, T)> {
    let mut parts: Vec<(T, T, Vec<u8>)> = vec![];
    for f in facts.iter().flat_map(|f| conjuncts(*f)) {
        let N::Eq(a, b) = node(f) else { continue };
        let (N::Part(i, a), N::Part(j, b)) = (node(a), node(b)) else { continue };
        if i == j {
            match parts.iter_mut().find(|p| (p.0, p.1) == (a, b)) {
                Some(p) => p.2.push(i),
                None => parts.push((a, b, vec![i])),
            }
        }
    }
    let all = |m: T, m2: T, found: &[u8]| match (node(m), node(m2)) {
        (N::Mod(k, c, _), N::Mod(k2, c2, _)) => (k, c) == (k2, c2) && (0..parts_for(k)).all(|j| found.contains(&(j as u8))),
        _ => false,
    };
    parts.into_iter().filter(|(a, b, found)| all(*a, *b, found)).map(|(a, b, _)| (a, b)).collect()
}
/// Is this the remainder of a number with a product of unknown numbers or another remainder in it?
fn multiplied(m: T) -> bool {
    let known = |t: T| !any_node(t, |n| matches!(n, N::Var(..) | N::Seq(..) | N::Sel(..)));
    let N::Mod(_, _, x) = node(m) else { unreachable!() };
    any_node(x, |n| match n {
        N::Times(a, b) | N::Mul(a, b) | N::MulHigh(a, b) => !known(a) && !known(b),
        N::Part(..) | N::Mod(..) => true,
        _ => false,
    })
}
/// The question with a free number for each part of the remainder of a long number, and how many such remainders there are.
/// Of the highest part it knows how many bits it has.
/// With `sums`, remainders of sums stay as they are.
fn without_rests(asserts: &[T], sums: bool) -> (Vec<T>, usize) {
    let (mut todo, mut seen) = (asserts.to_vec(), HashSet::new());
    let (mut rests, mut memo, mut out) = (HashSet::new(), HashMap::new(), vec![]);
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        match node(t) {
            // What the remainder is of, with other remainders in it, is no matter here.
            N::Part(j, m) if !sums || multiplied(m) => {
                let N::Mod(k, ..) = node(m) else { unreachable!() };
                let v = var(64);
                if j as u16 == k / 64 {
                    out.push(ule(v, b64(mask((k % 64) as u8))));
                }
                rests.insert(m);
                memo.insert(t, v);
            }
            n => todo.extend(kids(n)),
        }
    }
    out.extend(asserts.iter().map(|t| subst(*t, &mut memo)));
    (out, rests.len())
}
/// A question without products. If it is `exact`, its answer is that of the first one.
struct Free {
    asserts: Vec<T>,
    show: Vec<T>,
    exact: bool,
}
/// The question with a free number for each product of two unknown numbers, for its upper
/// half, and for quotients and remainders. Of these it only knows what the two functions above
/// say. Multiplying is what solvers are worst at, and to compare two sums of the same products
/// nobody has to.
fn without_products(asserts: &[T], show: &[T]) -> Option<Free> {
    type Pair = (bool, T, T, [Option<T>; 2]);
    fn go(t: T, memo: &mut HashMap<T, T>, pairs: &mut Vec<Pair>) {
        if memo.contains_key(&t) {
            return;
        }
        let n = node(t);
        kids(n).into_iter().for_each(|k| go(k, memo, pairs));
        let (divides, second, a, b) = match n {
            N::Mul(a, b) if width(t) == 64 => (false, 0, a, b),
            N::MulHigh(a, b) => (false, 1, a, b),
            N::Udiv(a, b) if width(t) == 64 => (true, 0, a, b),
            N::Urem(a, b) if width(t) == 64 => (true, 1, a, b),
            _ => {
                subst(t, memo);
                return;
            }
        };
        let (a, b) = (subst(a, memo), subst(b, memo));
        let [x, y] = [a, b].map(|t| as_const(t).is_some());
        if x && y || !divides && (x || y) {
            subst(t, memo);
            return;
        }
        let same = |p: &Pair| p.0 == divides && ((p.1, p.2) == (a, b) || !divides && (p.1, p.2) == (b, a));
        let k = pairs.iter().position(same).unwrap_or_else(|| {
            pairs.push((divides, a, b, [None, None]));
            pairs.len() - 1
        });
        let v = *pairs[k].3[second].get_or_insert_with(|| var(64));
        memo.insert(t, v);
    }
    if !asserts.iter().any(|t| multiplies(*t)) {
        return None;
    }
    // Two names for one number would make two products of one.
    let mut memo = words(asserts, show, false);
    let mut show: Vec<T> = show.iter().map(|t| subst(*t, &mut memo)).collect();
    let mut asserts: Vec<T> = asserts.iter().flat_map(|t| conjuncts(subst(*t, &mut memo))).collect();
    for k in 0..asserts.len() {
        let N::Eq(a, b) = node(asserts[k]) else { continue };
        let (v, is) = if matches!(node(a), N::Var(..)) { (a, b) } else { (b, a) };
        if matches!(node(v), N::Var(..)) && !mentions(is, v) {
            let mut to = HashMap::from([(v, is)]);
            asserts.iter_mut().chain(&mut show).for_each(|t| *t = subst(*t, &mut to));
        }
    }
    let (mut memo, mut pairs) = (HashMap::new(), vec![]);
    asserts.iter().chain(&show).for_each(|t| go(*t, &mut memo, &mut pairs));
    let mut out: Vec<T> = asserts.iter().map(|t| subst(*t, &mut memo)).collect();
    let mut divided: Vec<[T; 4]> = vec![];
    for (divides, a, b, [first, second]) in &pairs {
        if *divides {
            let [quot, rem] = [first, second].map(|t| t.unwrap_or_else(|| var(64)));
            out.extend(of_division(*a, *b, quot, rem));
            // Equal numbers, perhaps written in two ways, have equal results.
            for [a2, b2, quot2, rem2] in &divided {
                out.push(implies(conj(eq(*a, *a2), eq(*b, *b2)), conj(eq(quot, *quot2), eq(rem, *rem2))));
            }
            divided.push([*a, *b, quot, rem]);
        } else {
            out.extend(second.iter().flat_map(|high| of_product(*first, *high)));
            for (a, b) in [(*a, *b), (*b, *a)] {
                out.extend(of_small(a, b, high_zeros(b, &asserts), *first, *second));
            }
        }
    }
    let exact = pairs.iter().all(|p| p.0 && as_const(p.2).is_some_and(|c| c > 0));
    let show = show.iter().map(|t| subst(*t, &mut memo)).collect();
    (!pairs.is_empty()).then_some(Free { asserts: out, show, exact })
}

/// i - k, in the one form that all bytes of an element share.
fn back(i: T, k: u64) -> T {
    let (base, more) = base_plus(i);
    let c = b64(more.wrapping_sub(k));
    base.map_or(c, |b| add(b, c))
}

/// A read of whole elements after writes of whole elements, as choices: the value written last
/// at this place, or else what was there. Then the array itself is only read, see `words`.
fn without_stores(t: T, bytes: bool, memo: &mut HashMap<T, T>) -> T {
    fn look(m: T, i: T, bytes: bool, left: u32) -> Option<T> {
        match node(m) {
            N::Store(a, j, v) if left > 0 && (bytes || low_bits(j).0 > 0) => {
                let k = low_bits(i).0.min(low_bits(j).0).min(3);
                let k = low_bits(i).1 & mask(k);
                // `sel` has passed by the writes to other bytes of an element.
                match sel(m, i) {
                    x if node(x) != N::Sel(m, i) => match node(x) {
                        N::Sel(m, i) => look(m, i, bytes, left - 1),
                        _ => Some(x),
                    },
                    _ => Some(ite(eq(back(i, k), back(j, k)), v, look(a, i, bytes, left - 1)?)),
                }
            }
            N::ArrVar(_) => Some(sel(m, i)),
            _ => None,
        }
    }
    if let Some(r) = memo.get(&t) {
        return *r;
    }
    for k in kids(node(t)) {
        without_stores(k, bytes, memo);
    }
    let r = subst(t, memo);
    let r = match node(r) {
        N::Sel(m, i) if (bytes || low_bits(i).0 > 0) && matches!(node(m), N::Store(..)) => look(m, i, bytes, 32).unwrap_or(r),
        _ => r,
    };
    memo.insert(t, r);
    r
}

/// Memory that the question reads only at fixed places, such as a region of two words,
/// is no more than a few free numbers. For each byte read there, the same byte of a
/// 64-bit variable for its word. Where the places are not fixed, but each is a known byte of
/// some element of 2, 4 or 8 bytes, whole elements are read from an unknown function instead.
/// Such elements never overlap, so any function will do, and nothing is lost.
/// The same works byte by byte, with only the lowest byte of each number in use, but only if `bytes`:
/// it takes most questions longer, and a few much shorter.
fn words(asserts: &[T], show: &[T], bytes: bool) -> HashMap<T, T> {
    let mut todo: Vec<T> = asserts.iter().chain(show).copied().collect();
    let mut seen = HashSet::new();
    // Lists, not maps, so that the same question always gets the same text.
    let mut read: Vec<(T, Vec<(T, T)>)> = vec![];
    let mut other = HashSet::new();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        match node(t) {
            N::Sel(a, i) if matches!(node(a), N::ArrVar(_)) => {
                match read.iter_mut().find(|r| r.0 == a) {
                    Some(r) => r.1.push((t, i)),
                    None => read.push((a, vec![(t, i)])),
                }
                todo.push(i);
            }
            // Reached on its own, so by some other use than the one above.
            N::ArrVar(_) => {
                other.insert(t);
            }
            n => todo.extend(kids(n)),
        }
    }
    let mut out: Vec<(T, T)> = vec![];
    for (a, all) in read.into_iter().filter(|r| !other.contains(&r.0)) {
        let mut word = HashMap::new();
        let fixed = all.iter().all(|r| as_const(r.1).is_some());
        let known = all.iter().map(|r| low_bits(r.1).0).min().unwrap().min(3);
        for (t, i) in all {
            let (w, k) = match as_const(i) {
                Some(i) if fixed => (*word.entry(i / 8).or_insert_with(|| var(64)), (i % 8) as u8),
                _ if bytes || known > 0 => {
                    let k = low_bits(i).1 & mask(known);
                    (elem(a, back(i, k)), k as u8)
                }
                _ => continue,
            };
            out.push((t, ext(8 * k + 7, 8 * k, w)));
        }
    }
    // A place can itself be read from memory, as in `link[head[0]]`.
    loop {
        let mut memo: HashMap<T, T> = out.iter().copied().collect();
        let old = out.clone();
        out.iter_mut().for_each(|(_, r)| *r = subst(*r, &mut memo));
        if out == old {
            return memo;
        }
    }
}

/// The whole answer of Bitwuzla to the question that Z3 got, or what went wrong.
fn ask_second(path: &str, text: &str, halt: &Option<Arc<AtomicBool>>) -> Result<String, String> {
    let (_, q) = text.split_once("(set-logic").ok_or("no question")?;
    let mut p = Proc::start(path, &SECOND_LIMITS).map_err(|e| e.to_string())?;
    // It reads everything before it answers, so this cannot block both sides.
    p.send(&format!("(set-logic{q}")).map_err(|e| e.to_string())?;
    p.close();
    Ok(p.lines(halt, WORK, HANG)?.join(" "))
}

/// The facts, and what the definitions of their sequences say about each element in them, up
/// to `steps` elements back, only for the `wanted` sequences if there are any. Also whether more steps would add anything.
fn with_steps(facts: &[T], steps: usize, wanted: Option<&HashSet<u32>>) -> (Vec<T>, bool) {
    const MOST: usize = 400;
    let mut out = facts.to_vec();
    let mut seen = HashSet::new();
    let mut from = 0;
    for _ in 0..steps {
        let found = elements(&out[from..], &mut seen);
        from = out.len();
        let found = found.into_iter().filter(|t| wanted.is_none_or(|w| matches!(node(*t), N::Seq(s, _) if w.contains(&s))));
        out.extend(found.take(MOST).map(unfold).filter(|t| as_bool(*t) != Some(true)));
    }
    let more = !elements(&out[from..], &mut seen).is_empty();
    (out, more)
}
/// `one_form`, or `narrow`, which works with as few bits as it can.
type Tidy = fn(T, &mut HashMap<T, T>) -> T;
/// Puts in place of an element what its step says it is, after the elements that the step speaks of.
fn write_out(e: T, means: &mut HashMap<T, T>, memo: &mut HashMap<T, T>, tidy: Tidy) {
    if let Some(v) = means.remove(&e) {
        for before in elements(&[v], &mut HashSet::new()) {
            write_out(before, means, memo, tidy);
        }
        let v = tidy(v, memo);
        memo.insert(e, v);
    }
}
/// A comparison that decides something in one of two remainders which the claim says are equal, and not in the other.
fn one_sided(goal: T) -> Option<T> {
    conjuncts(goal).into_iter().find_map(|c| match node(c) {
        N::Eq(a, b) => match (node(a), node(b)) {
            (N::Part(_, a), N::Part(_, b)) => {
                let [a, b] = [a, b].map(|t| comparisons(&[t]));
                a.iter().find(|c| !b.contains(c)).or(b.iter().find(|c| !a.contains(c))).copied()
            }
            _ => None,
        },
        _ => None,
    })
}
/// The comparisons of numbers in these terms.
fn comparisons(terms: &[T]) -> Vec<T> {
    let (mut todo, mut seen, mut out) = (terms.to_vec(), HashSet::new(), vec![]);
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            match node(t) {
                N::Eq(..) | N::Ult(..) if !reads_memory(t) => out.push(t),
                n => todo.extend(kids(n)),
            }
        }
    }
    out
}
/// Are there elements in the goal that lead back to known ones in more than one step? A look at the terms alone.
fn leads_back(goal: T, known: &HashSet<T>, most: usize, one: bool) -> bool {
    const MOST: usize = 700;
    let mut seen = known.clone();
    let mut now = elements(&[goal], &mut seen);
    let mut count = 0;
    for step in 0..most {
        let steps: Vec<T> = now.iter().map(|t| unfold(*t)).collect();
        if (step > 0 || one) && elements(&steps, &mut HashSet::new()).iter().any(|e| known.contains(e)) {
            return true;
        }
        now = elements(&steps, &mut seen);
        count += now.len();
        // All the way back to where the sequence begins: a few steps are no trouble for the solver.
        if now.is_empty() || count > MOST {
            return count <= MOST && step >= 8;
        }
    }
    false
}
/// What to put in place of each variable that one of the facts gives a value. First those whose value speaks only of older
/// variables, then others, as `rax == s[rbp]` at the head of a loop, unless that would lead back to the variable itself.
fn written_out(facts: &[T], tidy: Tidy) -> HashMap<T, T> {
    let inside = |t: T| variables(t, |n| matches!(n, N::Var(..)));
    let mut is: HashMap<T, T> = HashMap::new();
    for any in [false, true] {
        for f in facts {
            let N::Eq(a, b) = node(*f) else { continue };
            let fits = |v: T, t: T| matches!(node(v), N::Var(..)) && !is.contains_key(&v) && if any {
                let (mut todo, mut seen) = (vec![t], HashSet::new());
                while let Some(t) = todo.pop() {
                    let new: Vec<T> = inside(t).into_iter().filter(|x| seen.insert(*x)).collect();
                    todo.extend(new.iter().filter_map(|x| is.get(x)));
                }
                !seen.contains(&v)
            } else {
                inside(t).iter().all(|x| *x < v)
            };
            if let Some((v, t)) = [(a, b), (b, a)].into_iter().find(|(v, t)| fits(*v, *t)) {
                is.insert(v, t);
            }
        }
    }
    // Each after those that its value speaks of.
    let mut memo = HashMap::new();
    let mut todo: Vec<T> = is.keys().copied().collect();
    todo.sort_by(|a, b| b.cmp(a));
    while let Some(v) = todo.last().copied() {
        let mut first: Vec<T> = inside(is[&v]).into_iter().filter(|x| is.contains_key(x) && !memo.contains_key(x)).collect();
        if first.is_empty() {
            todo.pop();
            if !memo.contains_key(&v) {
                let t = tidy(is[&v], &mut memo);
                memo.insert(v, t);
            }
        } else {
            first.sort();
            todo.extend(first);
        }
    }
    memo
}
/// The sequences whose elements are in a term.
fn elements_of(t: T) -> HashSet<u32> {
    let of = |e| if let N::Seq(s, _) = node(e) { Some(s) } else { None };
    elements(&[t], &mut HashSet::new()).into_iter().filter_map(of).collect()
}
/// The sequences that a term speaks of, and those that their steps are defined with.
fn sequences(t: T) -> HashSet<u32> {
    let (mut todo, mut seen, mut out) = (vec![t], HashSet::new(), HashSet::new());
    while let Some(t) = todo.pop() {
        for e in elements(&[t], &mut seen) {
            if let N::Seq(s, _) = node(e) {
                if out.insert(s) {
                    todo.push(unfold(e));
                }
            }
        }
    }
    out
}
/// The condition under which the definition says what an element is, and what it then is.
fn worked_from(e: T) -> Option<(T, T)> {
    let N::Seq(k, i) = node(e) else { return None };
    let (own, d) = defined(k)?;
    let [d] = &d[..] else { return None };
    Some((ule(i, d.end), ite(eq(i, b64(0)), d.first, step_at(d, add(i, b64(u64::MAX)), own))))
}
/// Claims that are enough for these about equal numbers: where the two sides are worked out in the same way, that they are
/// worked out from the same, each in the cases that need it. None if there is nothing to take apart, or too much.
pub fn piece_by_piece(m: T) -> Vec<T> {
    const MOST: usize = 64;
    fn go(when: T, a: T, b: T, seen: &mut HashSet<(T, T, T)>, out: &mut Vec<T>) {
        if a == b || out.len() > MOST || !seen.insert((when, a, b)) {
            return;
        }
        let (x, y) = (kids(node(a)), kids(node(b)));
        match (node(a), node(b)) {
            (N::Ite(c, a, b), N::Ite(d, p, q)) if c == d => {
                go(disj(when, not(c)), a, p, seen, out);
                go(disj(when, c), b, q, seen, out);
            }
            _ if !x.is_empty() && x.len() == y.len() && !matches!(node(a), N::Sel(..) | N::Seq(..)) && x.iter().zip(&y).all(|(x, y)| is_bits(*x) && is_bits(*y) && width(*x) == width(*y)) && rebuilt(a, &y) == b => {
                x.into_iter().zip(y).for_each(|(x, y)| go(when, x, y, seen, out));
            }
            _ => out.push(disj(when, eq(a, b))),
        }
    }
    let mut out = vec![];
    for c in conjuncts(m) {
        let N::Eq(a, b) = node(c) else { return vec![] };
        go(bool(false), a, b, &mut HashSet::new(), &mut out);
    }
    if out.len() > MOST || out.len() == 1 && out[0] == m { vec![] } else { out }
}
/// Is it a number of up to 64 bits?
fn is_about_steps(t: T) -> bool {
    any_node(t, |n| matches!(n, N::Seq(..)))
}
fn is_bits(t: T) -> bool {
    !matches!(node(t), N::Bool(_) | N::Eq(..) | N::Ult(..) | N::Not(_) | N::Conj(..) | N::Disj(..) | N::MulOk(..) | N::SmulOk(..) | N::ArrVar(_) | N::Store(..) | N::Splice(..) | N::Moved(..) | N::Fill(_)) && !is_long(t)
}
/// A claim that is enough for this one about equal numbers: where the two sides are worked out in the same way, that they
/// are worked out from the same. None if it says nothing else.
fn part_by_part(m: T) -> Option<T> {
    fn go(a: T, b: T, out: &mut Vec<T>) {
        let alike = match (node(a), node(b)) {
            (N::Mod(k, c, _), N::Mod(k2, c2, _)) => (k, c) == (k2, c2),
            (N::Part(i, _), N::Part(j, _)) => i == j,
            (N::Plus(..), N::Plus(..)) | (N::Times(..), N::Times(..)) | (N::Long(..), N::Long(..)) => true,
            (N::Add(..), N::Add(..)) | (N::Mul(..), N::Mul(..)) | (N::And(..), N::And(..)) => true,
            _ => false,
        };
        if a == b {
        } else if alike {
            kids(node(a)).into_iter().zip(kids(node(b))).for_each(|(a, b)| go(a, b, out));
        } else {
            let claim = if is_long(a) || is_long(b) { bool(false) } else { eq(a, b) };
            if !out.contains(&claim) {
                out.push(claim);
            }
        }
    }
    let mut out = vec![];
    for c in conjuncts(m) {
        let N::Eq(a, b) = node(c) else { return None };
        go(a, b, &mut out);
    }
    let all = out.into_iter().fold(bool(true), conj);
    (all != m).then_some(all)
}
fn is_long(t: T) -> bool {
    matches!(node(t), N::Zero | N::Long(..) | N::Plus(..) | N::Times(..) | N::Mod(..))
}
/// The same with the elements of these sequences for those of others.
fn of_ours(t: T, same: &HashMap<u32, u32>) -> T {
    let theirs = elements(&[t], &mut HashSet::new()).into_iter().filter_map(|e| match node(e) {
        N::Seq(k, i) => same.get(&k).map(|b| (e, element(*b, of_ours(i, same)))),
        _ => None,
    });
    let mut memo: HashMap<T, T> = theirs.collect();
    if memo.is_empty() { t } else { subst(t, &mut memo) }
}
/// An element at a place written as a number, by the definition of its sequence, back to the first.
fn value_at(k: u32, n: u64) -> T {
    let (from, parts) = defined(k).expect("not the element of a definition itself");
    let d = parts[(k - from) as usize];
    if n == 0 {
        return d.first;
    }
    let step = step_at(&d, b64(n - 1), from);
    let own = elements(&[step], &mut HashSet::new()).into_iter().filter_map(|e| match node(e) {
        N::Seq(k, i) if (from..from + parts.len() as u32).contains(&k) => as_const(i).filter(|i| *i < n).map(|i| (e, value_at(k, i))),
        _ => None,
    });
    let mut own: HashMap<T, T> = own.collect();
    subst(step, &mut own)
}
/// For `swept`: a number that is not worked out from others.
fn is_leaf(t: T) -> bool {
    matches!(node(t), N::Var(..) | N::Sel(..) | N::Seq(..) | N::Elem(..))
}
/// Eight inputs for these, the same each time.
fn made_up(leaves: &[T]) -> Vec<HashMap<T, T>> {
    const INPUTS: u64 = 8;
    let value = |i: usize, t: T, s: u64| bv(width(t), scattered(i as u64 * INPUTS + s) & mask(width(t)));
    (1..=INPUTS).map(|s| leaves.iter().enumerate().map(|(i, t)| (*t, value(i, *t, s))).collect()).collect()
}
/// A number that looks like chance, the same for the same `n`.
fn scattered(n: u64) -> u64 {
    let x = n.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^ x >> 27
}
/// The parts of a term, each after its own parts, and none of those of a leaf.
fn inner_first(t: T, leaf: impl Fn(T) -> bool) -> Vec<T> {
    let (mut todo, mut seen, mut out) = (vec![(t, false)], HashSet::new(), vec![]);
    while let Some((t, done)) = todo.pop() {
        if done {
            out.push(t);
        } else if seen.insert(t) {
            todo.push((t, true));
            if !leaf(t) {
                todo.extend(kids(node(t)).into_iter().rev().map(|k| (k, false)));
            }
        }
    }
    out
}
/// The two with a new variable for each largest part that both have. If these are equal, so are the two.
fn loosened(a: T, b: T, open: bool) -> (T, T) {
    let both: HashSet<T> = nodes(a).intersection(&nodes(b)).copied().collect();
    let (mut todo, mut seen, mut new) = (vec![a, b], HashSet::new(), HashMap::new());
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            let n = node(t);
            // That the upper bits are 0 can matter.
            let bitwise = matches!(n, N::And(..) | N::Or(..) | N::Xor(..));
            if both.contains(&t) && is_bits(t) && !matches!(n, N::Zx(..) | N::Cat(..) | N::Bv(..)) && !(open && bitwise) {
                new.insert(t, var(width(t)));
            } else {
                todo.extend(kids(n));
            }
        }
    }
    (subst(a, &mut new), subst(b, &mut new))
}
/// This term and all its parts.
fn nodes(t: T) -> HashSet<T> {
    let (mut todo, mut seen) = (vec![t], HashSet::new());
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            todo.extend(kids(node(t)));
        }
    }
    seen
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

/// Is it a line of this block about `d[p + i]`? The place of the goal's element is then not tried as `i`.
pub fn tried_at_few(f: &Fact) -> bool {
    f.mem && f.views.is_empty() && !shifts(&f.f, b64(0)).is_empty()
}

/// For a formula with one variable `i`: which `i` makes each element index `i + k`, `i - k`, or a choice of such, be `at`.
fn shifts(f: &Formula, at: T) -> Vec<T> {
    let [i] = f.vars[..] else { return vec![] };
    let (mut todo, mut out) = (f.idx.clone(), vec![]);
    while let Some(ix) = todo.pop() {
        let back = match node(ix) {
            N::Ite(_, a, b) => {
                todo.extend([b, a]);
                continue;
            }
            N::Sub(a, k) if a == i && !mentions(k, i) => add(at, k),
            N::Add(k, a) if a == i && !mentions(k, i) => sub(at, k),
            _ => {
                let k = subst(ix, &mut HashMap::from([(i, b64(0))]));
                if as_const(k) == Some(0) || add(i, k) != ix {
                    continue;
                }
                sub(at, k)
            }
        };
        if !out.contains(&back) {
            out.push(back);
        }
    }
    out
}

/// Places beside `t` that the facts lead to: with a line about `d[i]` and `d[i - 1]`, `t - 1` and `t + 1`.
pub fn beside(facts: &[Fact], t: T) -> Vec<T> {
    let mut out = vec![];
    for f in facts.iter().filter(|f| f.f.vars.len() == 1) {
        let on = f.f.idx.iter().filter(|ix| counts_from(**ix, f.f.vars[0])).map(|ix| subst(*ix, &mut HashMap::from([(f.f.vars[0], t)])));
        for p in on.chain(shifts(&f.f, t)) {
            if p != t && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.truncate(8);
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
    /// The arrays whose elements are functions here.
    elems: Vec<T>,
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
    fn elements(&mut self, a: T) -> usize {
        self.elems.iter().position(|x| *x == a).unwrap_or_else(|| {
            self.text += &format!("(declare-fun e{} ((_ BitVec 64)) (_ BitVec 64))\n", self.elems.len());
            self.elems.push(a);
            self.elems.len() - 1
        })
    }
    fn put(&mut self, t: T) -> String {
        if let Some(s) = self.ids.get(&t) {
            return s.clone();
        }
        // Too long already, so nobody will read it.
        if self.text.len() > LARGEST {
            return String::new();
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
                    N::Udiv(..) => "bvudiv".into(),
                    N::Urem(..) => "bvurem".into(),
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
                    N::Elem(a, _) => format!("e{}", self.elements(a)),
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
    let mut p = Printer { ids: HashMap::new(), text: String::new(), arrays: false, seqs: vec![], elems: vec![] };
    let names: Vec<String> = asserts.iter().map(|a| p.put(*a)).collect();
    let shown = show.iter().map(|a| p.put(*a)).collect();
    let logic = match (p.arrays, p.seqs.is_empty() && p.elems.is_empty()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::elem_off;
    use crate::term::{arr_var, load};

    /// `j != 7 => work[2] == x` gives the loaded number the value `x` only where `j` is known.
    #[test]
    fn a_name_gets_its_value_only_under_its_condition() {
        let (work, j, x, v) = (arr_var(), var(64), var(64), var(32));
        let read = load(work, elem_off(b64(2), 4), 4);
        let is = eq(zx(64, read), and(x, b64(0xffffffff)));
        let given = disj(eq(j, b64(7)), is);
        let value = eq(v, ext(31, 0, and(x, b64(0xffffffff))));
        for (known, found) in [(ult(j, b64(7)), true), (ult(b64(7), j), true), (ult(j, b64(9)), false), (eq(j, b64(7)), false)] {
            let facts = vec![eq(v, read), known, given, eq(x, b64(1))];
            let out = Solver::new().unwrap().by_names(facts, &HashSet::from([v]));
            assert_eq!(out.contains(&value), found, "{out:?}");
        }
        // Nor does it have the value of the first of two possible cases.
        let facts = vec![eq(v, read), ult(j, b64(9)), disj(eq(zx(64, v), b64(3)), eq(j, b64(7))), eq(x, b64(1))];
        let out = Solver::new().unwrap().by_names(facts, &HashSet::from([v]));
        assert!(!out.contains(&eq(v, bv(32, 3))), "{out:?}");
    }
}
