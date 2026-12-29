#!/usr/bin/env python3
"""Refuse commits that change the trusted base together with Tenon programs (DECISIONS D12),
and approval logs that lost or changed a line.

usage: check-commits.py BASE [HEAD]     checks every commit in BASE..HEAD
"""
import os
import subprocess
import sys

# The rule starts after this commit; milestone 1 was built before it was enforced. The second name
# is the same commit in the public repository, whose history leaves out private details. The names
# are full, so that no branch or tag can stand for them. Where neither exists, nothing is exempt.
START = ("edfb0257cd4749188ec6989e21e431e74e1aa08a", "713dc2a4ce74172db730259fbea3991679433b64")
PROGRAMS = (".tn", ".tn.log")
# The same as in check-trust.py. Every `tenon.trust` is trusted too: it says whose approvals count.
HARMLESS = ("bench/", "evidence/", "samples/", "tests/", "programs/", ".gitignore")


def is_trusted(f):
    if f.split("/")[-1] == "tenon.trust":
        return True
    return not f.startswith(HARMLESS) and not f.endswith(PROGRAMS) and not (f.endswith(".md") and "/" not in f)


# A replace ref or a graft in the local repository would show git another history.
PLAIN = {**os.environ, "GIT_NO_REPLACE_OBJECTS": "1", "GIT_GRAFT_FILE": os.devnull + "/none"}


def git(*a, ok=True):
    r = subprocess.run(["git", *a], capture_output=True, text=True, env=PLAIN)
    if ok and r.returncode:
        sys.exit(r.stderr.strip())
    return r.stdout if r.returncode == 0 else ""


def problems(commit):
    # Against the first parent, so a merge counts as what it brings in; its own commits are checked too.
    parents = git("rev-list", "--parents", "-n1", commit).split()[1:]
    merge = len(parents) > 1
    before = parents[0] if parents else "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    files = git("diff", "-z", "--name-only", "--no-renames", before, commit).split("\0")[:-1]
    trusted = [f for f in files if is_trusted(f)]
    programs = [f for f in files if f.endswith(PROGRAMS)]
    if trusted and programs and not merge:
        yield f"changes trusted code ({trusted[0]}) and Tenon programs ({programs[0]}); split it"
    for f in files:
        if f.endswith((".tn.log", "trusted.log")):
            old = git("show", f"{before}:{f}", ok=False)
            if not git("show", f"{commit}:{f}", ok=False).startswith(old):
                yield f"{f} lost or changed a line; approval logs only grow"


def main():
    base, head = sys.argv[1], (sys.argv[2:] or ["HEAD"])[0]
    bad = 0
    start = [s for s in START if git("rev-parse", "--verify", "--quiet", f"{s}^{{commit}}", ok=False)]
    commits = git("rev-list", "--reverse", head, "--not", base, *start).split()
    for c in commits:
        for p in problems(c):
            bad += 1
            print(f"{c[:9]} {p}")
    print(f"{len(commits)} commits checked, {bad} problems")
    sys.exit(bad > 0)


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    main()
