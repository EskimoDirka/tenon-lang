"""Exercise the CLI with every gh request intercepted, including the final PUT."""
import copy
import json
import runpy
import subprocess
import sys
import unittest
from unittest.mock import patch

TOOL = "tools/verified-merge.py"
REPO = "EskimoDirka/tenon-lang"
HEAD, BASE = "a" * 40, "b" * 40
ARGS = ["12", HEAD, "--merge"]
JOBS = ["trust", "commits", "test (0)", "test (1)", "test (2)", "programs", "scripts"]


class Merge(unittest.TestCase):
    def setUp(self):
        repo = {"full_name": REPO, "id": 900}
        self.pr = dict(number=12, id=120, state="open", draft=False, auto_merge=None, user=dict(login="EskimoDirka"),
                       base=dict(repo=repo, ref="main", sha=BASE), head=dict(repo=repo, ref="feature", sha=HEAD),
                       mergeable=True, mergeable_state="clean", changed_files=1)
        link = {k: self.pr[k] for k in ("number", "id", "base", "head")}
        self.final = copy.deepcopy(self.pr)
        self.files = [{"filename": "evidence/speed/lanes.py"}]
        self.policy = dict(strict_required_status_checks_policy=True,
                           required_status_checks=[dict(context=n, integration_id=15368) for n in JOBS])
        self.ruleset = dict(enforcement="active", bypass_actors=[], current_user_can_bypass="never")
        self.jobs = []
        self.data = {
            "pulls/12/files?per_page=100": self.files,
            f"compare/{BASE}...{HEAD}?per_page=1": dict(status="ahead"),
            "rulesets/30819892": self.ruleset,
            "rules/branches/main": [dict(ruleset_id=30819892, type="non_fast_forward"),
                                    dict(ruleset_id=30819892, type="required_status_checks",
                                         parameters=self.policy)],
            f"commits/{HEAD}/check-runs?filter=latest&per_page=100":
                dict(check_runs=self.jobs, total_count=7),
        }
        for i, name in enumerate(JOBS):
            run = 1 if i == 0 else 2
            self.jobs.append(dict(name=name, head_sha=HEAD, status="completed", conclusion="success",
                                  pull_requests=[copy.deepcopy(link)],
                                  app=dict(id=15368), check_suite=dict(id=run),
                                  details_url=f"https://github.com/{REPO}/actions/runs/{run}/job/{i}"))
            kind = "trust" if i == 0 else "test"
            self.data[f"actions/runs/{run}"] = dict(
                pull_requests=[copy.deepcopy(link)], head_branch="feature",
                display_title=f"Tenon PR 12 main {BASE}",
                path=f".github/workflows/{kind}.yml", check_suite_id=run,
                event="pull_request_target" if i == 0 else "pull_request",
                head_repository=repo, head_sha=HEAD, status="completed", conclusion="success")
        self.writes = []

    def invoke(self, args=ARGS):
        reads = iter([self.pr, self.final])

        def fake(cmd, **kwargs):
            root = f"repos/{REPO}/"
            self.assertEqual(cmd[:4], ["/usr/bin/gh", "api", "--hostname", "github.com"])
            self.assertTrue(cmd[4].startswith(root))
            path = cmd[4][len(root):]
            if cmd[5:]:
                self.writes.append(cmd[4:])
                result = dict(merged=True, sha="c" * 40)
            elif path == "pulls/12":
                result = next(reads)
            else:
                self.assertIn(path, self.data)
                result = self.data[path]
            return subprocess.CompletedProcess(cmd, 0, stdout=json.dumps(result))

        with patch.object(sys, "argv", [TOOL, *args]), patch("subprocess.run", fake), patch("builtins.print"):
            runpy.run_path(TOOL, run_name="__main__")

    def denied(self, args=ARGS):
        with self.assertRaises(SystemExit) as error:
            self.invoke(args)
        self.assertTrue(error.exception.code)
        self.assertFalse(self.writes)

    def test_exact_put(self):
        self.files[0]["filename"] = "src/solve.rs"
        self.invoke()
        self.assertEqual(self.writes, [[f"repos/{REPO}/pulls/12/merge", "--method", "PUT",
                                        "-f", f"sha={HEAD}", "-f", "merge_method=merge"]])

    def test_evidence_dry_run_cannot_write(self):
        self.invoke(ARGS[:2])
        self.assertFalse(self.writes)
        self.data["actions/runs/1"]["conclusion"] = "failure"
        self.denied()

    def test_options(self):
        for args in ([], ["1/merge", HEAD], ["12", HEAD[:7]], ARGS + ["--admin"],
                     ARGS[:2] + ["--auto"], ARGS + ["--repo", "other"]):
            self.denied(args)

    def test_each_job_even_for_evidence(self):
        for job in self.jobs:
            for conclusion in ("skipped", "neutral", "failure", None):
                with patch.dict(job, conclusion=conclusion):
                    self.denied()
        self.jobs.pop()
        self.denied()

    def test_same_green_head_wrong_pr_or_base(self):
        # Even if every other field and all seven conclusions still match.
        for source in [self.data["actions/runs/1"], self.data["actions/runs/2"], *self.jobs]:
            link = source["pull_requests"][0]
            for obj, change in [
                (link, dict(number=13)), (link, dict(id=121)),
                (link["base"], dict(ref="other")), (link["base"], dict(sha="c"*40)),
                (link["base"]["repo"], dict(id=901)), (link["head"], dict(ref="other")),
                (link["head"], dict(sha=BASE)), (link["head"]["repo"], dict(id=901)),
                (source, dict(pull_requests=[])), (source, dict(pull_requests=None)),
                (source, dict(pull_requests=[link, dict(link, number=13)])),
            ]:
                with self.subTest(change=change), patch.dict(obj, change):
                    self.denied()
            with patch.dict(source):
                del source["pull_requests"]
                self.denied()

    def test_event_disagrees_with_current_association(self):
        for n in (1, 2):
            run = self.data[f"actions/runs/{n}"]
            for title in (f"Tenon PR 13 main {BASE}", f"Tenon PR 12 other {BASE}",
                          f"Tenon PR 12 main {HEAD}", "ordinary title"):
                with patch.dict(run, display_title=title):
                    self.denied()
            with patch.dict(run, head_branch="other"):
                self.denied()

    def test_sources_and_races(self):
        for obj, change in [
            (self.pr, dict(id=None)), (self.pr["base"], dict(sha=None)),
            (self.pr, dict(number=13)), (self.final["head"], dict(ref="other")),
            (self.pr, dict(draft=True)), (self.pr, dict(state="closed")),
            (self.pr, dict(mergeable_state="blocked")), (self.pr, dict(changed_files=2)),
            (self.pr["head"], dict(repo={"full_name": "fork/tenon-lang"})),
            (self.final["base"], dict(sha="c"*40)), (self.final["head"], dict(sha="d"*40)),
            (self.jobs[0], dict(app={"id": 1})), (self.jobs[1], dict(name="trust")),
            (self.data["actions/runs/1"], dict(event="pull_request")),
            (self.data["actions/runs/2"], dict(head_sha=BASE)),
            (self.ruleset, dict(bypass_actors=[{}])),
            (self.policy, dict(strict_required_status_checks_policy=False)),
            (self.policy, dict(required_status_checks=self.policy["required_status_checks"][:2])),
            (self.files[0], dict(previous_filename="programs/tenon.trust")),
            (self.files[0], dict(filename=".github/workflows/trust.yml")),
        ]:
            with self.subTest(change=change), patch.dict(obj, change):
                self.denied()


if __name__ == "__main__":
    unittest.main()
