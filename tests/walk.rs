//! The proofs rest on `symex`, which walks a block with unknown numbers. If it misread an
//! instruction, a call or a loop, both solvers would get the same wrong question. Here it is
//! compared with `interp`, which runs the block on real numbers and is itself compared with
//! the CPU (`tests/hardware.rs`): every state that a run passes through must be one of
//! those that the walk allows at that place. Only then does a proof about the walk say
//! anything about the runs.
mod common;
use common::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use tenon::calls::flow_of;
use tenon::check::in_parallel;
use tenon::flow::Flow;
use tenon::interp::{self, Input, Rng, Step, V};
use tenon::long::written;
use tenon::model::{is_log, Flags};
use tenon::solve::{conjuncts, Solver, Verdict};
use tenon::symex::{self, Entry, State, Val};
use tenon::syntax::*;
use tenon::term::*;

/// What the run knows to be true before an instruction.
struct Real {
    /// Registers that the run has written or got as input. The others hold anything.
    regs: BTreeMap<u8, V>,
    flags: Flags,
    mem: Vec<Vec<u8>>,
}

/// Is it a number of its own, which no fact, saved register, entry value, other register or flag of this state speaks of?
fn unknown(t: T, r: u8, e: &Entry, at: &State) -> bool {
    let free = |x: T| subst(x, &mut HashMap::from([(t, b64(0))])) == x;
    let flags = [at.flags.cf, at.flags.zf, at.flags.sf, at.flags.of];
    let regs = at.regs.iter().enumerate().filter(|(k, _)| *k != r as usize).map(|(_, v)| v);
    matches!(node(t), N::Var(..))
        && regs.chain(&at.stack).chain(&e.regs).flat_map(|v| match v {
            Val::Int(x) | Val::Ptr(_, x) => vec![*x],
            Val::Near(_, null, x) => vec![*null, *x],
            Val::Vec(b) => b.to_vec(),
            Val::Wide(b) => b.bytes.to_vec(),
        })
        .chain(flags.into_iter().flatten())
        .chain(at.facts.iter().map(|f| f.f.m))
        .chain(at.mem.iter().copied())
        .all(free)
}

