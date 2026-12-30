#!/usr/bin/env python3
"""Play the job of .github/workflows/trust.yml for pull requests to `main` and to a branch
with a judge that accepts everything (D123).

usage: trust-job.py [WORKFLOW]

The steps run as they stand, in a small repository with stand-ins for the two scripts and for
`cargo`. Expressions are looked up in a list, so a new one makes this fail until it is added.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

FILE = Path(sys.argv[1] if sys.argv[1:] else Path(__file__).resolve().parents[1] / ".github/workflows/trust.yml")
# Each refuses a change of one file, as the real ones refuse unreviewed code and mixed commits.
REAL = {name: f"#!/bin/sh\nfor a in \"$@\"; do case $a in check|target/*) ;; *) last=$a ;; esac; done\ngit diff --quiet HEAD \"$last\" -- {file}\n" for name, file in [("check-trust.py", "code"), ("check-commits.py", "mixed")]}
PLANTED = dict.fromkeys(REAL, "#!/bin/sh\nexit 0\n")


def values(event):
    """What GitHub puts in for each expression."""
    pr = event.get("pull_request")
    push = pr is None
    base = None if push else pr["base"]
    return {
        "github.event.pull_request.head.sha || github.sha": event["sha"] if push else pr["head"],
        "github.event_name == 'push' && 'main' || github.event.pull_request.base.ref": "main" if push else base["ref"],
        "github.event_name == 'push' && github.event.before || 'refs/heads/main'": event["before"] if push else "refs/heads/main",
        "github.event_name == 'push' && github.event.before || github.event.pull_request.base.ref": event["before"] if push else base["ref"],
        "github.event.pull_request.base.sha": "" if push else base["sha"],
    }


def steps(text):
    """The steps of the job: name, condition, environment, script or checked out revision."""
    job = text.split("    steps:\n", 1)[1]
    for part in re.split(r"^      - ", job, flags=re.M)[1:]:
        part = re.sub(r"^ *#.*\n", "", "        " + part, flags=re.M)
        run = re.search(r"^        run: (?:\|\n((?:          .*\n?|\n)+)|(.*))", part, re.M)
        yield {
            "if": (re.search(r"^        if: (.*)", part, re.M) or [None, None])[1],
            "env": dict(re.findall(r"^          ([A-Z_]+): (.*)", part, re.M)),
            "run": run and (run[1] or run[2]),
            "ref": (re.search(r"^          ref: (.*)", part, re.M) or [None, None])[1],
        }


def play(origin, event, tmp):
    text = FILE.read_text()
    known = values(event)

    def fill(s):
        return re.sub(r"\$\{\{ (.*?) \}\}", lambda m: known[m[1]], s)

    head = re.search(r"^      HEAD: (.*)", text, re.M)[1]
    work = Path(tempfile.mkdtemp(dir=tmp))
    git = lambda *a: subprocess.run(["git", *a], cwd=work, check=True, capture_output=True)
    for s in steps(text):
        if s["if"]:
            assert s["if"] == "github.event_name == 'pull_request_target'", s["if"]
            if "pull_request" not in event:
                continue
        if s["ref"]:
            git("clone", "-q", str(origin), ".")
            ref = fill(s["ref"]).removeprefix("refs/heads/")
            git("checkout", "-q", "--detach", ref if re.fullmatch("[0-9a-f]{40}", ref) else f"origin/{ref}")
            continue
        env = {**os.environ, "PATH": f"{tmp}/bin:{os.environ['PATH']}", "HEAD": fill(head), **{k: fill(v) for k, v in s["env"].items()}}
        if subprocess.run(["bash", "-e", "-c", s["run"]], cwd=work, env=env, capture_output=True).returncode:
            return False
    return True


def main():
    with tempfile.TemporaryDirectory() as tmp:
        origin = Path(tmp) / "origin"
        (origin / "tools").mkdir(parents=True)
        (Path(tmp) / "bin").mkdir()
        cargo = Path(tmp) / "bin/cargo"
        cargo.write_text("#!/bin/sh\n")
        cargo.chmod(0o755)

        def git(*a):
            return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false", *a], cwd=origin, check=True, capture_output=True, text=True).stdout.strip()

        def commit(judge, code, notes, mixed="1"):
            for name in judge:
                f = origin / "tools" / name
                f.write_text(judge[name])
                f.chmod(0o755)
            (origin / "code").write_text(code)
            (origin / "notes").write_text(notes)
            (origin / "mixed").write_text(mixed)
            git("add", "-A")
            git("commit", "-qm", "x")
            return git("rev-parse", "HEAD")

        git("init", "-qb", "main")
        git("config", "uploadpack.allowAnySHA1InWant", "true")
        first = commit(REAL, "1", "1")
        git("checkout", "-qb", "planted")
        planted = commit(PLANTED, "1", "1")
        git("branch", "main2")
        git("checkout", "-qb", "same", "main")
        git("checkout", "-qb", "harmless")
        harmless = commit(REAL, "1", "2")
        git("checkout", "-qb", "bad", "main")
        bad = commit(REAL, "2", "1")
        git("checkout", "-qb", "mixed", "main")
        mixed = commit(REAL, "1", "1", "2")
        git("checkout", "-q", "bad")
        # The new code comes with its own judge.
        worse = commit(PLANTED, "2", "1")

        def pr(head, ref, sha):
            return {"pull_request": {"head": head, "base": {"ref": ref, "sha": sha}}}

        cases = [
            (True, "a harmless change", pr(harmless, "main", first)),
            (False, "unreviewed code", pr(bad, "main", first)),
            (False, "only the rule for commits is broken", pr(mixed, "main", first)),
            (False, "unreviewed code with a judge of its own", pr(worse, "main", first)),
            (False, "unreviewed code, aimed at a planted judge", pr(bad, "planted", planted)),
            (False, "a harmless change, aimed at a planted judge", pr(harmless, "planted", planted)),
            (False, "aimed at another branch that is the same as main", pr(harmless, "same", first)),
            (False, "a branch whose name starts like main", pr(harmless, "main2", first)),
            (False, "the event speaks of another state of main", pr(harmless, "main", planted)),
            (True, "a harmless push to main", {"sha": harmless, "before": first}),
            (False, "unreviewed code pushed to main", {"sha": bad, "before": first}),
        ]
        wrong = [what for want, what, event in cases if play(origin, event, tmp) != want]
        for what in wrong:
            print("wrong verdict for:", what)
        print(f"{len(cases)} cases, {len(wrong)} wrong")
        sys.exit(bool(wrong))


if __name__ == "__main__":
    main()
