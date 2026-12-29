#!/usr/bin/env python3
"""Refuse a change that nobody may make alone (DECISIONS D51).

usage: check-trust.py print [COMMIT]          fingerprint of the trusted files in a commit
       check-trust.py check BASE HEAD TENON   everything below, for the change from BASE to HEAD

1. Every `tenon.trust` is as in BASE. Only Ron may allow another issuer, so this
   check fails on purpose until Ron has said yes and the change is merged.
2. `programs/` holds nothing but programs, their logs, `tenon.trust` and
   `trusted.log`, and no folders. All files are plain ones with plain names, so that
   git, the shell and Tenon mean the same file. Each program there has a signed log that began with its first block,
   and every log of BASE is still there, with nothing but new lines at its end. Every new
   line is certified by the last issuer in `tenon.trust`, so whoever has the key of an
   earlier one cannot add lines, not even in a new log. No key signs under two names, in
   all the logs together.
3. If trusted files differ from BASE, `programs/trusted.log` holds an approval of
   exactly these files, signed by another agent than the one who proposed them. It is
   on a line that BASE does not have, so an old version cannot come back unseen. And
   HEAD contains BASE, so what is merged is what was reviewed.
Run the script and the TENON of BASE, and nothing from HEAD, so that a change cannot
bring its own judge. `.github/workflows/trust.yml` does so.
"""
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

# Only these say nothing about which programs are accepted. Every other file is trusted, so
# that nobody has to think of each one that a build reads: `build.rs`, `.cargo/`, `.gitattributes`.
# `tenon.trust` and the logs in `programs/` have checks of their own.
HARMLESS = ("bench/", "evidence/", "samples/", "tests/", "programs/", ".gitignore")


def trusted(f):
    return not f.startswith(HARMLESS) and not (f.endswith(".md") and "/" not in f)


LOG = "programs/trusted.log"


# A replace ref or a graft in the local repository would show git another history.
PLAIN = {**os.environ, "GIT_NO_REPLACE_OBJECTS": "1", "GIT_GRAFT_FILE": os.devnull + "/none"}


def git(*a, ok=True):
    r = subprocess.run(["git", *a], capture_output=True, env=PLAIN)
    if ok and r.returncode:
        sys.exit(r.stderr.decode().strip())
    return r.stdout if r.returncode == 0 else b""


def tree(commit):
    """Mode, content and name of each file, in the order of names."""
    rows = [r.split("\t", 1) for r in git("ls-tree", "-r", "-z", commit).decode("utf-8", "backslashreplace").split("\0")[:-1]]
    return sorted(((f, *meta.split()[::2]) for meta, f in rows))


def files(commit):
    return [f for f, _, _ in tree(commit)]


def show(commit, f):
    return git("show", f"{commit}:{f}", ok=False)


def fingerprint(commit):
    """SHA-256 over name, mode and SHA-256 of each trusted file, as JSON in the order of names."""
    rows = [(f, mode, hashlib.sha256(git("cat-file", "blob", blob)).hexdigest()) for f, mode, blob in tree(commit) if trusted(f)]
    return hashlib.sha256(json.dumps(rows).encode()).hexdigest()


def lines(text):
    return [json.loads(l) for l in text.decode().splitlines()]


def signers(base, head):
    """Who signed the new lines of every log, and under which issuer."""
    issuers = show(head, "programs/tenon.trust").decode().split()
    names = {}
    for f in (f for f in files(head) if f.startswith("programs/") and f.endswith(".log")):
        old, issuer = len(show(base, f).splitlines()), None
        for n, e in enumerate(lines(show(head, f)), 1):
            if e["do"] == "trust":
                issuer = e.get("issuer")
            if e["by"] == "-" or "key" not in e:
                continue
            if names.setdefault(e["key"], e["by"]) != e["by"]:
                yield f"{f}, line {n}: the key of {e['by']} also signs as {names[e['key']]}"
            if n > old and issuer != issuers[-1]:
                yield f"{f}, line {n}: certified by an issuer that has been replaced; run `tenon key renew` first"


def programs(base, head):
    now = files(head)
    for f, mode, _ in tree(head):
        if mode not in ("100644", "100755") or not re.fullmatch(r"[A-Za-z0-9_./-]+", f):
            yield f"{f!r} is a link or has an unusual name"
    for f in files(base) + now:
        if f.split("/")[-1] == "tenon.trust" and show(base, f) != show(head, f):
            yield f"{f} names other issuers than before; only Ron can allow that"
    for f in files(base):
        if f.endswith(".log") and not show(head, f).startswith(show(base, f)):
            yield f"{f} lost or changed a line; approval logs only grow"
    for f in now:
        if not f.startswith("programs/"):
            continue
        # CI builds `programs/*.tn`. Anything else would sit there unchecked.
        if not (re.fullmatch(r"programs/[A-Za-z0-9_]+\.tn(\.log)?", f) or f in (LOG, "programs/tenon.trust")):
            yield f"{f} does not belong in programs/"
        if not f.endswith(".tn"):
            continue
        if f"{f}.log" not in now:
            yield f"{f} has no approval log; add its blocks with `tenon edit`"
            continue
        log = lines(show(head, f"{f}.log"))
        if log[0]["do"] != "trust":
            yield f"{f}.log is not signed"
        if any(e["by"] == "-" and e["do"] == "add" for e in log):
            yield f"{f} held blocks before its log began, so nobody knows who wrote them"


def reviewed(base, head, tenon):
    """Is there a valid, signed and new approval of the trusted files of this commit?"""
    with tempfile.TemporaryDirectory() as d:
        for f in (LOG, "programs/tenon.trust"):
            (Path(d) / Path(f).name).write_bytes(show(head, f))
        r = subprocess.run([tenon, "trusted", str(Path(d) / "trusted.log")], capture_output=True, text=True)
    old = len(show(base, LOG).splitlines())
    want = fingerprint(head)
    return r.returncode == 0 and any(a["print"] == want and a["line"] > old for a in json.loads(r.stdout)["approved"])


def main():
    if sys.argv[1:2] == ["print"]:
        return print(fingerprint((sys.argv[2:] or ["HEAD"])[0]))
    if sys.argv[1:2] != ["check"] or len(sys.argv) != 5:
        sys.exit(__doc__)
    base, head, tenon = sys.argv[2:]
    bad = sorted({*programs(base, head), *signers(base, head)})
    if fingerprint(base) != fingerprint(head):
        if not reviewed(base, head, tenon):
            bad.append(f"trusted files changed, and no other agent has approved {fingerprint(head)} in {LOG} since")
        if subprocess.run(["git", "merge-base", "--is-ancestor", base, head], env=PLAIN).returncode:
            bad.append("the base has moved on; merge it into this branch, so that the review is about the result")
    for b in bad:
        print(b)
    print(f"{len(bad)} problems")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