/// Everything that must hold if the run is in this state of the walk, or none if the shape differs.
fn agree(e: &Entry, at: &State, real: &Real, i: &Input, long: bool) -> Option<Vec<T>> {
    let mut to: HashMap<T, T> = HashMap::new();
    let mut must = vec![];
    for (n, v) in &i.ints {
        match node(e.names[n]) {
            N::Var(..) => drop(to.insert(e.names[n], b64(*v))),
            _ => must.push(eq(e.names[n], b64(*v))),
        }
    }
    // What the run found in the other registers, drawn as `launch` in `interp` draws it: if the walk says that a
    // register still holds its entry value, the run must agree.
    let mut junk = Rng(i.mem.iter().map(|m| m.len() as u64).sum());
    for v in &e.regs[..16] {
        let (x, Val::Int(t)) = (junk.next(), *v) else { continue };
        if !e.names.values().any(|n| subst(*n, &mut HashMap::from([(t, b64(0))])) != *n) {
            must.push(eq(t, b64(x)));
        }
    }
    for (r, v) in &real.regs {
        match (*v, at.regs[*r as usize]) {
            (V::Int(v), Val::Int(t)) => must.push(eq(t, b64(v))),
            (V::Ptr(p, off), Val::Ptr(q, t)) if p == q => must.push(eq(t, b64(off))),
            (V::Ptr(p, off), Val::Near(q, null, t)) if p == q => must.extend([not(null), eq(t, b64(off))]),
            (V::Int(0), Val::Near(_, null, _)) => must.push(null),
            (V::Wide(a, b), Val::Wide(t)) => {
                let bytes = [a.to_le_bytes(), b.to_le_bytes()].concat();
                must.extend(t.bytes.iter().zip(&bytes).map(|(t, b)| eq(*t, bv(8, *b as u64))));
                // The numbers beside the bytes must say the same.
                let numbers = bytes.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as u64);
                must.extend(t.numbers().into_iter().flatten().zip(numbers).map(|(t, n)| eq(t, bv(32, n))));
            }
            // A loop or a call has made the register junk for the walk, but this run did not get that far.
            (V::Ptr(..), Val::Int(t)) if unknown(t, *r, e, at) => {}
            // The walk may know less of it, never more.
            (V::Vec(v) | V::Wide(v, _), Val::Vec(t)) => must.extend(t.iter().zip(v.to_le_bytes()).map(|(t, b)| eq(*t, bv(8, b as u64)))),
            _ => return None,
        }
    }
    for (r, w) in [(real.flags.cf, at.flags.cf), (real.flags.zf, at.flags.zf), (real.flags.sf, at.flags.sf), (real.flags.of, at.flags.of)] {
        match (r.and_then(as_bool), w) {
            (Some(r), Some(w)) => must.push(if r { w } else { not(w) }),
            // The walk may know less, never more.
            (None, Some(_)) => return None,
            (_, None) => {}
        }
    }
    for (terms, bytes) in [(&e.mem, &i.mem), (&at.mem, &real.mem)] {
        for (m, bytes) in terms.iter().zip(bytes) {
            must.extend(bytes.iter().enumerate().map(|(k, b)| eq(sel(*m, b64(k as u64)), bv(8, *b as u64))));
        }
    }
    for f in &at.facts {
        // A fact about all elements is tried on the first few.
        let mut all: Vec<Vec<T>> = vec![vec![]];
        for _ in &f.f.vars {
            all = all.iter().flat_map(|p| [0, 1, 2, 3, 7].map(|k| [&p[..], &[b64(k)]].concat())).collect();
        }
        must.extend(all.iter().map(|p| f.f.at(p).m));
    }
    // Definitions of sequences with long numbers, which come in later, speak of the entry values.
    let mut entry: Vec<T> = to.iter().filter(|(t, _)| long && matches!(node(**t), N::Var(64, _))).map(|(t, v)| eq(*t, *v)).collect();
    entry.sort();
    Some(must.into_iter().map(|t| subst(t, &mut to)).filter(|t| as_bool(*t) != Some(true)).chain(entry).collect())
}
/// The same facts with each term that one of them calls a number replaced by that number in the others, which saves the
/// solver from multiplying what is known. The definition says what the elements of a sequence are. If a
/// number is only known by its remainder, the last answer takes the remainder for it.
fn settled(mut facts: Vec<T>) -> [Vec<T>; 2] {
    let mut is: HashMap<T, T> = HashMap::new();
    let mut defined: HashSet<T> = HashSet::new();
    let ends = |facts: &[T], is: &HashMap<T, T>| {
        let mut all: Vec<T> = facts.iter().copied().chain(is.iter().map(|(t, v)| eq(*t, *v))).collect();
        all.sort();
        all
    };
    let mut without = None;
    loop {
        let mut memo = HashMap::new();
        let put = |f: &T| {
            let f = subst(*f, &mut is.clone());
            let mut parts: HashMap<T, T> = nodes(f).into_iter().filter(|t| matches!(node(*t), N::Part(..))).map(|t| (t, written(t, &mut memo))).filter(|p| as_const(p.1).is_some()).collect();
            conjuncts(subst(f, &mut parts))
        };
        facts = facts.iter().flat_map(put).filter(|t| as_bool(*t) != Some(true)).collect();
        let n = is.len() + defined.len();
        let mut rests: HashMap<T, Vec<(T, T)>> = HashMap::new();
        for f in &facts {
            let N::Eq(a, b) = node(*f) else { continue };
            let (t, v) = if as_const(b).is_some() { (a, b) } else { (b, a) };
            if as_const(v).is_none() {
                continue;
            }
            match node(t) {
                N::Seq(..) | N::Var(..) | N::Sel(..) => {
                    is.entry(t).or_insert(v);
                }
                N::Add(x, y) if as_const(y).is_some() && matches!(node(x), N::Var(..)) => {
                    is.entry(x).or_insert(sub(v, y));
                }
                N::Part(_, m) => rests.entry(m).or_default().push((t, v)),
                _ => {}
            }
        }
        if is.len() + defined.len() == n {
            let open: Vec<T> = facts.iter().flat_map(|f| nodes(*f)).filter(|t| matches!(node(*t), N::Seq(_, i) if as_const(i).is_some()) && defined.insert(*t)).collect();
            facts.extend(open.into_iter().map(unfold));
        }
        if is.len() + defined.len() == n {
            let mut found: Vec<Vec<(T, T)>> = rests.values().filter_map(|parts| fitting(parts)).collect();
            found.sort();
            let Some(guess) = found.pop() else {
                let all = ends(&facts, &is);
                return [without.unwrap_or(all.clone()), all];
            };
            without.get_or_insert(ends(&facts, &is));
            is.extend(guess);
        }
    }
}
/// The facts themselves. With long numbers it is too much for the solver to find what the registers held at the last loop
/// head, so there are more versions, each with more said about them. Numbers that fit one of these fit the facts.
fn closer(facts: Vec<T>, long: bool) -> Vec<Vec<T>> {
    if !long {
        // First as they are. The same with each known number put in says what rounds of a cipher the solver would
        // otherwise have to undo.
        let known = settled(facts.clone());
        return [facts].into_iter().chain(known).collect();
    }
    let mut places: Vec<T> = facts.iter().flat_map(|f| nodes(*f)).filter_map(|t| if let N::Seq(_, i) = node(t) { Some(i) } else { None }).filter(|i| matches!(node(*i), N::Var(..))).collect();
    places.sort();
    places.dedup();
    let mut all = settled(facts.clone()).to_vec();
    if let [i] = places[..] {
        all.extend((0..8).flat_map(|k| settled(facts.iter().copied().chain([eq(i, b64(k))]).collect())));
    }
    all
}
/// The facts with each counter of a loop put at each number that it is compared with. After a loop whose counter is gone,
/// the solver does not find it on its own. These are many, so only for a place where nothing else fits.
fn ended(facts: Vec<T>) -> impl Iterator<Item = Vec<T>> {
    let all: HashSet<T> = facts.iter().flat_map(|f| nodes(*f)).collect();
    let counts: HashSet<T> = all.iter().filter_map(|t| if let N::Seq(_, i) = node(*t) { Some(i) } else { None }).flat_map(nodes).filter(|t| matches!(node(*t), N::Var(64, _))).collect();
    let mut ends: Vec<(T, T)> = all.iter().filter_map(|t| if let N::Ult(a, b) | N::Eq(a, b) = node(*t) { Some([(a, b), (b, a)]) } else { None }).flatten().filter(|(t, v)| counts.contains(t) && as_const(*v).is_some()).collect();
    ends.sort();
    ends.dedup();
    ends.into_iter().flat_map(move |(t, v)| settled(facts.iter().copied().chain([eq(t, v)]).collect()))
}
/// Values for the two or three unknowns of a remainder that make its parts these numbers: the numbers themselves, in some order.
fn fitting(parts: &[(T, T)]) -> Option<Vec<(T, T)>> {
    let vars: Vec<T> = nodes(parts[0].0).into_iter().filter(|t| matches!(node(*t), N::Var(64, _))).collect();
    let n = parts.len();
    if vars.len() != n || n > 3 || nodes(parts[0].0).iter().any(|t| matches!(node(*t), N::Seq(..) | N::Sel(..))) {
        return None;
    }
    (0..n * n * n).map(|k| [k % n, k / n % n, k / n / n]).find_map(|order| {
        let to: Vec<(T, T)> = vars.iter().zip(order).map(|(x, k)| (*x, parts[k].1)).collect();
        let put = |t: T| written(subst(t, &mut to.iter().copied().collect()), &mut HashMap::new());
        parts.iter().all(|(t, v)| put(*t) == *v).then_some(to)
    })
}
fn nodes(t: T) -> Vec<T> {
    let (mut todo, mut seen) = (vec![t], HashSet::new());
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            todo.extend(kids(node(t)));
        }
    }
    let mut all: Vec<T> = seen.into_iter().collect();
    all.sort();
    all
}

