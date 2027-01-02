"""Break the milestone 2 code on purpose, one line at a time, in a copy under /tmp, and see whether the tests notice.

With words as arguments, only the bugs whose description contains one of them."""
import re
import shutil
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SRC = Path(__file__).resolve().parents[2]
WORK = Path("/tmp/sab2")
BUGS = [
    ("src/log.rs", 'if by == other || self', 'if self', "proposer approves own change"),
    ("src/log.rs", 'self.writers.get(id).is_some_and(|w| w.contains(by))', 'false', "a writer of the block approves"),
    ("src/log.rs", 'Some(None) => true,', 'Some(None) => false,', "remove and add again with an easier contract"),
    ("src/log.rs", 'if self.headers.contains_key(id) || gives_up(header) {', 'if is_loose(header) {', "a forged log line resets a header"),
    ("src/log.rs", 'None => gives_up(header),', 'None => false,', "a new loose block needs nobody"),
    ("src/log.rs", 'if line.map_err(bad)? != format!("{l}\\n") {', 'if line.map_err(bad)?.is_empty() {', "hash links are not compared"),
    ("src/log.rs", 'if self.issuer.is_none() {', 'if false {', "identity: approval in an unsigned log"),
    ("src/log.rs", 'if e.by == BEFORE && self.begun && !matches!(e.act, Act::Trust { .. }) {', 'if false {', "identity: anonymous lines after the opening"),
    ("src/log.rs", 'keys::cert_ok(&issuer, &e.by, key, cert) && ', '', "identity: any key may sign a log line"),
    ("src/log.rs", ' && keys::line_ok(key, body, sig)', '', "identity: signatures on log lines are not checked"),
    ("src/log.rs", 'if !good {', 'if false {', "identity: unsigned lines pass in a signed log"),
    ("src/log.rs", 'if w.name != e.by || !keys::cert_ok(issuer, &w.name, &w.public(), &w.cert) {', 'if false {', "identity: uncertified keys may write"),
    ("src/keys.rs", '{issuer}\\n{name}\\n{key}', '{issuer}\\n{key}', "identity: a certificate fits any name"),
    ("src/keys.rs", 'Ok(std::fs::canonicalize(d)?.join(n))', 'Ok(full.clone())', "identity: a new file in a linked folder misses its issuer"),
    ("src/edit.rs", 'if log.lines > 0 && (!in_order || log.issuers.is_empty() != known.is_empty()) {', 'if false {', "identity: the log may name other issuers"),
    ("src/edit.rs", 'if now != base {', 'if false {', "stale edits are applied"),
    ("src/edit.rs", 'lock(&log_file, libc::LOCK_EX, &at)?;', '', "no lock"),
    ("src/check.rs", 'if log.header(&b.name) != Some(&head) {', 'if false {', "headers changed by hand are not noticed"),
    ("src/check.rs", '.filter(|x| x.1.header == head)', '.filter(|x| x.1.header != head)', "open challenges are not shown"),
    ("src/check.rs", 'filter(|id| *whole && !', 'filter(|id| false && *whole && !', "missing blocks are not noticed"),
    ("src/check.rs", 'fixed = conj(fixed, not(conj(within(na, ma), within(nb, mb))));', 'fixed = bool(false);', "any loose range frees the whole region"),
    ("src/check.rs", 'later.extend(d1.into_iter().chain(d2).chain([inside])', 'later.extend(d1.into_iter().chain(d2)', "a loose range may pass the end"),
    ("src/check.rs", 'if t.failed.is_none() && t.unfinished == 0 && enough {', 'if enough {', "failed tests still give L1"),
    ("src/check.rs", 'None => t.unfinished += 1,', 'None => t.passed += 1,', "a run without end counts as a pass"),
    ("src/mutate.rs", 'let ok = seen.iter().all(|t| *t == Ok(true));', 'let ok = false;', "every changed result counts as caught"),
    ("src/contract.rs", 'let l = free(name, at, x) && free(name, at, y);', 'let l = true;', "every difference counts as loose"),
    ("src/challenge.rs", 'if r.level != Level::Proven {', 'if false {', "attack code is not checked"),
    ("src/challenge.rs", 'if print_contract(c) != print_contract(b) {', 'if false {', "attack code may use another header"),
]


def run(d, bugs):
    out = []
    for f, a, b, why in bugs:
        p = d / f
        old = p.read_text()
        assert old.count(a) == 1, (f, a, old.count(a))
        p.write_text(old.replace(a, b))
        cmd = ["cargo", "test", "--locked", "--no-fail-fast", "--test", "changes", "--test", "programs", "--",
               "--skip", "accepted_mutants", "--skip", "agent_written", "--skip", "same_input"]
        r = subprocess.run(cmd, cwd=d, capture_output=True, text=True, timeout=600)
        t = r.stdout + r.stderr
        fails = re.findall(r"^test (\S+) \.\.\. FAILED", t, re.M)
        out.append(("CAUGHT" if fails else "COMPILE?" if "could not compile" in t else "MISSED", why, fails[:3]))
        print(*out[-1], flush=True)
        p.write_text(old)
    return out


if __name__ == "__main__":
    n = 2
    if sys.argv[1:]:
        BUGS = [b for b in BUGS if any(w in b[3] for w in sys.argv[1:])]
    dirs = []
    for k in range(n):
        d = WORK / str(k)
        shutil.rmtree(d, ignore_errors=True)
        shutil.copytree(SRC, d, ignore=shutil.ignore_patterns(".git"), symlinks=True)
        dirs.append(d)
    with ThreadPoolExecutor(n) as ex:
        res = sum(ex.map(run, dirs, [BUGS[k::n] for k in range(n)]), [])
    print(sum(r[0] == "CAUGHT" for r in res), "of", len(res), "caught")
    shutil.rmtree(WORK)
    sys.exit(any(r[0] != "CAUGHT" for r in res))
