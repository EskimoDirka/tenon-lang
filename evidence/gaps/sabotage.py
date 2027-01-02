"""Plant bugs that both solvers would miss, in a copy under /tmp, and see whether `tests/walk.rs` and `tests/rules.rs` notice.

Run from anywhere; about ten minutes. With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-gaps")
WALK = ["--test", "walk"]
MOVES = ["--test", "walk", "move_pointers"]
RULES = ["--test", "rules"]
ENC = ["--test", "encoder"]
NAMES = ["--test", "changes"]
PROG = ["--test", "programs", "--", "rejected", "loose"]
LANG = ["--test", "language", "--", "wipe", "secret"]
SOME = ["--test", "language", "--", "exists", "both_read", "lines"]
LONG = ["--test", "language", "--", "wide_products", "both_read"]
DIV = ["--test", "language", "--", "division", "both_read", "lines"]
HINT = ["--test", "language", "--", "refused"]
REP = ["--test", "rep"]
FROM = ["--test", "language", "--", "elements_counted"]
APART = ["--test", "elements", "--", "no_place", "loose_line"]
LONGEST = ["--test", "names", "--", "largest_length"]
ONWARDS = ["--test", "elements", "--", "followed"]
SHOWN = ["--test", "elements", "--", "shown_for_any"]
LIST = ["--test", "elements", "--", "any_length"]
ELEMS = ["--test", "elements", "--", "short_region", "build_on"]
HTTP = ["--test", "http", "--", "c_calls"]
SECOND = ["--test", "build", "--", "solver"]
NATIVE = ["--test", "native"]
DEFS = ["--test", "names"]
OWN = ["--test", "elements", "--", "own_earlier", "false_line"]
KNOWN = ["--test", "elements", "--", "known_element"]
BACK = ["--test", "elements", "--", "no_case", "own_earlier"]
SUMS = ["--test", "language", "--", "both_read", "long_sums"]
REST = ["--test", "remainders"]
READ = ["--test", "language", "--", "both_read"]
FACTS = ["--test", "terms"]
# Scripts, not Rust tests.
COMMITS = "tests/check-commits.sh"
TRUST = "cargo build -q --release --locked && tests/check-trust.sh target/release/tenon"
BUGS = [
    ("src/syntax.rs", "if params.len() != args.len() {", "if params.len() < args.len() {", DEFS, "parameters: one argument may be missing"),
    ("src/syntax.rs", "params.iter().zip(args).collect();", "params.iter().zip(args.into_iter().rev()).collect();", DEFS, "parameters: arguments in the wrong order"),
    ("src/syntax.rs", "matches!(e, Expr::Name(n) if n == w.0)", "matches!(e, Expr::Name(n) if n == with[0].0)", DEFS, "parameters: only the first is put in"),
    ("src/syntax.rs", "n if n <= PIECES => Ok(n),", "n if n > 0 => Ok(n),", DEFS, "parameters: no limit for a plain `def`"),
    ("src/contract.rs", "if taken(b, p) || params[..i].contains(p) {", "if params[..i].contains(p) {", DEFS, "parameters: a parameter hides another name"),
    ("src/contract.rs", "if taken(b, p) || params[..i].contains(p) {", "if taken(b, p) {", DEFS, "parameters: two of one name"),
    ("src/contract.rs", "if !names_in(&c.e, p) {", "if false {", DEFS, "parameters: one may be unused"),
    ("src/contract.rs", "rs.regions.iter().find(|r| r.mutable && read.contains(&r.name))", "rs.regions.iter().find(|r| r.mutable && false && read.contains(&r.name))", DEFS, "parameters: the text may read memory that changes"),
    ("src/contract.rs", "                for a in args {\n                    self.want(a, Int)?;\n                }\n", "                let _ = args;\n", DEFS, "parameters: an argument may be a truth or a wide number"),
    ("src/contract.rs", "Expr::Not(x) | Expr::Call { is: x, .. } => regions_read(x, out),", "Expr::Not(x) => regions_read(x, out),\n        Expr::Call { .. } => {}", DEFS, "parameters: memory read in a use inside a `def` is not seen"),
    ("src/contract.rs", "Expr::Not(x) | Expr::Call { is: x, .. } => names_in(x, n),", "Expr::Not(x) => names_in(x, n),\n        Expr::Call { .. } => false,", DEFS, "parameters: names used in a use are not seen"),
    ("src/contract.rs", "            Expr::Call { is, .. } => return self.value(is, s),", "            Expr::Call { is, .. } => return self.value(match &**is { Expr::Not(a) => a, a => a }, s),", SUMS, "parameters: the solver drops a `!` at the front of the text"),
    ("src/contract.rs", "        Expr::Call { is, .. } => length(b, is),", "", SUMS, "parameters: a wide result is read as a number"),
    ("src/contract.rs", "                                Int => {}\n                                Bool => return self.not(x, Int),", "                                Int | Bool => {}", SUMS, "a truth may be added to a number"),
    ("src/native.rs", "Some(libc::EAGAIN | libc::ENOMEM)", "Some(libc::ENOMEM)", NATIVE, "waiting: a lack of processes ends the run at once"),
    ("src/native.rs", "Some(libc::EAGAIN | libc::ENOMEM)", "Some(_)", NATIVE, "waiting: any error is waited for"),
    ("src/check.rs", "Len::Num(n) if n <= SHORT_REGION => (0..n).map(Some).collect(),", "Len::Num(n) if n <= SHORT_REGION => (0..n - 1).map(Some).collect(),", ELEMS, "short region: the last element need not be fixed"),
    ("src/check.rs", "Len::Num(n) if n <= SHORT_REGION => (0..n).map(Some).collect(),", "Len::Num(n) if n <= SHORT_REGION => (1..n).map(Some).collect(),", ELEMS, "short region: the first element need not be fixed"),
    ("src/check.rs", "let fixed = short && sv", "let fixed = short || sv", ELEMS, "short region: an element counts as fixed without a proof"),
    ("src/check.rs", "            facts.push(Fact::new(g.clone()));\n        }\n        !fixed", "        }\n        facts.push(Fact::new(g.clone()));\n        !fixed", ELEMS, "short region: an element that is not shown to be fixed helps to show the next"),
    ("src/check.rs", "        !fixed\n    });", "        fixed\n    });", ELEMS, "short region: elements that failed are forgotten"),
    ("src/check.rs", "Len::Num(n) if n <= SHORT_REGION => (0..n).map(Some).collect(),", "Len::Num(n) if n <= SHORT_REGION => vec![None],", ELEMS, "short region: all elements in one question"),
    ("src/check.rs", "implies(ult(g.vars[0], t), g.m)", "implies(ule(g.vars[0], t), g.m)", LIST, "in order: an element relies on itself"),
    ("src/check.rs", "implies(ult(g.vars[0], t), g.m)", "g.m", LIST, "in order: an element relies on those after it"),
    ("src/check.rs", "    let t = var(64);\n    let mut facts", "    let t = b64(0);\n    let mut facts", LIST, "in order: only the first element"),
    ("src/check.rs", "&around, &[]) == Verdict::Proved", "&around, &[]) != Verdict::out_of_steps()", LIST, "in order: anything but out of steps is a proof"),
    ("src/check.rs", "goals[long.remove(at)].1.clone()));\n", "goals[long.remove(at)].1.clone()));\n            k += 1;\n", LIST, "in order: the result that asked is taken as fixed"),
    ("src/check.rs", "!g.vars.is_empty() && in_order(&facts, &g, &outs, sv)", "!g.vars.is_empty()", APART, "in order: every `loose` line for a long region must go"),
    ("src/solve.rs", "        places.iter().all(|p| self.prove_at(facts, l0, &goal.at(&[*p]), cands, &[], Use::All) == Verdict::Proved)\n            && ", "        ", APART, "place by place: the few places are left out"),
    ("src/solve.rs", "places.iter().all(|p| self.prove_at(facts, l0, &goal.at(&[*p])", "places.iter().any(|p| self.prove_at(facts, l0, &goal.at(&[*p])", APART, "place by place: one of the few places is enough"),
    ("src/solve.rs", "\n            && self.prove_at(facts, l0, &rest, cands, &[], Use::Here) == Verdict::Proved", "", APART, "place by place: all other places are left out"),
    ("src/check.rs", "            facts.push(Fact::new(g.clone()));\n        }\n        !fixed", "        }\n        !fixed", HTTP, "short region: an element that is fixed does not help to show the next"),
    ("src/solve.rs", "if more && self.within(SHIFTED, facts, goal, cands, Use::Shifted) {", "if more {", FROM, "a failed claim passes when a line counts from elsewhere"),
    ("src/solve.rs", "if more && self.within(SHIFTED, facts, goal, cands, Use::Shifted) {", "if false {", FROM, "a line that counts from elsewhere is not used"),
    ("src/check.rs", "o.facts.iter().any(crate::solve::tried_at_few)", "false", FROM, "nothing says that a line which counts from elsewhere was hardly used"),
    ("src/cabi.rs", ", \"stderr\", \"fprintf\", \"abort\"", "", ["--test", "build", "--", "checked"], "a name of the contract hides what the C checks print with"),
    ("src/cabi.rs", " || n.starts_with(\"tenon_\")", "", ["--test", "build", "--", "checked"], "a name of the contract hides a variable of the C checks"),
    ("src/check.rs", "if o.d.msg.contains(\"exists \") {", "if false {", SOME, "a true `exists` that nothing names is called false"),
    ("src/check.rs", "o.l0 && step && helps && sv", "false && step && helps && sv", HINT, "a refused line does not name memory as the reason"),
    ("src/check.rs", "step && helps && sv.proved_by_all(&o.facts, &o.goal, &o.cands)", "step && helps", HINT, "memory is blamed for every refused line"),
    ("src/symex.rs", "            st.mem[*r] = arr_var();\n", "", WALK, "a loop remembers memory that it writes"),
    ("src/symex.rs", "                _ => forget(kinds.regs[*r as usize], reg_name((*r, 64))),", "                _ => { let _ = forget(kinds.regs[*r as usize], reg_name((*r, 64))); continue }", WALK, "a loop remembers registers that it writes"),
    ("src/symex.rs", "yes.facts.push(Fact::new(Formula::plain(t)));", "yes.facts.push(Fact::new(Formula::plain(not(t))));", WALK, "a jump is taken when it is not"),
    ("src/symex.rs", "            b = zx(32, b);", "            b = sx(32, b);", WALK, "movzx copies the sign"),
    ("src/symex.rs", "        st.flags = out.flags;", "        if x.op != Op::Neg { st.flags = out.flags; }", WALK, "neg leaves the flags"),
    ("src/symex.rs", "moved(st.mem[from], sub(src, at))", "moved(st.mem[from], sub(at, src))", WALK, "rep movsb reads from the wrong place"),
    ("src/symex.rs", "st.regs[model::RCX as usize] = Val::Int(b64(0));", "let _ = n;", WALK, "rep leaves the count"),
    ("src/symex.rs", "st.mem[p] = splice(st.mem[p], parts[k].0, parts[k].1, now[k]);", "let _ = p;", WALK, "memory written by a callee is remembered"),
    ("src/symex.rs", "            st.regs[model::RDX as usize] = Val::Int(h);", "            let _ = h;", WALK, "mul leaves rdx"),
    ("src/symex.rs", "store(mem, add(off, b64(k as u64)), *b)", "store(mem, add(off, b64((bytes.len() - 1 - k) as u64)), *b)", WALK, "a vector is stored backwards"),
    ("src/symex.rs", "Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { sub(off, v) })", "Val::Ptr(r, if x.op == Op::Add { add(off, v) } else { add(off, v) })", WALK, "sub moves a pointer up"),
    ("src/term.rs", "        N::Moved(a, k) => sel(a, add(i, k)),", "        N::Moved(a, k) => sel(a, sub(i, k)),", RULES, "moved memory goes the wrong way"),
    ("src/term.rs", "if x == y && m == n + 1 =>", "if x == y && m > n =>", RULES, "parts with a hole between them are joined"),
    ("src/term.rs", "N::Zx(_, x) if lo >= width(x) => bv(hi - lo + 1, 0),", "N::Zx(_, x) if hi >= width(x) => bv(hi - lo + 1, 0),", RULES, "low bits of a widened number are lost"),
    ("src/term.rs", "        (Some(x), _) if x == mask(width(a)) => bool(false),", "        (Some(x), _) if x >= mask(width(a)) - 1 => bool(false),", RULES, "nothing is above the second largest number"),
    ("src/term.rs", "        _ if matches!(node(b), N::Sub(_, q) if q == a) => kids(node(b))[0],", "        _ if matches!(node(b), N::Sub(p, _) if p == a) => kids(node(b))[1],", RULES, "a sum with a difference"),
    ("src/term.rs", "if a.0 == b.0 {\n        return a.1 != b.1;", "if true {\n        return a.0 != b.0 || a.1 != b.1;", RULES, "places with other names count as different"),
    # The checker changes of D93 to D95.
    ("src/decode.rs", "if !same {", "if false {", ENC, "bytes that say something else are confirmed"),
    ("src/decode.rs", "c == d && label(l) == Some(end + far)", "c == d", ENC, "a jump may lead anywhere"),
    ("src/decode.rs", "block(n) == Some(end + far)", "true", ENC, "a call may lead anywhere"),
    ("src/decode.rs", "if at != image.len() || ", "if ", ENC, "code behind the last block"),
    ("src/decode.rs", "(self.r + self.x == 0).then_some(n + self.b)", "Some(n + self.b)", ENC, "an unneeded prefix byte"),
    ("src/log.rs", "if let Some(n) = other {", "if let (Some(n), false) = (other, true) {", NAMES, "a key signs under two names"),
    ("src/log.rs", "self.keys.get(name).is_some_and(|k| k != key)", "false", NAMES, "a name has two keys"),
    ("src/log.rs", "                st.met(&e.by, &key).map_err(bad)?;", "                let _ = &key;", NAMES, "a log written by hand may break the rule"),
    ("src/keys.rs", "mode() & 0o077 != 0", "mode() & 0o007 != 0", NAMES, "the group may read a key file"),
    ("src/keys.rs", "if l != line && (n == name || k == key) {", "if l != line && n == name {", NAMES, "the issuer gives a key a second name"),
    ("src/keys.rs", "if l != line && (n == name || k == key) {", "if l != line && k == key {", NAMES, "the issuer gives a name a second key"),
    ("src/check.rs", "let others: Vec<&Loose> = b.loose.iter().filter(|x| !std::ptr::eq(*x, l)).collect();", "let others: Vec<&Loose> = b.loose.iter().collect();", NAMES, "every `loose` line counts as unneeded"),
    ("src/check.rs", "if without.all(", "if false && without.all(", PROG, "unneeded `loose` lines pass"),
    ("src/log.rs", ' || l.starts_with("  reveal ")', "", NAMES, "`reveal` needs no approval in a log"),
    ("src/syntax.rs", "trusted.or(loose).or(b.reveal.first().map(|x| (x.1, \"reveal\")))", "trusted.or(loose)", LANG, "`reveal` needs no approval without a log"),
    ("src/secret.rs", "        if !copy && t.regs[RAX as usize] {", "        if false {", REP, "a fill with a secret byte"),
    ("src/secret.rs", "            t.flags = c.b.wipe.is_none();", "            t.flags = false;", LANG, "a callee leaves its flags"),
    ("src/secret.rs", "            *s = n > 0 && (*s || c.b.wipe.is_none());", "            *s = n > 0 && *s;", LANG, "a callee leaves its stack"),
    ("src/secret.rs", "            *s = n > 0 && (*s || c.b.wipe.is_none());", "            *s = n > 0 && c.b.wipe.is_none();", LANG, "a callee did not use its stack"),
    ("src/secret.rs", "        if c.b.clobber_flags {\n            t.flags", "        if true {\n            t.flags", LANG, "a callee did not touch the flags"),
    ("src/secret.rs", "        start.flags = true;\n", "", LANG, "flags of the caller stay as they were"),
    ("src/secret.rs", "            t.old[r as usize] = c.b.wipe.is_none() && !", "            t.old[r as usize] = false && !", LANG, "a callee leaves its registers"),
    ("src/secret.rs", "filter(|r| t.regs[**r as usize] || t.old[**r as usize])", "filter(|r| t.regs[**r as usize])", LANG, "a register of the caller is left behind"),
    ("src/secret.rs", "any(|x| x.reg == (r as u8, 64))", "any(|x| x.reg.0 as usize == r)", LANG, "the rest of a narrow input"),
    ("src/secret.rs", "            if self.rs[p].len == Len::Num(*len) && self.rs[p].elem == *elem {", "            if true {", LANG, "a part of a region is revealed"),
    ("src/secret.rs", "self.rs[p].len == Len::Num(*len) && self.rs[p].elem == *elem", "self.rs[p].len == Len::Num(*len)", LANG, "a part of a region with longer elements is revealed"),
    ("src/contract.rs", "b.outs.iter().find(|o| o.reg.1 != 64)", "b.outs.iter().find(|o| o.reg.1 > 64)", LANG, "the rest of a narrow result"),
    ("src/secret.rs", ".take(1 + c.b.stack as usize / 8)", ".take(1)", LANG, "only the return address of a callee counts"),
    ("src/secret.rs", "t.regs[*r as usize] || t.old[*r as usize];", "t.regs[*r as usize];", LANG, "the caller's registers stay on the stack"),
    ("src/secret.rs", "            t.old[*r as usize] &= *w < 32;", "            t.old[*r as usize] = false;", LANG, "a narrow write replaces the register"),
    ("src/secret.rs", "                t.old[*r as usize] = t.slots.get(t.stack.len()).is_some_and(|s| *s);\n", "", LANG, "a popped register is known"),
    ("src/secret.rs", "        self.slots.iter_mut().zip(&o.slots).for_each(|(a, b)| *a |= b);\n", "", LANG, "slots differ between two ways"),
    ("src/secret.rs", "        if t.flags && self.b.clobber_flags {\n            self.bad(\"the flags may", "        if false {\n            self.bad(\"the flags may", LANG, "flags are left behind"),
    ("tools/check-commits.py", '"GIT_NO_REPLACE_OBJECTS": "1", ', "", COMMITS, "a replace ref hides a commit"),
    ("tools/check-commits.py", '"GIT_GRAFT_FILE": os.devnull + "/none"', '"X": ""', COMMITS, "a graft hides a commit"),
    ("tools/check-trust.py", "if n > old and issuer != issuers[-1]:", "if False:", TRUST, "an old issuer still counts"),
    ("tools/check-trust.py", "if names.setdefault(e[\"key\"], e[\"by\"]) != e[\"by\"]:", "if False:", TRUST, "one key signs under two names in two logs"),
    ("src/contract.rs", "if *some && !self.bound.is_empty()", "if false", SOME, "exists under forall"),
    ("src/contract.rs", "let s = self.go(body, !some)?;", "let s = self.go(body, true)?;", SOME, "forall under exists"),
    ("src/contract.rs", "return if s.none { bool(false) } else { is };", "return if s.none { bool(true) } else { is };", SOME, "a goal with exists is taken as shown"),
    ("src/contract.rs", "let is = conj(range, m);", "let is = m;", SOME, "exists forgets its range"),
    ("src/contract.rs", "if (r? != 0) == *some {", "if r? == 0 {", SOME, "the test runner reads exists as forall"),
    ("src/symex.rs", "let claim = self.claim(&st, &names, &c.e);\n            self.line(&st, false, Diag::new(\"E-GIVE\"", "let claim = crate::contract::Claim { goal: f.clone(), denied: None };\n            self.line(&st, false, Diag::new(\"E-GIVE\"", SOME, "a give with exists names its own element"),
    ("src/long.rs", "let two = wide_add(&[mul(*x, *y), mul_high(*x, *y)], &[carry, b64(0)]);", "let two = wide_add(&[mul(*x, *y), b64(0)], &[carry, b64(0)]);", LONG, "a long product without upper halves"),
    ("src/long.rs", "let top = or(and(a, b), and(or(a, b), xor(r, b64(u64::MAX))));", "let top = and(a, b);", LONG, "a carry gets lost in a contract"),
    ("src/contract.rs", "let mut out = vec![0u8; x.len() + y.len()];", "let mut out = vec![0u8; x.len()];", LONG, "a long product is cut off in runs"),
    ("src/contract.rs", "self.need(s, not(eq(c, b64(0))));", "", DIV, "a contract divides by 0"),
    ("src/contract.rs", "if *o == BinOp::Div { udiv(a, c) } else { urem(a, c) }", "udiv(a, c)", DIV, "a remainder is a quotient"),
    ("src/model.rs", "eq(ext(w - 1, w - 1, or(and(a, b), and(or(a, b), xor(r, bv(w, mask(w)))))), bv(1, 1))", "eq(ext(w - 1, w - 1, and(a, b)), bv(1, 1))", ["--test", "hardware"], "adc loses a carry"),
    ("src/model.rs", "high: Some(urem(old(), b)), flags: Flags::default()", "high: Some(bv(w, 0)), flags: Flags::default()", ["--test", "hardware"], "div leaves no remainder"),
    ("src/model.rs", "            Op::Bsf | Op::Div => 0,", "            Op::Bsf => 0,", ["--test", "hardware"], "div sets flags"),
    ("src/encode.rs", "emit(64, &[0xf7], 6, &src", "emit(64, &[0xf7], 7, &src", ["--test", "encoder"], "div is encoded as idiv"),
    ("src/symex.rs", "(high, eq(self.int(st, high), b64(0)),", "(high, bool(true),", DIV, "div with something in rdx"),
    ("src/symex.rs", "(r, not(eq(b, b64(0))), format!", "(r, bool(true), format!", DIV, "div by 0"),
    ("src/flow.rs", "            if i.op == Op::Div {\n                self.int(k, (RDX, 64));\n            }\n", "", DIV, "div reads an unknown rdx"),
    ("src/calls.rs", "matches!(x.op, crate::model::Op::Mul | crate::model::Op::Div)", "x.op == crate::model::Op::Mul", DIV, "a loop forgets that div writes rdx"),
    ("src/secret.rs", "if i.op == Op::Div && (out || t.regs[RDX as usize]) {", "if false {", LANG, "div of a secret"),
    ("src/interp.rs", "if m.num(*r) == 0 || m.num((model::RDX, 64)) != 0 =>", "if false =>", DIV, "a run divides by 0"),
    ("src/solve.rs", "implies(real, conj(ult(rem, b), ule(quot, a)))", "conj(ult(rem, b), ule(quot, a))", ["--test", "terms"], "a remainder by 0 is said to be small"),
    ("src/solve.rs", "ule(quot, b64(u64::MAX / c)), ", "", ["--test", "terms"], "a quotient may wrap around"),
    ("src/solve.rs", "vec![ule(high, most)]", "vec![ult(high, most)]", ["--test", "terms"], "the largest product is left out"),
    ("src/solve.rs", "let exact = pairs.iter().all(|p| p.0 && as_const(p.2).is_some_and(|c| c > 0));", "let exact = true;", ["--test", "terms"], "free numbers count as counterexamples"),
    ("src/solve.rs", "                facts.push(Fact::new(g));\n                ok\n", "                facts.push(Fact::new(g));\n                let _ = ok;\n                true\n", ["--test", "terms"], "one element of a long number is enough"),
    ("src/term.rs", "x.checked_div(y).unwrap_or(mask(w))", "x.checked_div(y).unwrap_or(0)", ["--test", "terms"], "dividing by 0 gives 0"),
    ("src/term.rs", "(n.min(k), if plus", "(n.max(k), if plus", ["--test", "terms"], "a sum of known and unknown low bits is known"),
    ("src/term.rs", "if plus { v.wrapping_add(z) } else { v.wrapping_sub(z) }", "v.wrapping_add(z)", ["--test", "terms"], "low bits of a difference"),
    ("src/term.rs", "both > 0 && (v ^ z) & mask(both) != 0", "(v ^ z) & mask(n.max(k)) != 0", ["--test", "terms"], "unknown low bits differ"),
    ("src/solve.rs", "Some(ite(eq(back(i, k), back(j, k)), v, look(a, i, bytes, left - 1)?))", "Some(ite(eq(back(i, k), back(j, k)), look(a, i, bytes, left - 1)?, v))", ["--test", "terms"], "a write is read everywhere but where it went"),
    ("src/solve.rs", "let c = b64(more.wrapping_sub(k));", "let c = b64(more & !k);", ["--test", "terms"], "bytes of an element are looked up apart"),
    ("src/solve.rs", ".map(|r| low_bits(r.1).0).min()", ".map(|r| low_bits(r.1).0).max()", ["--test", "terms"], "elements of two sizes in one memory"),
    ("src/solve.rs", "        if out == old {\n            return memo;", "        if true {\n            return memo;", ["--test", "terms"], "a place read from memory is forgotten"),
    ("src/solve.rs", "(elem(a, back(i, k)), k as u8)", "(elem(a, back(i, k)), 0)", ["--test", "terms"], "each byte of an element is the lowest"),
    ("src/contract.rs", "(1..self.outer as u64 / self.inner as u64)", "(1..1)", ["--test", "elements"], "promises about bytes reach only the first of an element"),
    ("src/solve.rs", "a == i && !mentions(k, i) => add(at, k),", "a == i && !mentions(k, i) => sub(at, k),", ["--test", "elements"], "a place moved back is looked for ahead"),
    ("src/solve.rs", "m: implies(ult(v, t), goal.m), ..goal.clone() }));\n            if let", "m: implies(ule(v, t), goal.m), ..goal.clone() }));\n            if let", ONWARDS, "onwards: the element itself is taken for granted"),
    ("src/solve.rs", "m: implies(ult(v, t), goal.m), ..goal.clone() }));\n            if let", "m: goal.m, ..goal.clone() }));\n            if let", ONWARDS, "onwards: all elements are taken for granted"),
    ("src/solve.rs", "newest.into_iter().chain([any]).all(", "newest.into_iter().all(", ONWARDS, "onwards: only the newest element is shown"),
    ("src/solve.rs", "newest.into_iter().chain([any]).all(", "[any].into_iter().all(", ONWARDS, "onwards: the newest element is left out"),
    ("src/solve.rs", "N::Conj(a, b) => [parts(a), parts(b)].concat(),", "N::Conj(a, _) => parts(a),", ONWARDS, "onwards: only the first part of a claim is shown"),
    ("src/solve.rs", "parts(g.m).into_iter().all(", "parts(g.m).into_iter().any(", ONWARDS, "onwards: one part of a claim is enough"),
    ("src/contract.rs", "BinOp::Mul => len[0] + len[1],", "BinOp::Mul => len[0].max(len[1]),", LONGEST, "length: a product is as long as its longer side"),
    ("src/contract.rs", "if wide && n > PRODUCT {", "if wide && n >= PRODUCT {", LONGEST, "length: the product of two of the widest is refused"),
    ("src/contract.rs", "BinOp::Add => len[0].max(len[1]) + 1,", "BinOp::Add => len[0].max(len[1]),", LONGEST, "length: the carry of a sum is not counted"),
    ("src/contract.rs", "(Wide(m), Wide(n)) => Wide(m.max(n)),", "(Wide(m), Wide(_)) => Wide(m),", LONGEST, "length: only the first branch of an if counts"),
    ("src/check.rs", "(0..=last.clamp(MAX + 1, SHORT_REGION))", "(0..=MAX + 1)", SHOWN, "shown: the search for two results stops at the fifth place"),
    ("src/solve.rs", 'const SECOND_LIMITS: [&str; 2] = ["--memory-limit", "4000"];', 'const SECOND_LIMITS: [&str; 4] = ["--time-limit-per", "30000", "--memory-limit", "4000"];', SECOND, "busy: Bitwuzla has a limit that goes by the clock"),
    ("src/solve.rs", "now.zip(start).is_some_and(|(n, s)| n.saturating_sub(s) > work)", "last.1.elapsed() > work", SECOND, "busy: work is counted by the clock"),
    ("src/solve.rs", 'if l == "--" && self.to.is_some() =>', 'if l == "--" =>', SECOND, "busy: the marker ends the answer of Bitwuzla too"),
    ("src/solve.rs", "if tx.send(l).is_err() || last {", "if last || tx.send(l).is_err() {", SECOND, "busy: an answer that cannot be read ends like any other"),
    ("src/solve.rs", "Ok(Some(end)) if end.success() =>", "Ok(Some(_)) =>", SECOND, "busy: an answer before a crash counts"),
    ("src/solve.rs", "if now != last.0 {", "if now.is_none() {", SECOND, "busy: a solver that works hangs"),
    ("src/solve.rs", 'return Err("the solver hung".into());', "return Ok(lines);", SECOND, "busy: what a solver said before it hung is its answer"),
    ("src/solve.rs", "self.odd = Some(why.clone())", "{}", SECOND, "busy: the first reason is lost"),
    ("src/solve.rs", "Ok(got) if got == want => {}", "Ok(got) if got.starts_with(want) => {}", SECOND, "busy: the start of an answer is enough"),
    ("src/solve.rs", 'Err(e) => v = Verdict::Unknown(format!("Z3 says {want}, but Bitwuzla gave no answer: {e}")),', "Err(_) => {}", SECOND, "busy: no answer from Bitwuzla counts as agreement"),
    ("src/solve.rs", "if v == Verdict::out_of_steps()", "if false && v == Verdict::out_of_steps()", ["--test", "elements"], "no second try with memory as a function"),
    ("src/interp.rs", "let high = m.num((model::RDX, 64)) != 0;\n", "let high = true;\n", DIV, "a division by 0 gets the wrong reason"),
    ("src/cabi.rs", "r.mutable && (*j > k || !s.mutable)", "r.mutable && !s.mutable", ["--test", "build", "--", "checked"], "two changed regions may overlap in C"),
    ("src/cabi.rs", "{off} % {} == 0 && ", "{} > 0 && ", ["--test", "build", "--", "checked"], "a pointer into the middle of an element passes in C"),
    ("src/cabi.rs", "_ => format!(\"(uint64_t){}\", c_name(n)),\n            },", "_ => c_name(n),\n            },", ["--test", "build", "--", "checked"], "small numbers become int in C"),
    ("src/cabi.rs", "(true, s) => format!(\"{{ int tenon_met = 0;", "(true, s) => format!(\"{{ int tenon_met = 1;", ["--test", "build", "--", "checked"], "exists always holds in C"),
    ("src/check.rs", "        interp::allowed(b, rs, &i).map(|_| i)\n", "        Some(i)\n", ["--test", "programs", "tables"], "an input that the solver names is not checked"),
    ("src/check.rs", "disj(any, not(eq(e.names[n], b64(*v))))", "bool(true)", ["--test", "programs", "tables"], "the solver names one input again and again"),
    ("src/check.rs", "if sv.dry > dry {", "if false {", ["--test", "programs", "hard_blocks"], "pairs of edits after the solver ran out"),
    ("src/symex.rs", "                    st.regs[d as usize] = st.regs[s as usize];\n                    return;", "                    return;", MOVES, "pointers: `mov` of a pointer does nothing"),
    ("src/symex.rs", "                    st.regs[d as usize] = st.regs[s as usize];\n                    return;", "                    if st.regs[d as usize] != self.e.regs[d as usize] {\n                        st.regs[d as usize] = st.regs[s as usize];\n                    }\n                    return;", MOVES, "pointers: `mov` of a pointer into a register that holds what it held at entry does nothing"),
    ("src/symex.rs", "                    let at = |base| model::address(base, index, m.disp);", "                    let at = |base| model::address(base, index, m.disp);\n                    if d != m.base && matches!(st.regs[m.base as usize], Val::Ptr(..)) {\n                        return;\n                    }", MOVES, "pointers: `lea` from a pointer does nothing"),
    ("src/symex.rs", "Kind::Pop(r) => st.regs[*r as usize] = st.stack.pop().expect(\"flow analysis let an empty stack be popped\"),", "Kind::Pop(r) => match st.stack.pop().unwrap() {\n                    Val::Ptr(..) => {}\n                    v => st.regs[*r as usize] = v,\n                },", MOVES, "pointers: `pop` of a pointer does nothing"),
    ("src/symex.rs", "        for r in &info.regs {\n", "        for r in &info.regs {\n            if st.regs[*r as usize] == self.e.regs[*r as usize] {\n                continue;\n            }\n", MOVES, "pointers: a loop does not forget what a register held at entry"),
    ("src/symex.rs", "        for r in &c.clobber {\n", "        for r in &c.clobber {\n            if st.regs[*r as usize] == self.e.regs[*r as usize] {\n                continue;\n            }\n", MOVES, "pointers: a call does not forget what a register held at entry"),
    ("src/symex.rs", "    fn ins(&mut self, st: &mut State, x: &Ins, line: usize) {\n", "    fn ins(&mut self, st: &mut State, x: &Ins, line: usize) {\n        if matches!((x.op, x.dst, x.src), (Op::Mov, Opnd::Reg((3, _)), Opnd::Imm(_))) {\n            return;\n        }\n", MOVES, "pointers: a number put into rbx is overlooked"),
    # Earlier elements in a step, and steps back to known elements (D143, D144).
    ("src/contract.rs", "self.need(s, ule(i, last));", "", OWN, "steps: any element of its own may be used"),
    ("src/contract.rs", "self.need(s, ule(i, last));", "self.need(s, ule(i, add(last, b64(1))));", OWN, "steps: the element itself may be used"),
    ("src/contract.rs", "vec![(q.var.clone(), k - 1)]", "vec![(q.var.clone(), k)]", OWN, "steps: a run works out the next element"),
    ("src/interp.rs", "Ok(false) => wrong.push(c.line),", "Ok(false) if wrong.is_empty() => wrong.push(c.line),\n                        Ok(false) => {}", OWN, "steps: a run shows only the first false line"),
    ("src/check.rs", "let on = runs(b, f, &past, false);", "let on = runs(b, f, &past, true);", OWN, "steps: a run stops at the false line"),
    ("src/term.rs", "n > 0 && m & !mask(n) == 0", "n > 0", RULES, "steps: a mask with bits that are not known"),
    ("src/term.rs", ".min(width(t)), v.wrapping_mul(k))", ".min(width(t)), v)", RULES, "steps: low bits of a product"),
    ("src/term.rs", "as_const(c).unwrap().wrapping_mul(k)", "as_const(c).unwrap()", RULES, "steps: a product of a sum"),
    ("src/term.rs", "*plus = plus.wrapping_add(v.wrapping_mul(times))", "*plus = plus.wrapping_add(v)", RULES, "steps: a constant in an index is not multiplied"),
    ("src/term.rs", "go(b, times.wrapping_neg(), sum, plus, left);", "go(b, times, sum, plus, left);", RULES, "steps: a difference in an index is taken for a sum"),
    ("src/term.rs", "    if left == 0 {\n        return i;\n    }\n", "", RULES, "steps: a long index is cut off"),
    ("src/term.rs", "if m & m.wrapping_add(1) == 0 && m != 0 =>", "if m != 0 =>", RULES, "steps: any mask cuts to low bits"),
    ("src/term.rs", "cat(zx(32, x), zx(32, x))", "cat(zx(32, x), bv(32, 0))", RULES, "steps: only one copy for a rotation"),
    ("src/term.rs", "(Some(j), Some(own)) => element(own + j, k[0]),", "(Some(j), Some(own)) => element(own + j, add(k[0], b64(1))),", OWN, "steps: a step takes the element after"),
    ("src/solve.rs", "for c in [c, not(c)] {", "for c in [c] {", BACK, "steps: only one case is looked at"),
    ("src/solve.rs", "for c in [c, not(c)] {", "for c in [not(c)] {", BACK, "steps: only the other case is looked at"),
    ("src/solve.rs", "if self.sat(&ask, &[]) == Verdict::Proved {\n                memo.insert(v, b64(k));", "if self.sat(&ask, &[]) != Verdict::out_of_steps() {\n                memo.insert(v, b64(k));", BACK, "steps: a place is taken for the one tried"),
    ("src/solve.rs", "says.retain(|(_, yes)| now.next() == Some(*yes as u64));", "says.retain(|_| now.next().is_some());\n                    break;", BACK, "steps: a comparison is taken as in the one case tried"),
    ("src/solve.rs", "if follows(goal) && self.prove_onwards(facts, goal, cands) || self", "if self", KNOWN, "steps: a known element ends the search"),
    ("src/solve.rs", "let each = (0..n).map(|k| self.prove_back", "let each = (1..n).map(|k| self.prove_back", BACK, "steps: the first element is left out"),
    ("src/solve.rs", "let each = (0..n).map(|k| self.prove_back", "let each = (0..n - 1).map(|k| self.prove_back", BACK, "steps: the last element is left out"),
    ("src/solve.rs", "self.closed = true;\n        let proved", "self.closed = true;\n        let goal = &Formula { m: bool(true), ..goal.clone() };\n        let proved", BACK, "steps: nothing is asked about elements as numbers"),
    ('src/algebra.rs', 'self.and_power(sum, w, &over, true)?', 'self.and_power(sum, w, &over, false)?', REST, 'remainders: a dropped carry is added'),
    ('src/algebra.rs', 'let sum = self.plus(x, &y)?;\n                self.and_power(sum, w, &over, true)?', 'self.plus(x, &y)?', REST, 'remainders: a sum never passes 2^64'),
    ('src/algebra.rs', 'self.and_power(less, w, &under, false)?', 'less', REST, 'remainders: a difference never goes below zero'),
    ('src/algebra.rs', 'self.and_power(product, 64, &high, true)?', 'product', REST, 'remainders: a product never passes 2^64'),
    ('src/algebra.rs', 'let (x, above) = (self.moved(a, l)?, self.moved(a, h + 1)?);\n                self.and_power(x, w, &above, true)?', 'self.moved(a, l)?', REST, 'remainders: bits above a cut stay in'),
    ('src/algebra.rs', 'if may_be_set(a) & may_be_set(b) == 0 =>', 'if true =>', REST, 'remainders: `or` is always a sum'),
    ('src/algebra.rs', 'if as_const(m).is_some_and(|m| one_run(m)) =>', 'if as_const(m).is_some() =>', REST, 'remainders: a mask with a hole is one stretch'),
    ('src/algebra.rs', 'vec![over(a, b), over(sum, x)]', 'vec![over(a, b)]', REST, 'remainders: the carry of a carry is left out'),
    ('src/algebra.rs', 'matches!(node(p[0]), N::Var(..)) && alone(p[0], &zero)', 'matches!(node(p[0]), N::Var(..))', REST, 'remainders: an unknown goes out that is on both sides'),
    ('src/algebra.rs', 'let value = self.times(&zero, &self.minus(&self.power(0)))?;', 'let value = zero;', REST, 'remainders: an unknown goes out with the wrong sign'),
    ('src/long.rs', 'sum(&low, &wide_mul(&high, &[b64(c)]))', 'sum(&low, &high)', REST, 'remainders: 2^k counts as 1'),
    ('src/long.rs', 'if node(at) != N::Zero {', 'if false {', REST, 'remainders: a remainder above other parts is dropped'),
    ('src/algebra.rs', 'if some != or(a, b) || no != xor(r, b64(u64::MAX)) {', 'if no != xor(r, b64(u64::MAX)) {', REST, 'remainders: a carry of other numbers'),
    ('src/algebra.rs', 'if some != or(a, b) || no != xor(r, b64(u64::MAX)) {', 'if some != or(a, b) {', REST, 'remainders: a carry of another sum'),
    ('src/solve.rs', 'let same = (k, c) == (k2, c2);', 'let same = true;', REST, 'remainders: two divisors count as one'),
    ('src/solve.rs', '(N::Mod(k2, c2, a), N::Mod(_, _, b)) if (k, c) == (k2, c2) => Some((a, b)),', '(N::Mod(_, _, a), N::Mod(_, _, b)) => Some((a, b)),', REST, 'remainders: known by another divisor'),
    ('src/long.rs', 'let twice = wide_add(&p, &p);', 'let twice = wide_add(&wide_add(&p, &p)[..p.len()], &p);', REST, 'remainders: folding ends one multiple early'),
    ('src/long.rs', 'ite(less, *a, b)).collect()', 'ite(bool(true), *a, b)).collect()', REST, 'remainders: the last subtraction is left out'),
    ('src/long.rs', 'if last.is_power_of_two() && rest.iter().all(|x| *x == 0) {', 'if last.is_power_of_two() {', REST, 'remainders: any P with one high bit is a power of two'),
    ('src/long.rs', '(turned.next().is_none() && ', '(', REST, 'remainders: P may be far below a power of two'),
    ('src/solve.rs', '_ => false,\n    };\n    parts.into_iter().filter(|(a, b, found)|', '_ => false,\n    };\n    let all = |m: T, m2: T, found: &[u8]| all(m, m2, found) || !found.is_empty();\n    parts.into_iter().filter(|(a, b, found)|', REST, 'remainders: remainders are equal if one part is'),
    ('src/solve.rs', 'left.retain(|p, _| !p.contains(&t));\n            }', 'left.retain(|p, _| !p.contains(&t));\n            }\n            left.retain(|p, _| !p.contains(&t));', REST, 'remainders: an unknown carry counts as 0'),
    ('src/solve.rs', 'out.push(ule(v, b64(mask((k % 64) as u8))));', 'out.push(ult(v, b64(mask((k % 64) as u8))));', REST, 'remainders: the highest part of a remainder is too small'),
    ('src/solve.rs', 'if self.congruent(&facts, &equal, a, b) {', 'if self.congruent(&facts, &equal, a, b) || true {', REST, 'remainders: all remainders are equal'),
    ('src/solve.rs', 'let small = eq(shr(a, k), b64(0));', 'let small = bool(true);', FACTS, 'remainders: a product of a small factor never passes 2^64'),
    ('src/solve.rs', 'high.map(|high| ule(high, shr(a, k)))', 'high.map(|high| ult(high, shr(a, k)))', FACTS, 'remainders: the high half of a small product is too small'),
    ('src/solve.rs', 'N::And(a, m) => above(m).max(above(a)),', 'N::And(a, m) | N::Or(a, m) => above(m).max(above(a)),', FACTS, 'remainders: zeros on top of `or`'),
    ('src/syntax.rs', 'let n = [&q.first, &q.step].map(|e| crate::contract::length(b, e)).into_iter().max().unwrap();', 'let n = crate::contract::length(b, &q.first);', REST, 'remainders: an element is as long as the first one'),
    ('src/term.rs', '(Some(j), Some(own)) => element(own + j, k[0]),', '(Some(j), Some(own)) => element(own + j / 2, k[0]),', REST, 'remainders: parts of an element get mixed up'),
    ('src/solve.rs', '[(None, ule(x[0].end, y[0].end)), (None, firsts), (Some(inside), steps)]', '[(None, firsts), (Some(inside), steps)]', REST, 'called sums: ours may end before theirs'),
    ('src/solve.rs', '[(None, ule(x[0].end, y[0].end)), (None, firsts), (Some(inside), steps)]', '[(None, ule(x[0].end, y[0].end)), (Some(inside), steps)]', REST, 'called sums: the first elements may differ'),
    ('src/solve.rs', '[(None, ule(x[0].end, y[0].end)), (None, firsts), (Some(inside), steps)]', '[(None, ule(x[0].end, y[0].end)), (None, firsts)]', REST, 'called sums: the steps may differ'),
    ('src/solve.rs', 'let inside = ult(k, x[0].end);', 'let inside = ult(k, b64(1));', REST, 'called sums: only the first step is compared'),
    ('src/solve.rs', 'if n <= end.min(FEW) && defined', 'if n <= FEW && defined', REST, 'called sums: an element past the end is written out'),
    ('src/solve.rs', 'let step = step_at(&d, b64(n - 1), from);', 'let step = step_at(&d, b64(n), from);', REST, 'called sums: a written out step is the one after'),
    ('src/solve.rs', '(N::Mod(k, c, _), N::Mod(k2, c2, _)) => (k, c) == (k2, c2),\n            (N::Part(i, _), N::Part(j, _)) => i == j,', '(N::Mod(..), N::Mod(..)) => true,\n            (N::Part(i, _), N::Part(j, _)) => i == j,', REST, 'called sums: two divisors are worked out in the same way'),
    ('src/solve.rs', '(N::Part(i, _), N::Part(j, _)) => i == j,', '(N::Part(..), N::Part(..)) => true,', REST, 'called sums: two parts of a remainder are worked out in the same way'),
    ('src/solve.rs', 'let claim = if is_long(a) || is_long(b) { bool(false) } else { eq(a, b) };', 'let claim = if is_long(a) || is_long(b) { bool(true) } else { eq(a, b) };', REST, 'called sums: long numbers that are not alike are equal'),
    ('src/solve.rs', 'Some(c) => self.each_case(given, c, most, splits, began),', 'Some(c) => self.back_to_known(&{ let mut g = given.to_vec(); g.insert(g.len() - 1, c); g }, most, splits - 1, began),', REST, 'called sums: only one case of a remainder is looked at'),
    ('src/solve.rs', 'N::Not(c) => settled.insert(c, bool(false)),\n                    _ => None,\n                };', 'N::Not(c) => settled.insert(c, bool(true)),\n                    _ => None,\n                };', REST, 'called sums: what a case rules out counts as true'),
    ('src/algebra.rs', '(N::Cat(high, none), N::Zx(_, low)) if as_const(none) == Some(0) && width(low) == width(none)', '(N::Cat(high, none), N::Zx(_, low)) if as_const(none) == Some(0)', REST, 'called sums: halves of other lengths are put side by side'),
    ('src/algebra.rs', 'mul(one_sum(multiples(x)), b64(1 << width(none)))', 'one_sum(multiples(x))', REST, 'called sums: a place is not multiplied'),
    ('src/algebra.rs', '_ => self.whole(ext(width(x) - 1, n, x)),', '_ => self.whole(x),', REST, 'called sums: a shifted number is the number'),
    ('src/solve.rs', 'let mut any: HashMap<T, T> = met_y.into_iter().filter(own).map(|e| (e, var(64))).collect();', 'let one = var(64);\n        let mut any: HashMap<T, T> = met_y.into_iter().filter(own).map(|e| (e, one)).collect();', REST, 'called sums: all earlier elements are the same number'),
]


def run(d, bugs):
    out = []
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        script = isinstance(tests, str)
        r = subprocess.run(["sh", "-c", tests] if script else ["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = [t.strip().splitlines()[-1]] if script and r.returncode else re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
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