/// How far this step moves each port's log. A trace lists only the registers of the CPU, so it does not say.
fn logged(kind: &Kind, flow: &Flow, real: &Real) -> Vec<(u8, u64)> {
    let name = match kind {
        Kind::Port { log, .. } => return vec![(*log, 1)],
        Kind::Call(name) => name,
        _ => return vec![],
    };
    let c = &flow.callees[name].b;
    if !c.ins.iter().any(|x| is_log(x.reg.0)) {
        return vec![];
    }
    // The callee on its own, with what this run hands to it.
    let mut i = Input { ints: vec![], mem: vec![] };
    for x in &c.ins {
        match (&x.ty, real.regs[&x.reg.0]) {
            (Ty::Int(w), V::Int(v)) => i.ints.push((x.name.clone(), v & mask(*w))),
            (Ty::Region { len: Len::Num(n), elem: 1, .. }, V::Ptr(m, at)) => i.mem.push(real.mem[m][at as usize..][..*n as usize].to_vec()),
            _ => panic!("`{name}` uses a port and takes something that this test cannot hand over yet"),
        }
    }
    let done = interp::run(c, &flow_of(c, &[]).unwrap_or_else(|d| panic!("{}", d[0].msg)), &i).unwrap().unwrap_or_else(|f| panic!("{}", f.code));
    c.ins.iter().filter(|x| is_log(x.reg.0)).map(|x| if let V::Ptr(_, at) = done.regs[x.reg.0 as usize] { (x.reg.0, at) } else { panic!() }).collect()
}

