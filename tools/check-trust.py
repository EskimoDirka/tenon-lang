#!/usr/bin/env python3
"""Refuse a change that nobody may make alone (DECISIONS D51).

usage: check-trust.py print [COMMIT]                fingerprint of the trusted files in a commit
       check-trust.py check BASE HEAD TENON [OLD]   everything below, for the change from BASE to HEAD

1. Every `tenon.trust` is as in BASE. Only Ron may allow another issuer, so this
   check fails on purpose until Ron has said yes and the change is merged.
2. Each program in `programs/` has a signed log that began with its first block,
   and every log of BASE is still there, with nothing but new lines at its end.
3. If trusted files differ from BASE, `programs/trusted.log` holds an approval of
   exactly these files, signed by another agent than the one who proposed them.
TENON is the program built from HEAD, OLD the one built from BASE. OLD judges the
review if it can, so that a change cannot bring its own judge.
"""
import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

# Everything listed as trusted in DECISIONS.md, and what decides which code that is.
# `tenon.trust` is trusted too, but it has a check of its own.
TRUSTED = ("src/", "Cargo.toml", "Cargo.lock", "tools/get-", "tools/check-", ".github/")
LOG = "programs/trusted.log"


def git(*a, ok=True):
    r = subprocess.run(["git", *a], capture_output=True)
    if ok and r.returncode:
        sys.exit(r.stderr.decode().strip())
    return r.stdout if r.returncode == 0 else b""


def files(commit):
    return git("ls-tree", "-r", "-z", "--name-only", commit).decode().split("\0")[:-1]


def show(commit, f):
    return git("show", f"{commit}:{f}", ok=False)


def fingerprint(commit):
    """SHA-256 over mode, name and SHA-256 of each trusted file, in the order of names."""
    out = hashlib.sha256()
    for row in sorted(git("ls-tree", "-r", "-z", commit).decode().split("\0")[:-1], key=lambda r: r.split("\t")[1]):
        meta, f = row.split("\t")
        if f.startswith(TRUSTED):
            mode, _, blob = meta.split()
            out.update(f"{mode} {hashlib.sha256(git('cat-file', 'blob', blob)).hexdigest()} {f}\n".encode())
    return out.hexdigest()


def lines(text):
    return [json.loads(l) for l in text.decode().splitlines()]


def programs(base, head):
    now = files(head)
    for f in files(base) + now:
        if f.split("/")[-1] == "tenon.trust" and show(base, f) != show(head, f):
            yield f"{f} names other issuers than before; only Ron can allow that"
    for f in files(base):
        if f.endswith(".log") and not show(head, f).startswith(show(base, f)):
            yield f"{f} lost or changed a line; approval logs only grow"
    for f in now:
        if not (f.startswith("programs/") and f.endswith(".tn")):
            continue
        if f"{f}.log" not in now:
            yield f"{f} has no approval log; add its blocks with `tenon edit`"
            continue
        log = lines(show(head, f"{f}.log"))
        if log[0]["do"] != "trust":
            yield f"{f}.log is not signed"
        if any(e["by"] == "-" and e["do"] == "add" for e in log):
            yield f"{f} held blocks before its log began, so nobody knows who wrote them"


def reviewed(head, tenon):
    """Is there a valid, signed approval of the trusted files of this commit?"""
    with tempfile.TemporaryDirectory() as d:
        for f in (LOG, "programs/tenon.trust"):
            (Path(d) / Path(f).name).write_bytes(show(head, f))
        r = subprocess.run([tenon, "trusted", str(Path(d) / "trusted.log")], capture_output=True, text=True)
    return r.returncode == 0 and fingerprint(head) in json.loads(r.stdout)["approved"]


def main():
    if sys.argv[1:2] == ["print"]:
        return print(fingerprint((sys.argv[2:] or ["HEAD"])[0]))
    if sys.argv[1:2] != ["check"] or len(sys.argv) not in (5, 6):
        sys.exit(__doc__)
    base, head, tenon = sys.argv[2:5]
    bad = sorted(set(programs(base, head)))
    if fingerprint(base) != fingerprint(head):
        # Before milestone 5 the program could not judge reviews.
        can = b'["trusted", log]' in show(base, "src/main.rs") and len(sys.argv) == 6
        if not reviewed(head, sys.argv[5] if can else tenon):
            bad.append(f"trusted files changed, and no other agent has approved {fingerprint(head)} in {LOG}")
    for b in bad:
        print(b)
    print(f"{len(bad)} problems")
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
