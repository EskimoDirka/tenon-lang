"""Break the code for wide writes, `tenon repair` and `rep` on purpose, in a copy under /tmp, and see whether the tests notice.

Run from anywhere; about two minutes. With words as arguments, only the bugs whose description contains one of them.

Left out because the same thing is checked twice: the `rev` in `repair` (src/main.rs), which `edit` compares again.
Also left out: `sv.halt` in `verdict` (src/check.rs). Tests notice its loss only on a CPU with more cores (D80).
Also: `for run in &runs[..1]` and splitting only from 8 bytes on (src/solve.rs). Every place is still asked about, in harder questions.
Also: `RLIMIT` in place of `MEND`, or `(false, ` in place of `(hard, ` (src/check.rs). Wrong code is refused with the same report, only later (D124).
Also: what `verdict` says when claims are open although none is shown false is a second lock: no test reaches it.
And: an open line that also has an error is listed twice (src/check.rs, `retain`). That is harmless.
And: an example that took the last question counts (src/check.rs, `cut`). No program is known where it is wrong.
And: `build` leaves the server alone twice, in src/main.rs and in `served` (src/solve.rs)."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-speed")
TERMS = ["--test", "terms"]
REPAIR = ["--test", "changes", "repair"]
REP = ["--test", "rep"]
VEC = ["--test", "vectors"]
AVX = ["--test", "avx2"]
SERVE = ["--test", "serve"]
SHARE = ["--test", "terms", "answers"]
SAFE = ["--test", "programs", "--", "every_claim", "unsafe_code"]
HALT = ["--test", "terms", "halted"]
COUNT = ["--test", "programs", "questions"]
LIMIT = ["--test", "terms", "a_limit"]
LONG = ["--test", "terms"]
OPEN = ["--test", "chacha20", "left_open"]
BUGS = [
    ("src/solve.rs", "b64(run.len() as u64))", "b64(run.len() as u64 + 1))", TERMS, "one byte after a written run is not asked about"),
    ("src/solve.rs", "let each = runs.iter().zip(&left).all(", "let each = true || runs.iter().zip(&left).all(", TERMS, "the written bytes are not asked about"),
    ("src/solve.rs", "match ask(&rest, show) {", "match Verdict::Proved {", TERMS, "all other places are not asked about"),
    ("src/solve.rs", "inside = disj(inside, ult(", "inside = conj(not(inside), ult(", TERMS, "runs: only the last one counts as asked about"),
    ("src/solve.rs", "if !past.contains(&j) {", "if false {", TERMS, "runs: every write is forgotten, not only those of the runs before"),
    ("src/solve.rs", "kept.into_iter().rev().fold", "kept.into_iter().fold", TERMS, "runs: the writes that are left change their order"),
    ("src/solve.rs", "at.iter().rposition(|j| r.contains(j))", "at.iter().position(|j| r.contains(j))", TERMS, "runs: a late byte beside an old run makes it the newest"),
    ("src/solve.rs", "past.extend(run);", "past.extend(run); inside = bool(true);", TERMS, "runs: one run settles the claim"),
    ("src/term.rs", "if matches!(node(b), N::Sub(p, _) if p == a) => kids(node(b))[1]", "if matches!(node(b), N::Sub(..)) => kids(node(b))[1]", TERMS, "a - (b - c) counts as c"),
    ("src/term.rs", "as_const(k).unwrap().wrapping_neg()", "as_const(k).unwrap()", TERMS, "less a constant counts as more"),
    ("src/term.rs", "(base, more.wrapping_add(k) & mask(width(t)))", "(base, k & mask(width(t)))", TERMS, "only the last constant counts"),
    ("src/term.rs", "if a.0 == b.0 {\n        return a.1 != b.1;", "if true {\n        return a.1 != b.1;", TERMS, "different terms count as never equal"),
    ("src/edit.rs", "(print_header(&new) == print_header(b)).then_some(text)", "Some(text)", REPAIR, "a repair may change the header"),
    ("src/edit.rs", "if l.trim() != from {", "if false {", REPAIR, "a repair lands on another line"),
    ("src/symex.rs", "x.ob(st, true, Diag::new(\"E-BOUNDS\", line, text), goal.clone(), &[count]);", "let _ = (text, line);", REP, "rep: bounds are not asked about"),
    ("src/symex.rs", "if from == to {", "if false {", REP, "rep: overlap is not asked about"),
    ("src/symex.rs", "Val::Ptr(p, add(off, n));", "Val::Ptr(p, off);", REP, "rep: the pointers stay"),
    ("src/symex.rs", "moved(st.mem[from], sub(src, at))", "moved(st.mem[from], sub(at, src))", REP, "rep: the copy is taken from the wrong place"),
    ("src/symex.rs", "splice(st.mem[to], at, n, new)", "splice(st.mem[to], at, add(n, b64(1)), new)", REP, "rep: one byte too many counts as written"),
    ("src/symex.rs", "st.regs[model::RCX as usize] = Val::Int(b64(0));", "", REP, "rep: rcx stays"),
    ("src/term.rs", "N::Moved(a, k) => sel(a, add(i, k)),", "N::Moved(a, _) => sel(a, i),", REP, "rep: a moved copy is read at the old place"),
    ("src/calls.rs", "r.extend(copy.then_some(crate::model::RSI));", "let _ = copy;", REP, "rep: rsi counts as unchanged"),
    ("src/flow.rs", "self.mem(k, &at(RDI), true);", "self.mem(k, &at(RDI), false);", REP, "rep: writes to a read-only region"),
    ("src/flow.rs", "self.int(k, (RCX, 64));\n        k.regs", "k.regs", REP, "rep: a junk count is not noticed"),
    ("src/flow.rs", "self.int(k, (RAX, 8));", "", REP, "rep: a junk value is not noticed"),
    ("src/flow.rs", "Kind::Rep { .. } => through(RDI),", "Kind::Rep { .. } => {}", REP, "rep: a loop does not forget what it fills"),
    ("src/secret.rs", "if t.regs[RCX as usize] {", "if false {", REP, "rep: a secret count is not noticed"),
    ("src/secret.rs", "t.mem[p] |= hot;\n        }\n        t.regs[RCX", "let _ = (p, hot);\n        }\n        t.regs[RCX", REP, "rep: a copied secret counts as public"),
    ("src/encode.rs", "if *copy { 0xa4 } else { 0xaa }", "if *copy { 0xaa } else { 0xa4 }", REP, "rep: the two are swapped in the encoder"),
    ("src/interp.rs", "src.start.max(at.start) < src.end.min(at.end)", "src.start == at.start", REP, "rep: the interpreter allows overlap"),
    ("src/symex.rs", "self.ob(st, true, Diag::new(\"E-JUNK\", line, text), goal.clone(), &[r]);", "let _ = (text, line);", VEC, "vectors: bsf of 0 is not asked about"),
    ("src/model.rs", "all.push(disj(not(ult(at(k), r)), not(bit(k))));", "all.push(disj(not(ult(r, at(k))), not(bit(k))));", VEC, "vectors: bsf counts as the highest bit"),
    ("src/model.rs", "let first = (0..w).rev().fold(", "let first = (0..w).fold(", VEC, "vectors: the interpreter takes the highest bit"),
    ("src/model.rs", "} else { bv(8, 0) })", "} else { ext(8 * k as u8 - 57, 8 * k as u8 - 64, v) })", VEC, "vectors: movq fills both halves"),
    ("src/model.rs", "if k < 8 { a[k] } else { b[k - 8] }", "if k < 8 { a[k] } else { b[k] }", VEC, "vectors: punpcklqdq takes the upper half"),
    ("src/model.rs", "|k| ite(eq(a[k], b[k]), bv(8, 255), bv(8, 0))", "|k| ite(eq(a[k], b[k]), bv(8, 1), bv(8, 0))", VEC, "vectors: pcmpeqb gives 1"),
    ("src/model.rs", "(1..16).fold(top(0), |low, k| cat(top(k), low))", "(1..16).fold(top(0), |low, k| cat(low, top(k)))", VEC, "vectors: pmovmskb turns the bits round"),
    ("src/symex.rs", "store(mem, add(off, b64(k as u64)), *b))", "{ let _ = k; store(mem, off, *b) })", VEC, "vectors: a store counts for one byte"),
    ("src/symex.rs", "let at = add(off, b64(k as u64));", "let at = add(off, b64(k as u64 * 0));", VEC, "vectors: a load repeats its first byte"),
    ("src/symex.rs", "v @ Val::Vec(_) => v,", "Val::Vec(_) => st.regs[*r as usize],", VEC, "vectors: a loop keeps a vector that it writes"),
    ("src/symex.rs", "st.regs[*r as usize] = junk(*r as usize);", "if *r < 16 { st.regs[*r as usize] = junk(*r as usize) };", VEC, "vectors: a call keeps a vector that it changes"),
    ("src/symex.rs", "(0..16).fold(bool(true), |all, k| conj(all, eq(x[k], y[k])))", "{ let _ = (x, y); bool(true) }", VEC, "vectors: a changed vector register is not noticed"),
    ("src/flow.rs", "self.int(k, (s, 128));\n                return self.mem(k, &m, true);", "self.int(k, (s, 128));\n                return self.mem(k, &m, false);", VEC, "vectors: a store to a read-only region"),
    ("src/flow.rs", "self.int(k, (s, 128));\n                return", "return", VEC, "vectors: junk may be stored"),
    ("src/flow.rs", "self.int(k, (d, 128));\n", "", VEC, "vectors: junk may be compared"),
    ("src/flow.rs", "self.int(k, (s, 128));\n                (d, 64)", "(d, 64)", VEC, "vectors: junk may give a mask"),
    ("src/flow.rs", "self.int(k, (s, 64));\n                (d, 128)", "(d, 128)", VEC, "vectors: junk or a pointer may be moved in"),
    ("src/flow.rs", "Kind::Vector(Vector::Store(m, _) | Vector::Vstore(m, _)) => through(m.base),", "Kind::Vector(Vector::Vstore(m, _)) => through(m.base),", VEC, "vectors: a loop does not forget what it stores"),
    ("src/calls.rs", "Vector::Load(d, _) | Vector::Movq", "Vector::Load(..) => vec![],\n            Vector::Movq", VEC, "vectors: a load counts as changing nothing"),
    ("src/secret.rs", "(d, self.region(k, t, &m).is_none_or(|p| t.mem[p]))", "{ self.region(k, t, &m); (d, false) }", VEC, "vectors: a loaded secret counts as public"),
    ("src/secret.rs", "t.mem[p] |= t.regs[s as usize];", "let _ = p;", VEC, "vectors: a stored secret counts as public"),
    ("src/secret.rs", "(d, t.regs[d as usize] || t.regs[s as usize])", "(d, t.regs[d as usize])", VEC, "vectors: a secret in the second register counts as public"),
    ("src/secret.rs", "Vector::Movq(d, s) | Vector::Pmovmskb(d, s) |", "Vector::Movq(d, _) | Vector::Pmovmskb(d, _) => (d, false),\n           ", VEC, "vectors: a moved secret counts as public"),
    ("src/encode.rs", "(0xf3, 32, 0x6f, x(d), Opnd::Mem(m))", "(0x66, 32, 0x6f, x(d), Opnd::Mem(m))", VEC, "vectors: the load wants an aligned address"),
    ("src/encode.rs", "(0x66, 32, 0x6c, x(d), reg(x(s)))", "(0x66, 32, 0x6c, x(s), reg(x(d)))", VEC, "vectors: punpcklqdq swaps its registers"),
    ("src/solve.rs", "if self.prove_at(facts, l0, byte,", "if self.prove_at(if quick { &ground } else { facts }, l0, byte,", VEC, "vectors: a failed short question skips the full byte check"),
    ("src/solve.rs", "all(&bytes.iter().map(|b| b.m)", "all(&bytes.iter().skip(1).map(|b| b.m)", VEC, "vectors: skip the first byte of each grouped proof"),
    ("src/solve.rs", "group && self.prove_lanes(", "group || self.prove_lanes(", VEC, "vectors: presume a grouped proof succeeded"),
    ("src/solve.rs", "in runs.concat().chunks(if group { 4 } else { 1 }) {", "in runs.concat().chunks(if group { 4 } else { 1 }).skip(1) {", VEC, "vectors: the first byte read is not asked about"),
    ("src/solve.rs", "if self.prove_at(&few, l0, &rest,", "if false && self.prove_at(&few, l0, &rest,", VEC, "vectors: all bytes not read are not asked about"),
    ("src/solve.rs", "(0..n).all(|k| {", "(1..n).all(|k| {", VEC, "vectors: position 0 of bsf is not asked about"),
    ("src/solve.rs", "Some(_) => return Verdict::Unknown(\"not proved before\".into()),", "Some(_) => return Verdict::Proved,", SHARE, "answers: whatever was asked before counts as proved"),
    ("src/solve.rs", "self.before.get(&key)", "self.before.iter().find(|x| x.0.0 == key.0).map(|x| x.1)", SHARE, "answers: the values asked for are not compared"),
    ("src/solve.rs", "self.before.get(&key)", "self.before.values().next()", SHARE, "answers: the answer to another question is used"),
    ("src/solve.rs", "before: self.before.clone(), ..self.fresh()", "..self.fresh()", SHARE, "answers: nothing is passed on"),
    ("src/solve.rs", "        if answers {\n", "        if true {\n", SHARE, "answers: what a stopped part answered is kept"),
    ("src/check.rs", "good.into_iter().find(|x| passes(&x.1, all, None, sv) == Some(true))", "good.into_iter().next()", ["--test", "programs", "--", "is_no_repair"], "repairs: a pair is reported without a full check"),
    ("src/check.rs", "sv.learn(x.into_inner().unwrap(), safe || k <= PARTS);", "sv.learn(x.into_inner().unwrap(), k > 2 * PARTS);", COUNT, "answers: the search for repairs asks everything again"),
    ("src/check.rs", "    if !safe {\n", "    if true {\n", SAFE, "halt: claims about results are never looked at"),
    ("src/check.rs", "let l0 = k <= PARTS;", "let l0 = k < PARTS;", SAFE, "halt: one part never looks at safety"),
    ("src/check.rs", "            not_safe.store(true, Ordering::Relaxed);\n", "", SAFE, "halt: a failed claim about safety stops nothing"),
    ("src/check.rs", "if k > 0 && l0 && !(", "if k > 0 && !(", SAFE, "halt: a wrong result counts as unsafe code"),
    ("src/solve.rs", "return Err(\"no longer needed\".into());\n        }\n        let mut p", "return Ok(vec![\"unsat\".into()]);\n        }\n        let mut p", HALT, "halt: a question not asked counts as proved"),
    ("src/solve.rs", "if halt.as_ref().is_some_and(|h| h.load(Ordering::Relaxed)) {", "if false {", HALT, "halt: the word is not heard during a question"),
    ("src/serve.rs", " || d.mode() & 0o077 != 0", "", SERVE, "serve: a directory open to all is fine"),
    ("src/serve.rs", "ref vals @ ..] if vals.len() == 8 * n =>", "ref vals @ ..] if vals.len() % 8 == 0 =>", SERVE, "serve: too few values are an answer"),
    ("src/serve.rs", ".chain_update(std::fs::read(OWN)?)", "", SERVE, "serve: another build gives the answers"),
    ("src/serve.rs", "answers.get(&q).cloned()", "answers.values().next().cloned()", SERVE, "serve: the answer to another question is used"),
    ("src/serve.rs", "            m.answers.insert(q, v);\n", "", SERVE, "serve: nothing is remembered"),
    ("src/solve.rs", "crate::serve::answered(&mut first.chain(&mut line), q.1.len()).ok()?", "crate::serve::answered(&mut first.chain(&mut line), q.1.len()).unwrap_or((Verdict::Proved, false))", SERVE, "serve: an unclear answer is a proof"),
    ("src/serve.rs", "        sv.stop();\n", "", SERVE, "serve: questions share a solver process"),
    ("src/solve.rs", "let written = self.prove_written(facts, l0, goal, cands, show);", "if self.prove_cases(facts, l0, goal, cands, show) == Some(Verdict::Proved) { return Verdict::Proved; } let written = self.prove_written(facts, l0, goal, cands, show);", VEC, "order: what was read comes first"),
    ("src/solve.rs", "Some(v) if !matches!(v, Verdict::Unknown(_)) => return v,", "Some(v) if v == Verdict::Proved => return v,", VEC, "order: false elsewhere does not end it"),
    ("src/solve.rs", "Some(v) if v == Verdict::Proved || !facts.iter().any(|f| f.small.is_some()) => Some(v),", "Some(v) => Some(v),", VEC, "order: the values of bsf are forgotten"),
    ("src/solve.rs", "let each = runs.iter().zip(&left).all(", "let each = runs.iter().zip(&left).any(", TERMS, "order: one proven run settles the claim"),
    ("src/solve.rs", "ask(&now.at(&[*j]), &[]) == Verdict::Proved", "!matches!(ask(&now.at(&[*j]), &[]), Verdict::Unknown(_))", TERMS, "order: a false byte is passed over"),
    ("src/solve.rs", "if self.prove_at(facts, l0, byte, cands, &[], Use::All) != Verdict::Proved {\n                        return None;", "let v = self.prove_at(facts, l0, byte, cands, show, Use::All);\n                    if v != Verdict::Proved {\n                        return Some(v);", VEC, "order: a byte read that fails settles the claim"),
    ("src/solve.rs", "let all = self.prove_at(facts, l0, goal, cands, show, Use::All);\n        let again", "let all = self.prove_at(facts, l0, goal, cands, &[], Use::All);\n        let again", VEC, "order: a false piece shows no values"),
    ("src/check.rs", "Err(p.d.code == \"E-UNKNOWN\")", "Err(false)", ["--test", "broken_library", "easy_block"], "a repair left open counts as wrong"),
    ("src/solve.rs", "whole.filter(|_| v == Verdict::Proved)", "whole", TERMS, "small budget: any answer counts as a proof for the whole one"),
    ("src/solve.rs", "[&self.seen, &*self.before].iter().any(|k| k.get(w) == Some(&Verdict::Proved))", "[&self.seen, &*self.before].iter().any(|k| k.contains_key(w))", TERMS, "small budget: any answer to the whole one counts as a proof"),
    ("src/solve.rs", "if whole.as_ref().is_some_and(", "if false && whole.as_ref().is_some_and(", TERMS, "small budget: what is proved is asked again"),
    ("src/check.rs", "= (hard, mends.contains(&Some(true)),", "= (true, mends.contains(&Some(true)),", ["--test", "broken_library", "easy_block"], "repairs of an easy block get the small budget"),
    ("src/solve.rs", "full(&p).ok_or_else(", "Some(p.clone()).ok_or_else(", SERVE, "name: the solver keeps its bare name"),
    ("src/solve.rs", "if name.contains('/') {", "if Path::new(name).exists() || name.contains('/') {", SERVE, "name: a file in the current directory comes first"),
    ("src/solve.rs", "p.is_file() && CString", "p.is_file() || CString", SERVE, "name: a file that may not be run is taken"),
    ("src/serve.rs", ".chain_update(state(solver)?)", "", SERVE, "serve: any solver file will do"),
    ("src/serve.rs", "state(&home.solver).ok().as_ref() != Some(&home.state)", "state(&home.solver).is_err()", SERVE, "serve: the solver may change while the server runs"),
    ("src/main.rs", "served.fetch_or(sv.is_served(), Ordering::Relaxed);", "", SERVE, "serve: an edit does not name the server"),
    ("src/serve.rs", "while lock.try_lock().is_err() {", "while false {", SERVE, "serve: two servers may run"),
    ("src/serve.rs", "        let reply = answer(&v, known);\n", "        let reply = answer(&v, known);\n        c.write_all(&reply)?;\n", SERVE, "serve: an answer nobody waits for is lost"),
    ("src/solve.rs", "self.ask_server(&easy, PROMPT)".replace("self", "sv"), "sv.ask_server(&easy, HANG)", SERVE, "serve: a silent server holds a check up"),
    ("src/check.rs", ".chain(cpus).chain(port).chain(served)", ".chain(cpus).chain(port).chain(served.filter(|_| false))", SERVE, "serve: the report does not name the server"),
    ("src/solve.rs", "as_bool(f.f.m) == Some(false)) ||", "as_bool(f.f.m) != Some(true)) ||", VEC, "vectors: a value of bsf counts as impossible too early"),
    ("src/model.rs", "[a[0]; 32].into()", "std::array::from_fn(|k| a[k % 16]).into()", AVX, "avx2: vpbroadcastb repeats sixteen bytes"),
    ("src/model.rs", "bv(8, 255), bv(8, 0)))),", "bv(8, 128), bv(8, 0)))),", AVX, "avx2: vpcmpeqb gives 128"),
    ("src/model.rs", "Lanes::Or => all(or)", "Lanes::Or => all(xor)", AVX, "avx2: vpor counts as xor"),
    ("src/model.rs", "Lanes::And => all(and)", "Lanes::And => a", AVX, "avx2: vpand forgets its second operand"),
    ("src/model.rs", "(1..32).fold(top(0), |low, k| cat(top(k), low))", "(1..32).fold(top(0), |low, k| cat(low, top(k)))", AVX, "avx2: vpmovmskb turns the bits round"),
    ("src/model.rs", "pub fn lower(a: Wide) -> Bytes {\n    std::array::from_fn(|k| a.bytes[k])", "pub fn lower(a: Wide) -> Bytes {\n    std::array::from_fn(|k| a.bytes[k + 16])", AVX, "avx2: vzeroupper keeps the upper half"),
    ("src/calls.rs", "Vector::Vload(d, _) | Vector::Vpbroadcastb", "Vector::Vload(..) => vec![],\n            Vector::Vpbroadcastb", AVX, "avx2: a load counts as changing nothing"),
    ("src/calls.rs", " | Vector::Vpmovmskb(d, _) => vec![d]", " => vec![d],\n            Vector::Vpmovmskb(..) => vec![]", AVX, "avx2: a mask counts as changing nothing"),
    ("src/flow.rs", "        r.upper |= o.upper;\n", "", AVX, "avx2: only the first way into a line counts for the upper halves"),
    ("src/flow.rs", "        if k.upper {\n", "        if false && k.upper {\n", AVX, "avx2: vzeroupper is never asked for"),
    ("src/flow.rs", "                s.upper(k, \"`ret`\");\n", "", AVX, "avx2: a `ret` does not ask for vzeroupper"),
    ("src/flow.rs", "        self.upper(k, \"`call`\");\n", "", AVX, "avx2: a `call` does not ask for vzeroupper"),
    ("src/flow.rs", "            self.upper(k, \"16-byte instruction\");\n", "", AVX, "avx2: an xmm instruction does not ask for vzeroupper"),
    ("src/flow.rs", "        k.upper |= what == YMM;\n", "", AVX, "avx2: no write counts for the upper halves"),
    ("src/flow.rs", "                    *r = Know::Int(128);\n", "                    let _ = r;\n", AVX, "avx2: the upper half is still known after vzeroupper"),
    ("src/flow.rs", "self.cpu(\"this instruction\", v.needs());", "", AVX, "avx2: no instruction asks for the `cpu` line"),
    ("src/flow.rs", "self.cpu(&format!(\"`{name}`\"), c.b.cpu.map(|c| c.0));", "", AVX, "avx2: a callee does not ask for the `cpu` line"),
    ("src/flow.rs", "self.int(k, (s, YMM));\n                return self.mem(k, &m, true);", "self.int(k, (s, 128));\n                return self.mem(k, &m, true);", AVX, "avx2: half of a stored register may be junk"),
    ("src/flow.rs", "self.int(k, (s, YMM));\n                return self.mem(k, &m, true);", "self.int(k, (s, YMM));\n                return self.mem(k, &m, false);", AVX, "avx2: a store to a read-only region"),
    ("src/flow.rs", "                self.int(k, (a, YMM));\n                if b != a {", "                if b != a {", AVX, "avx2: the second operand may be junk"),
    ("src/flow.rs", "                    self.int(k, (b, YMM));\n", "", AVX, "avx2: the third operand may be junk"),
    ("src/flow.rs", "self.int(k, (s, YMM));\n                (d, 64)", "(d, 64)", AVX, "avx2: junk may give a mask"),
    ("src/flow.rs", "self.int(k, (s, 128));\n                (d, YMM)", "(d, YMM)", AVX, "avx2: junk may be repeated"),
    ("src/flow.rs", "Kind::Vector(Vector::Store(m, _) | Vector::Vstore(m, _)) => through(m.base),", "Kind::Vector(Vector::Store(m, _)) => through(m.base),", AVX, "avx2: a loop does not forget what it stores"),
    ("src/symex.rs", "Val::Vec(_) if kinds.regs[*r as usize] == Know::Int(model::YMM) => Val::Wide(std::array::from_fn(|_| var(8)).into()),", "Val::Vec(_) if kinds.regs[*r as usize] == Know::Int(model::YMM) => st.regs[*r as usize],", AVX, "avx2: a loop keeps a register that it writes"),
    ("src/symex.rs", "model::vlanes(op, self.wide(st, a), self.wide(st, b))", "model::vlanes(op, self.wide(st, d), self.wide(st, b))", AVX, "avx2: the walk takes the result for the second operand"),
    ("src/symex.rs", "*v = Val::Vec(model::lower(*w));", "*v = Val::Vec(std::array::from_fn(|k| w.bytes[31 - k]));", AVX, "avx2: the walk forgets the lower half"),
    ("src/secret.rs", "Vector::Vlanes(_, d, a, b) | Vector::Vhalves(d, a, b, _) => (d, t.regs[a as usize] || t.regs[b as usize])", "Vector::Vlanes(_, d, a, b) | Vector::Vhalves(d, a, b, _) => (d, t.regs[a as usize] && t.regs[b as usize])", AVX, "avx2: a secret in one operand counts as public"),
    ("src/secret.rs", "Vector::Load(d, m) | Vector::Vload(d, m) => (d,", "Vector::Vload(d, m) => { self.region(k, t, &m); (d, false) }\n            Vector::Load(d, m) => (d,", AVX, "avx2: a loaded secret counts as public"),
    ("src/secret.rs", "            Vector::Movq(d, s) | Vector::Pmovmskb(d, s) |", "            Vector::Vpmovmskb(d, _) => (d, false),\n            Vector::Movq(d, s) | Vector::Pmovmskb(d, s) |", AVX, "avx2: a mask of secrets counts as public"),
    ("src/secret.rs", "            Vector::Vzeroupper => return,", "            Vector::Vzeroupper => { t.regs[XMM0 as usize..].fill(false); return }", AVX, "avx2: vzeroupper clears the lower halves"),
    ("src/encode.rs", "(!second & 15) << 3 | 4 | pp", "(!second & 15) << 3 | pp", AVX, "avx2: the bytes say 16 and not 32"),
    ("src/encode.rs", "(1, 2, 0x6f, x(d), 0, Opnd::Mem(m))", "(1, 1, 0x6f, x(d), 0, Opnd::Mem(m))", AVX, "avx2: the load wants an aligned address"),
    ("src/encode.rs", "Vector::Vlanes(Lanes::Eq, d, a, b) => (1, 1, 0x74, x(d), x(a), reg(x(b)))", "Vector::Vlanes(Lanes::Eq, d, a, b) => (1, 1, 0x74, x(d), x(b), reg(x(a)))", AVX, "avx2: the operands of vpcmpeqb are swapped in the bytes"),
    ("src/model.rs", "a.word(k), b.word(k))),\n        Lanes::Add => Wide::of_words(|k| add(", "a.word(k), b.word(k))),\n        Lanes::Add => Wide::of_words(|k| xor(", AVX, "avx2: vpaddd counts as xor"),
    ("src/model.rs", "Lanes::Xor => Wide::of_words(|k| xor(", "Lanes::Xor => Wide::of_words(|k| or(", AVX, "avx2: vpxor counts as or"),
    ("src/model.rs", "a.bytes[k & 16..][..16]", "a.bytes[..16]", AVX, "avx2: vpshufb picks from the lower half only"),
    ("src/model.rs", "ite(eq(ext(7, 7, b), bv(1, 1)), bv(8, 0), from[0])", "from[0]", AVX, "avx2: vpshufb forgets the top bit"),
    ("src/model.rs", "picked(&a.bytes[k & 16..][..16], b.bytes[k])", "picked(&b.bytes[k & 16..][..16], a.bytes[k])", AVX, "avx2: vpshufb swaps its operands"),
    ("src/model.rs", "cat(ext(31 - n, 0, a.word(k)), bv(n, 0))", "cat(ext(31 - n, 0, a.word(k)), bv(n, 1))", AVX, "avx2: vpslld brings in a 1"),
    ("src/model.rs", "zx(32, ext(31, n, a.word(k)))", "sx(32, ext(31, n, a.word(k)))", AVX, "avx2: vpsrld copies the top bit"),
    ("src/model.rs", "a.word(k & 4 | (n >> (2 * (k & 3)) & 3) as usize)", "a.word((n >> (2 * (k & 3)) & 3) as usize)", AVX, "avx2: vpshufd takes from the lower half only"),
    ("src/model.rs", "if from(k) < 2 { &a } else { &b }", "if from(k) < 2 { &b } else { &a }", AVX, "avx2: vperm2i128 swaps its registers"),
    ("src/model.rs", "(digits.contains(&1), digits.contains(&3))", "(digits.contains(&1), digits.contains(&2))", AVX, "avx2: vperm2i128 is asked for the wrong half of its third register"),
    ("src/model.rs", "(digits.contains(&1), digits.contains(&3))", "(digits[0] == 1, digits.contains(&3))", AVX, "avx2: only the lower digit of vperm2i128 counts"),
    ("src/flow.rs", "all(upper_a || a == b && upper_b)", "all(upper_a)", AVX, "avx2: one register twice in vperm2i128 is asked for only as the second"),
    ("src/flow.rs", "self.int(k, (b, all(upper_b)));", "self.int(k, (b, 128));", AVX, "avx2: the upper half of the third register of vperm2i128 may always be junk"),
    ("src/model.rs", "words: std::array::from_fn(|k| of(k / 4).words[from(k / 4) % 2 * 4 + k % 4])", "words: a.words", AVX, "avx2: vperm2i128 leaves the numbers where they were"),
    ("src/model.rs", "                w.bytes[4 * k..][..4].copy_from_slice(&x.bytes[..4]);\n", "                w.bytes[4 * k..][..4].copy_from_slice(&x.bytes[4..8]);\n                w.bytes[4 * k] = a.bytes[4 * k];\n", AVX, "avx2: `vpor` of two numbers leaves a byte out"),
    ("src/model.rs", "N::Cat(..) => runs.push(x),\n", "N::Cat(..) => runs.insert(0, x),\n", AVX, "avx2: the bytes of a number come in the wrong order"),
    ("src/symex.rs", "let now = sel(st.mem[r], at);", "let now = sel(st.mem[r], add(off, b64(k as u64 ^ 1)));", AVX, "avx2: a number written before the load comes from the wrong place"),
    ("src/encode.rs", "Words::Shl => (1, 1, 0x72, 6, x(d), reg(x(a)))", "Words::Shl => (1, 1, 0x72, 6, x(a), reg(x(d)))", AVX, "avx2: the bytes of vpslld swap the registers"),
    ("src/encode.rs", "Words::Shr => (1, 1, 0x72, 2, ", "Words::Shr => (1, 1, 0x72, 4, ", AVX, "avx2: vpsrld is written as vpsrad"),
    ("src/encode.rs", "    out.extend(imm);\n    Some(out)", "    out.extend(imm.map(|n: u8| n & 0x7f));\n    Some(out)", AVX, "avx2: the top bit of the number is lost"),
    ("src/decode.rs", "s.next().filter(|n| (1..32).contains(n))?", "s.next()?", AVX, "avx2: the decoder takes shifts by 32 and more"),
    ("src/decode.rs", "s.next().filter(|n| n & !0x33 == 0)?", "s.next()? & 0x33", AVX, "avx2: the decoder forgets that a half may be cleared"),
    ("src/syntax.rs", "if n & !0x33 == 0 {", "if n < 256 {", AVX, "avx2: a number that clears a half is let in"),
    ("src/syntax.rs", "else { 0 < n && n < 32 }", "else { n < 32 }", AVX, "avx2: a shift by 0"),
    ("src/syntax.rs", "matches!(self, Vector::Vlanes(Lanes::Xor, _, a, b) if a == b)", "matches!(self, Vector::Vlanes(Lanes::Xor | Lanes::Add, _, a, b) if a == b)", AVX, "avx2: the sum of a register with itself counts as 0"),
    ("src/flow.rs", "            Vector::Vwords(_, d, a, _) => {\n                self.int(k, (a, YMM));\n", "            Vector::Vwords(_, d, _, _) => {\n", AVX, "avx2: junk may be shifted"),
    ("src/secret.rs", "Vector::Vlanes(_, d, a, b) | Vector::Vhalves(d, a, b, _) => (d, t.regs[a as usize] || t.regs[b as usize])", "Vector::Vhalves(d, a, _, _) => (d, t.regs[a as usize]),\n            Vector::Vlanes(_, d, a, b) => (d, t.regs[a as usize] || t.regs[b as usize])", AVX, "avx2: half a secret counts as public"),
    ("src/secret.rs", " | Vector::Vwords(_, d, s, _) => (d, t.regs[s as usize])", " => (d, t.regs[s as usize]),\n            Vector::Vwords(_, d, _, _) => (d, false)", AVX, "avx2: a shifted secret counts as public"),
    ("src/decode.rs", "let (second, rest) = (15 - (two >> 3 & 15), two & 0b1000_0111);", "let (second, rest) = (15 - (two >> 3 & 15), two & 0b111);", AVX, "avx2: the decoder does not look at the bit for wide numbers"),
    ("src/check.rs", ".chain(cpus).chain(port).chain(served)", ".chain(cpus.filter(|_| false)).chain(port).chain(served)", AVX, "avx2: the report does not name the CPU"),
    ("src/cabi.rs", "if let Some((c, _)) = b.cpu {", "if let Some((c, _)) = b.cpu.filter(|_| false) {", AVX, "avx2: C callers are not checked for the CPU"),
    ("src/interp.rs", "(d, join2(&self.mem[r][o..o + 32]))", "(d, join2(&[&self.mem[r][o..o + 16], &self.mem[r][o..o + 16]].concat()))", AVX, "avx2: a run loads the first half twice"),
    ("src/flow.rs", "if let (Some((_, line)), false) = (b.cpu, needed)", "if let (Some((_, line)), false) = (b.cpu, true)", AVX, "avx2: a `cpu` line without need"),
    ("src/symex.rs", "*v = Val::Vec(model::lower(w));\n            }\n        }\n        for r in &info.regs", "let _ = w;\n            }\n        }\n        for r in &info.regs", AVX, "avx2: a loop keeps an upper half that a pass clears"),
    ("src/model.rs", "words: std::array::from_fn(|k| of(k / 4).words[from(k / 4) % 2 * 4 + k % 4]),", "words: std::array::from_fn(|k| of(k / 4).words[from(k / 4) % 2 * 4 + k % 4].or(a.words[k])),", AVX, "avx2: halves without numbers keep old ones"),
    ("src/model.rs", "_ => *runs.last_mut().unwrap() = both,", "_ => *runs.first_mut().unwrap() = both,", AVX, "avx2: pieces of a number join at the wrong end"),
    ("src/symex.rs", "let now = sel(st.mem[r], at);", "let now = { let mut m = st.mem[r]; while let (N::Store(below, i, _), None) = (node(m), as_const(sel(m, at))) { m = if as_const(i).is_none() { below } else { break } } sel(m, at) };", AVX, "avx2: a constant is kept past a write at an unknown place"),
    ("src/interp.rs", "v.mem().into_iter().for_each(one)", "v.mem().into_iter().filter(|m| m.size == 16).for_each(one)", AVX, "avx2: a run does not hold a ymm register to a `live` line"),
    ("src/solve.rs", """        if self.left == Some(0) {
            return Verdict::no_more();
        }
        let (free, count)""", """        if self.left == Some(0) {
            return Verdict::Proved;
        }
        let (free, count)""", LIMIT, "limit: the claim counts as proved when the questions are used up"),
    ("src/solve.rs", """            return Verdict::no_more();
        }
        // After""", """            return Verdict::Proved;
        }
        // After""", LIMIT, "limit: the same, seen before the question is made"),
    ("src/solve.rs", """            self.left = self.left.map(|n| n.saturating_sub(1));
            return""", """            return""", LIMIT, "limit: a question that is too long is free"),
    ("src/solve.rs", """        self.left = self.left.map(|n| n.saturating_sub(1));
        let t =""", """        let t =""", LIMIT, "limit: questions are free"),
    ("src/solve.rs", "if self.text.len() > LARGEST {", "if self.text.len() > LARGEST / 4 {", LONG, "limit: a question is cut off and asked all the same"),
    ("src/solve.rs", "self.left.is_some() && self.large {", "false {", LIMIT, "limit: a long open question is followed by others"),
    ("src/solve.rs", "self.left.is_some() && self.large {", "self.left.is_some() {", LIMIT, "limit: a short open question ends it too"),
    ("src/solve.rs", "(LARGE..=LARGEST).contains(&text.len())", "text.len() >= LARGE", LIMIT, "limit: a question that was not asked ends it too"),
    ("src/solve.rs", "if matches!(v, Verdict::Unknown(_)) && self.left.is_some() && self.large {", "if self.left.is_some() && self.large {", LIMIT, "limit: a long question with an answer ends it too"),
    ("src/check.rs", "let brief = !l0 && obs.iter().any(|o| !o.l0 && shown(&seen, o).is_some());", "let brief = !l0;", AVX, "limit: also where no run has shown a mistake"),
    ("src/check.rs", 'if brief && p.d.code == "E-UNKNOWN" {', "if brief {", ["--test", "language", "does_not_hide"], "limit: claims that the solver refutes are left open too"),
    ("src/check.rs", "if ran.is_some() && sv.left.is_none() => {}", "if ran.is_some() => {}", ["--test", "broken_library", "borrow"], "limit: an open claim takes the example of another"),
    ("src/solve.rs", """            return Verdict::no_more();
        }
        let mut memo""", """            return Verdict::Proved;
        }
        let mut memo""", LIMIT, "limit: the same, in the second form of a question"),
    ("src/check.rs", "if !r.undecided.is_empty() {\n            kv", "if false {\n            kv", OPEN, "limit: the report does not list what is open"),
    ("src/check.rs", "sv.left = Some(HINTS);", "sv.left = Some(0);", ["--test", "language", "memory_is_the_reason"], "limit: no question for the hint about memory"),
]


def run(d, bugs):
    out = []
    for tests in (TERMS, REPAIR, REP, VEC, AVX):
        subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, check=True)
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        r = subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append("CAUGHT" if fails else "COMPILE?" if "could not compile" in t else "MISSED")
        print(out[-1], "-", why, fails[:3], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    bugs = [b for b in BUGS if not sys.argv[1:] or any(w in b[4] for w in sys.argv[1:])]
    dirs = [WORK / str(i) for i in range(3)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[i::3] for i in range(3)]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