/// Compare one block on these inputs, at up to `most` places of each run. How many states were found.
fn compare(b: &Block, flow: &Flow, inputs: &[Input], most: usize, r: &mut Rng, sv: &mut Solver) -> usize {
    let e = symex::entry(b);
    let mut found = 0;
    // None where the walk gives up, because there are too many paths.
    let mut known: HashMap<usize, Option<Vec<State>>> = HashMap::new();
    for i in inputs {
        let mut steps: Vec<Step> = vec![];
        interp::run_traced(b, flow, i, true, Some(&mut steps));
        let mut real = Real { regs: BTreeMap::new(), flags: Flags::default(), mem: i.mem.clone() };
        let (mut p, mut n) = (0, 0);
        for x in &b.ins {
            let v = match x.ty {
                Ty::Region { .. } => {
                    p += 1;
                    V::Ptr(p - 1, 0)
                }
                Ty::Int(64) => {
                    n += 1;
                    V::Int(i.ints[n - 1].1)
                }
                _ => {
                    n += 1;
                    continue;
                }
            };
            real.regs.insert(x.reg.0, v);
        }
        let picked: Vec<usize> = if steps.len() <= most { (0..steps.len()).collect() } else { (0..most).map(|_| r.next() as usize % steps.len()).collect() };
        for k in 0..steps.len() {
            // The state before step `k`, where the walk has passed every label and loop head on the way.
            if k > 0 {
                let s = &steps[k - 1];
                let kind = &b.body.iter().find(|x| x.line == s.line).unwrap().kind;
                for (log, n) in logged(kind, flow, &real) {
                    let Some(V::Ptr(_, at)) = real.regs.get_mut(&log) else { panic!() };
                    *at += n;
                }
                real.regs.extend(s.regs.iter().copied());
                real.flags = s.flags.unwrap_or(real.flags);
                for (m, from, bytes) in &s.mem {
                    real.mem[*m][*from..*from + bytes.len()].copy_from_slice(bytes);
                }
            }
            let at = b.body.iter().position(|x| x.line == steps[k].line).unwrap();
            // A loop head forgets the flags, and the trace leaves loop heads out.
            if matches!(at.checked_sub(1).map(|a| &b.body[a].kind), Some(Kind::Loop { .. })) {
                real.flags = Flags::default();
            }
            if !picked.contains(&k) {
                continue;
            }
            let ways = known.entry(at).or_insert_with(|| symex::arrivals(b, flow, &e, at).ok().map(|x| x.0));
            let Some(ways) = ways else { return found };
            // An answer that ran out of steps is no answer.
            let ways: Vec<Vec<T>> = ways.iter().filter_map(|w| agree(&e, w, &real, i, b.long)).collect();
            // A short try at every version first: one may take 40 s where the next takes a tenth of a second.
            // With long numbers a short try is too short for all of them.
            let whole = sv.most;
            let mut fit = |m: &[T], most: u64| {
                sv.most = most;
                matches!(sv.sat(m, &[]), Verdict::Refuted(_))
            };
            let mut all: Vec<Option<Vec<Vec<T>>>> = vec![None; ways.len()];
            let fits = [if b.long { whole } else { whole / 20 }, whole].iter().any(|n| ways.iter().zip(&mut all).any(|(m, c)| c.get_or_insert_with(|| closer(m.clone(), b.long)).iter().any(|m| fit(m, *n)))) || ways.iter().any(|m| ended(m.clone()).any(|m| fit(&m, whole)));
            sv.most = whole;
            assert!(fits, "no state of the walk fits this run, before line {} on {i:?}\n{}", steps[k].line, print_block(b));
            found += 1;
        }
    }
    found
}

