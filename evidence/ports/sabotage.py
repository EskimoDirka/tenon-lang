"""Break the code of D162 (trusted blocks and ports) on purpose, in a copy under /tmp, and see whether
tests/ports.rs notices. Run from anywhere; about 10 minutes. With words as arguments, only the bugs whose description
contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab-ports")
PORTS = ["--test", "ports"]
BUGS = [
    ("src/flow.rs", "if !self.trusted {", "if false {", PORTS, "a plain block may use a port"),
    ("src/flow.rs", "if above.and_then(|p| log_of(p, write)) != Some(log) {", "if false {", PORTS, "a tree without the port above is taken"),
    ("src/flow.rs", "if b.trusted() && !b.body.iter()", "if false && !b.body.iter()", PORTS, "trust without need"),
    ("src/flow.rs", "if !b.body.iter().any(|i| uses(&i.kind)) {", "if false {", PORTS, "ports without need"),
    ("src/flow.rs", "(_, Know::Int(_)) if x.reg.0 >= LOGS => {", "(_, Know::Int(_)) if false => {", PORTS, "a caller is told of a pointer and not of a port"),
    ("src/model.rs", "const PORTS: std::ops::Range<u16> = 0x3f8..0x400;", "const PORTS: std::ops::Range<u16> = 0x3f7..0x3ff;", PORTS, "another range of ports"),
    ("src/model.rs", "Some(LOGS + 2 * k as u8 + write as u8)", "Some(LOGS + 2 * k as u8)", PORTS, "one log for both directions"),
    ("src/syntax.rs", "let trusted = l.eat(\"trusted\");", "let trusted = l.eat(\"trusted\") || true;", PORTS, "a plain block may take things for granted"),
    ("src/syntax.rs", "if trusted && b.assume.is_empty() {", "if false {", PORTS, "a trusted block that says nothing"),
    ("src/syntax.rs", "header(b, true) + &if b.trusted() { body(b) }", "header(b, true) + &if false { body(b) }", PORTS, "the code of a trusted block changes without approval"),
    ("src/syntax.rs", "trusted.or(loose)", "None.or(loose)", PORTS, "`check` without a log passes a trusted block"),
    ("src/log.rs", "l.starts_with(\"trusted block \") || ", "", PORTS, "a new trusted block needs no approval"),
    ("src/syntax.rs", "b.assume.iter().for_each(|a| s += &format!(\"  assume \\\"{}\\\"\\n\", a.0));", "", PORTS, "what is believed is not printed"),
    ("src/encode.rs", "if *write { 0xee } else { 0xec }", "if *write { 0xec } else { 0xee }", PORTS, "`in` and `out` swapped"),
    ("src/contract.rs", "if old || !seq && !matches!(self.place, Place::Give | Place::Inv) {", "if old {", PORTS, "`need` may ask for an answer of the device"),
    ("src/contract.rs", "sent: *mutable && is_log(x.reg.0)", "sent: false", PORTS, "what was written starts with anything"),
    ("src/check.rs", "Level::Proven if !granted.is_empty() => s(\"L2-if\"),", "", PORTS, "plain L2 for what is only believed"),
    ("src/check.rs", "        for c in more {\n", "        for c in more.take(0) {\n", PORTS, "a caller does not say what it relies on"),
    ("src/check.rs", "blocks.iter().filter(|b| b.trusted()).map(named)", "blocks.iter().filter(|b| false && b.trusted()).map(named)", PORTS, "the report lists no trusted block"),
    ("src/interp.rs", "m.regs[log as usize] = V::Ptr(r, at + 1);", "m.regs[log as usize] = V::Ptr(r, at);", PORTS, "a run does not count what went through"),
    ("src/cabi.rs", "taken.replace(\"*/\", \"* /\")", "taken", PORTS, "a text can end the comment in the C header"),
    ("src/challenge.rs", "if print_contract(c) != print_contract(b) {", "if print_header(c) != print_header(b) {", PORTS, "no attack on a trusted block is possible"),
    ("src/calls.rs", "vec![crate::model::RAX, *log]", "vec![*log]", PORTS, "`in` does not change rax"),
    ("src/decode.rs", "(Kind::Port { write, .. }, Code::Port(out)) => write == out,", "(Kind::Port { .. }, Code::Port(_)) => true,", PORTS, "`build` does not see the wrong direction"),
    ("src/contract.rs", "y.name == *to && y.reg.0 < LOGS && ", "y.name == *to && ", PORTS, "a pointer into what was sent"),
    ("src/flow.rs", "_ if r.0 >= LOGS => self.bad(\"E-PORT\"", "_ if r.0 >= LOGS && false => self.bad(\"E-PORT\"", PORTS, "`inv` counts a port that the header does not name"),
    ("src/contract.rs", "elem: 1, .. } if *mutable == write) && b.outs.iter().any(|o| o.reg == x.reg)", "elem: 1, .. } if *mutable == write)", PORTS, "the `out` line may be missing"),
    ("src/flow.rs", "Kind::Call(n) if !callees.contains_key(n) => true,", "Kind::Call(n) if n.is_empty() => true,", PORTS, "a missing callee ends the program"),
    ("src/cabi.rs", "    for r in logs.iter().filter(|r| !r.ghost) {", "    for r in logs.iter().take(0) {", PORTS, "TENON_CHECK does not look at the room"),
    ("src/cabi.rs", "if b.outs.iter().all(|o| o.reg.0 >= LOGS) {", "if b.outs.is_empty() {", PORTS, "a checked function returns what does not exist"),
    ("src/term.rs", "N::Splice(..) | N::Fill(_) => true,", "N::Splice(..) => true,", PORTS, "the solver gets memory that is one byte everywhere"),
    ("src/check.rs", "    hold_unapproved(&picked, &all, log, &mut reports);\n", "", PORTS, "a caller alone passes on trust that nobody approved"),
    ("src/secret.rs", "            if x.reg.0 >= LOGS {\n                continue;", "            if false {\n                continue;", PORTS, "what a callee with a secret sends counts as secret"),
    ("src/secret.rs", ".filter(|r| *r < LOGS)", "", PORTS, "how much a callee with a secret sends counts as secret"),
    ("src/symex.rs", "if model::only_zero(log) {", "if false {", PORTS, "a block may switch interrupts on, if no run shows it"),
    ("src/interp.rs", "if model::only_zero(log) && ", "if false && ", PORTS, "no run shows that interrupts are switched on"),
]


def run(d, bugs):
    out = []
    subprocess.run(["cargo", "test", "--release", "--locked", "--no-run", "--test", "ports"], cwd=d, capture_output=True, check=True)
    for f, a, b, tests, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        try:
            r = subprocess.run(["cargo", "test", "--release", "--locked", *tests], cwd=d, capture_output=True, text=True, timeout=900)
            t = r.stdout + r.stderr
        except subprocess.TimeoutExpired:
            # A right program whose proof does not end is not accepted either.
            t = "test without_an_end ... FAILED"
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append("CAUGHT" if fails else "COMPILE?" if "test result" not in t else "MISSED")
        print(out[-1], "-", why, fails[:3], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    bugs = [b for b in BUGS if not sys.argv[1:] or any(w in b[4] for w in sys.argv[1:])]
    dirs = [WORK / str(i) for i in range(2)]
    for d in dirs:
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git", "evidence", "target"))
    with ThreadPoolExecutor(len(dirs)) as pool:
        done = sum(pool.map(run, dirs, [bugs[i::2] for i in range(2)]), [])
    print(f"{done.count('CAUGHT')} of {len(done)} caught")