fn files() -> Vec<String> {
    let dirs = ["programs", "samples", "tests/programs", "bench/solutions/tenon", "bench/speed/tenon"];
    let of = |d: &str| std::fs::read_dir(format!("{}/{d}", env!("CARGO_MANIFEST_DIR"))).unwrap().map(|f| f.unwrap().path()).collect::<Vec<_>>();
    let mut all: Vec<_> = dirs.iter().flat_map(|d| of(d)).filter(|p| p.extension().is_some_and(|e| e == "tn")).collect();
    all.sort();
    all.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect()
}

#[test]
fn runs_of_real_programs_stay_within_the_walk() {
    let mut blocks: Vec<(Block, Vec<Block>)> = files().iter().filter_map(|t| parse(t).ok()).flat_map(|all| all.clone().into_iter().map(move |b| (b, all.clone()))).collect();
    // They have the instructions of `sha256_block_sha` and `sha256_schedule_sha` in `tests/programs`, and would take half an hour.
    // The third has over 800 instructions in a row, all of kinds that `tests/avx2.rs` compares in the same way.
    blocks.retain(|(b, _)| !["sha256_turn_sha", "sha256_first_sha", "chacha20_rounds_avx2"].contains(&b.name.as_str()));
    let found = in_parallel(blocks.len(), |k| {
        let (b, all) = &blocks[k];
        let Ok(flow) = flow_of(b, all) else { return 0 };
        let (small, more) = (interp::small_inputs(b), interp::generated(b, 1, 60));
        let short = |i: &&Input| i.mem.iter().all(|m| m.len() <= 80);
        let inputs: Vec<Input> = small.iter().step_by(small.len() / 6 + 1).chain(more.iter().filter(short).take(6)).cloned().collect();
        let mut sv = Solver::new().unwrap();
        // The numbers of a run are known, so remainders of any count can be worked out.
        sv.rests = 100;
        compare(b, &flow, &inputs, 8, &mut Rng(k as u64), &mut sv)
    });
    println!("{} states of {} blocks", found.iter().sum::<usize>(), found.iter().filter(|n| **n > 0).count());
    assert!(found.iter().sum::<usize>() > 2000 && found.iter().filter(|n| **n > 0).count() > 30, "{found:?}");
}

/// Numbers drawn at random are almost never a list, so the blocks that take one get lists made for them.
#[test]
fn runs_of_lists_stay_within_the_walk() {
    // With the ranks in memory, and with them as a ghost.
    let files = ["programs/list.tn", "tests/programs/ghost_list.tn"].map(|f| parse(&std::fs::read_to_string(format!("{}/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap());
    let names = ["list_has", "list_push", "list_remove_after", "list_insert_after"];
    let found = in_parallel(2 * names.len(), |k| {
        let (all, k) = (&files[k / names.len()], k % names.len());
        let b = all.iter().find(|b| b.name == names[k]).unwrap();
        let mut r = Rng(k as u64);
        let inputs: Vec<Input> = (0..8)
            .map(|t| {
                // The first `len` of these nodes are the list, in this order.
                let n = 2 + t % 4;
                let len = if t == 0 && k < 2 { 0 } else { 1 + r.next() as usize % (n - 1) };
                let mut order: Vec<usize> = (0..n).collect();
                (1..n).for_each(|i| order.swap(i, r.next() as usize % (i + 1)));
                let (mut next, mut rank) = (vec![u64::MAX; n], vec![0; n]);
                for i in 0..len {
                    rank[order[i]] = (len - i) as u64 * 3;
                    if i + 1 < len {
                        next[order[i]] = order[i + 1] as u64;
                    }
                }
                let key: Vec<u64> = (0..n).map(|_| r.next() % 4).collect();
                let value = |x: &str| match x {
                    "n" => n as u64,
                    "head" => if len > 0 { order[0] as u64 } else { u64::MAX },
                    "want" => r.next() % 4,
                    "a" => order[r.next() as usize % len] as u64,
                    "x" => order[len] as u64,
                    _ => panic!("{x}"),
                };
                let ints = b.ins.iter().filter(|x| x.ty.number().is_some()).map(|x| x.name.clone()).collect::<Vec<_>>();
                let ints: Vec<_> = ints.iter().map(|x| x.as_str()).map(value).zip(&ints).map(|(v, x)| (x.clone(), v)).collect();
                let bytes = |v: &Vec<u64>| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
                let of = |x: &str| bytes(match x {
                    "next" => &next,
                    "rank" => &rank,
                    _ => &key,
                });
                let mem = b.ins.iter().filter(|x| x.ty.number().is_none()).map(|x| of(&x.name)).collect();
                let i = Input { ints, mem };
                assert!(interp::allowed(b, &tenon::contract::regions(b), &i).is_some(), "{}: {i:?}", b.name);
                i
            })
            .collect();
        compare(b, &flow_of(b, all).unwrap_or_else(|d| panic!("{}", d[0].msg)), &inputs, 8, &mut r, &mut Solver::new().unwrap())
    });
    assert!(found.iter().all(|n| *n > 10), "{found:?}");
}

/// Random instructions of every form, on registers and on a small region.
#[test]
fn runs_of_random_code_stay_within_the_walk() {
    let few = |r: u8| [0, 1, 2, 6].contains(&r);
    let only = |i: &Ins| [i.dst, i.src].iter().all(|o| !matches!(o, Opnd::Reg((r, _)) if !few(*r)));
    let mut forms: Vec<Kind> = reg_forms().into_iter().filter(only).map(Kind::Ins).collect();
    let data = [0u8, 1, 2, 6];
    let memory: Vec<Kind> = [(None, 0), (None, 3), (Some((8, 1)), 0), (Some((8, 4)), 1)]
        .into_iter()
        .flat_map(|(x, d)| mem_forms(7, x, d, data.into_iter()))
        .map(Kind::Ins)
        .collect();
    let at = |d| Mem { size: 16, base: 7, index: Some((8, 1)), disp: d };
    let vectors = [
        Vector::Load(16, at(0)), Vector::Load(17, at(5)), Vector::Store(at(2), 16), Vector::Movq(17, 0), Vector::Punpcklqdq(16, 17),
        Vector::Pcmpeqb(16, 17), Vector::Pmovmskb(1, 16),
    ];
    forms.extend([0, 1, 2, 6].iter().flat_map(|r| [Kind::Push(*r), Kind::Pop(*r)]).cycle().take(forms.len() / 12));
    let head = "block t\n  in rax = a: u64\n  in rcx = c: u64\n  in rdx = d: u64\n  in rsi = s: u64\n  in rdi = m: &mut [u8; 40]\n  in r8 = k: u64\n  \
                clobber rax, rcx, rdx, rsi, xmm0, xmm1, flags\n  stack 0\n  need k < 4\n  give 0 == 0\n{\n  ret\n}\n";
    let empty = parse(head).unwrap().remove(0);
    let done = in_parallel(8, |job| {
        let mut r = Rng(1000 + job as u64);
        let mut sv = Solver::new().unwrap();
        let (mut programs, mut found) = (0, 0);
        while programs < 120 {
            let mut b = empty.clone();
            let mut pushed = 0;
            let mut body = vec![];
            for k in 0..2 + r.next() % 10 {
                let kind = match r.next() % 8 {
                    0..=3 => forms[r.next() as usize % forms.len()].clone(),
                    4 | 5 => memory[r.next() as usize % memory.len()].clone(),
                    6 => Kind::Vector(vectors[r.next() as usize % vectors.len()]),
                    _ => {
                        let c = tenon::model::Cond::E.near().iter().chain(tenon::model::Cond::L.near()).cycle().nth(r.next() as usize % 7).unwrap();
                        body.push(Kind::Jcc(*c, format!("l{k}")));
                        body.push(forms[r.next() as usize % forms.len()].clone());
                        Kind::Label(format!("l{k}"))
                    }
                };
                body.push(kind);
            }
            body.iter().for_each(|k| pushed += matches!(k, Kind::Push(_)) as i32 - matches!(k, Kind::Pop(_)) as i32);
            body.extend((0..pushed).map(|_| Kind::Pop(0)));
            body.push(Kind::Ret);
            b.body = body.into_iter().enumerate().map(|(k, kind)| Item { line: k + 1, kind }).collect();
            // The header fits only some of these. The walk does not depend on `clobber` and `stack`.
            let flow = match flow_of(&b, &[]) {
                Ok(f) => f,
                Err(d) => {
                    let word = |after: &str| d[0].msg.split(after).nth(1).and_then(|t| t.trim_end_matches('`').parse().ok());
                    if d.len() > 1 || d[0].code != "E-STACK" {
                        continue;
                    }
                    let Some(n) = word("must say `stack ") else { continue };
                    b.stack = n;
                    let Ok(f) = flow_of(&b, &[]) else { continue };
                    f
                }
            };
            let number = |r: &mut Rng| [0, 1, 2, 255, 1 << 31, 1 << 63, u64::MAX, r.next()][r.next() as usize % 8];
            let inputs: Vec<Input> = (0..3)
                .map(|_| Input {
                    ints: ["a", "c", "d", "s", "k"].iter().map(|n| (n.to_string(), if *n == "k" { r.next() % 4 } else { number(&mut r) })).collect(),
                    mem: vec![(0..40).map(|_| [0, 1, 128, r.next() as u8][r.next() as usize % 4]).collect()],
                })
                .collect();
            found += compare(&b, &flow, &inputs, 12, &mut r, &mut sv);
            programs += 1;
        }
        found
    });
    println!("{done:?} states");
    assert!(done.iter().sum::<usize>() > 5000);
}

/// `rep` from and to places that differ, in one region and between two. The last instruction is
/// there so that the state after `rep` is looked at.
#[test]
fn runs_of_rep_stay_within_the_walk() {
    let head = "block t\n  in rdi = d: &mut [u8; 24]\n  in rsi = s: &[u8; 24]\n  in rcx = n: u64\n  in rax = v: u64\n  in rdx = k: u64\n  \
                clobber CLOB\n  stack 0\n  need n <= 4\n  need k <= 4\n  give 0 == 0\n{\n";
    let bodies = [
        ("lea rdi, [rdi + rdx + 9]\n  lea rsi, [rsi + rdx*2 + 2]\n  rep movsb", "rcx, rsi, rdi"),
        ("lea rsi, [rdi + rdx + 1]\n  lea rdi, [rdi + 15]\n  rep movsb", "rcx, rsi, rdi"),
        ("lea rdi, [rdi + rdx + 3]\n  rep stosb", "rcx, rdi"),
        ("add rdi, 9\n  sub rdi, 3\n  rep stosb\n  lea rdi, [rdi + rdx]\n  mov ecx, 2\n  rep movsb", "rcx, rsi, rdi, flags"),
    ];
    let done = in_parallel(bodies.len(), |k| {
        let b = parse(&format!("{}  {}\n  mov ecx, 0\n  ret\n}}\n", head.replace("CLOB", bodies[k].1), bodies[k].0)).unwrap().remove(0);
        let flow = flow_of(&b, &[]).map_err(|d| d[0].msg.clone()).unwrap();
        let mut r = Rng(k as u64);
        let ints = |n, k| [("n", n), ("v", 0x1ff), ("k", k)].map(|(a, v): (&str, u64)| (a.to_string(), v)).to_vec();
        let mut mem = || (0..24).map(|_| r.next() as u8).collect::<Vec<u8>>();
        let inputs: Vec<Input> = [(0, 0), (1, 4), (3, 1), (4, 4), (4, 0)].map(|(n, k)| Input { ints: ints(n, k), mem: vec![mem(), mem()] }).to_vec();
        compare(&b, &flow, &inputs, 9, &mut Rng(1), &mut Solver::new().unwrap())
    });
    println!("{done:?} states");
    assert!(done.iter().all(|n| *n >= 15));
}

/// Pointers put into registers that hold something else, where a walk that overlooks it would go on with the old value.
/// Few real programs do this. Which mistakes this notices: `evidence/gaps/sabotage.py`.
#[test]
fn runs_that_move_pointers_stay_within_the_walk() {
    let f = "block f\n  in rdi = m: &[u8; 8]\n  out rax = r: u64\n  clobber rcx\n  stack 0\n  give r == 1\n{\n  mov rcx, rdi\n  mov eax, 1\n  ret\n}\n";
    let head = "block t\n  in rdi = b: &[u8; 8]\n  in rdx = k: u64\n  in rcx = c: u64\n  out rax = r: u64\n  clobber CLOB\n  stack STACK\n  give r == 1\n{\n";
    let turn = |r: &str| format!("mov edx, 2\nloop @l\n  inv rdx > 0 && rdx <= 2\n  dec rdx\n  mov {r}, rdi\n  sub rdx, 1\n  jne @l");
    // The first ones ruin `rbx`, which only the checker's later steps refuse.
    let bodies = [
        ("mov rbx, rdi".into(), "none", 0),
        ("mov ebx, 5".into(), "none", 0),
        ("lea rbx, [rdi + 1]".into(), "none", 0),
        ("mov r8, rdi".into(), "r8", 0),
        ("mov rdx, rdi".into(), "rdx", 0),
        ("push rdi\n  pop r8".into(), "r8", 8),
        ("push rdi\n  pop rcx".into(), "rcx", 8),
        ("call f\n  push rax\n  mov rax, rdi\n  pop rcx".into(), "rcx", 8),
        ("call f".into(), "rcx", 8),
        (turn("rcx"), "rcx, rdx, flags", 0),
        (turn("r8"), "r8, rdx, flags", 0),
    ];
    for (body, clobber, stack) in &bodies {
        let head = head.replace("CLOB", clobber).replace("STACK", &stack.to_string());
        let all = parse(&format!("{f}\n{head}  {body}\n  mov eax, 1\n  ret\n}}\n")).unwrap();
        let flow = flow_of(&all[1], &all).map_err(|d| d[0].msg.clone()).unwrap();
        let input = Input { ints: vec![("k".into(), 5), ("c".into(), 7)], mem: vec![(0..8).collect()] };
        let found = compare(&all[1], &flow, &[input], 99, &mut Rng(1), &mut Solver::new().unwrap());
        assert!(found >= 2, "{found} states for {body}");
    }
}
