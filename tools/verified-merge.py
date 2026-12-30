#!/usr/bin/python3 -I
"""Check a Tenon PR, or merge the exact checked head with --merge."""
import json
import os
import pwd
import re
import subprocess
import sys

REPO = "EskimoDirka/tenon-lang"
ACTIONS = 15368
JOBS = {"trust", "commits", "scripts", "programs", "test (0)", "test (1)", "test (2)"}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def api(path, *args):
    # Ignore the caller's checkout, PATH, host, token and configuration overrides.
    result = subprocess.run(
        ["/usr/bin/gh", "api", "--hostname", "github.com", f"repos/{REPO}/{path}", *args],
        cwd="/", env={"HOME": pwd.getpwuid(os.getuid()).pw_dir, "PATH": "/usr/bin",
                      "GH_PROMPT_DISABLED": "1"},
        check=True, stdout=subprocess.PIPE, timeout=30)
    return json.loads(result.stdout)


def protection():
    ruleset = api("rulesets/30819892")
    require(ruleset["enforcement"] == "active" and ruleset["bypass_actors"] == []
            and ruleset["current_user_can_bypass"] == "never", "Unsafe main ruleset")
    rules = {r["type"]: r for r in api("rules/branches/main")
             if r["ruleset_id"] == 30819892}
    require("non_fast_forward" in rules, "Missing force-push block")
    policy = rules["required_status_checks"]["parameters"]
    required = {c["context"] for c in policy["required_status_checks"]
                if c["integration_id"] == ACTIONS}
    require(policy["strict_required_status_checks_policy"] is True and JOBS <= required,
            "Require all seven Actions checks and an up-to-date branch")


def identity(pr):
    # GitHub embeds abbreviated repository records in check and run responses.
    def revision(side):
        repo = side["repo"]["id"]
        require(type(repo) is int and repo > 0 and isinstance(side["ref"], str)
                and side["ref"] and re.fullmatch("[0-9a-f]{40}", side["sha"]),
                "Incomplete repository, ref or SHA")
        return repo, side["ref"], side["sha"]

    require(all(type(pr[k]) is int and pr[k] > 0 for k in ("number", "id")), "Invalid PR ID")
    return pr["number"], pr["id"], revision(pr["base"]), revision(pr["head"])


def association(record, pr):
    links = record.get("pull_requests")
    require(isinstance(links, list) and len(links) == 1 and identity(links[0]) == identity(pr),
            "Expected one matching PR, head and base on every check and workflow run")


def checks(pr):
    head = pr["head"]["sha"]
    # Associations may change. Also require the event recorded by each workflow.
    title = f"Tenon PR {pr['number']} main {pr['base']['sha']}"
    data = api(f"commits/{head}/check-runs?filter=latest&per_page=100")
    runs = data["check_runs"]
    require(data["total_count"] == len(runs) == len(JOBS)
            and {r["name"] for r in runs} == JOBS, "Missing, duplicate or unexpected checks")
    workflows = {}
    for r in runs:
        association(r, pr)
        require(r["app"]["id"] == ACTIONS and r["head_sha"] == head
                and r["status"] == "completed" and r["conclusion"] == "success",
                f"Not green on this head: {r['name']}")
        # Only the base's trust workflow decides whether signatures are needed.
        kind = "trust" if r["name"] == "trust" else "test"
        match = re.fullmatch(rf"https://github\.com/{REPO}/actions/runs/([0-9]+)/job/[0-9]+",
                             r["details_url"])
        require(match, "Unexpected Actions job URL")
        source = (match[1], r["check_suite"]["id"])
        require(workflows.setdefault(kind, source) == source, "Mixed workflow runs")
    for kind, (run_id, suite) in workflows.items():
        run = api(f"actions/runs/{run_id}")
        association(run, pr)
        event = "pull_request_target" if kind == "trust" else "pull_request"
        require(run["path"] == f".github/workflows/{kind}.yml" and run["event"] == event
                and run["display_title"] == title and run["head_branch"] == pr["head"]["ref"]
                and run["head_repository"]["full_name"] == REPO and run["head_sha"] == head
                and run["check_suite_id"] == suite and run["status"] == "completed"
                and run["conclusion"] == "success", f"Unverified {kind} workflow")


def pull(path, head):
    pr = api(path)
    require(path == f"pulls/{pr['number']}" and pr["head"]["repo"]["id"] == pr["base"]["repo"]["id"]
            and pr["state"] == "open" and pr["draft"] is False and pr["auto_merge"] is None
            and pr["user"]["login"] == REPO.split("/")[0]
            and pr["head"]["repo"]["full_name"] == pr["base"]["repo"]["full_name"] == REPO
            and pr["head"]["sha"] == head and pr["base"]["ref"] == "main"
            and pr["mergeable"] is True and pr["mergeable_state"] == "clean",
            "Expected a clean, open owner PR to main at the supplied head")
    return pr


def main(args):
    require(len(args) in (2, 3) and args[2:] in ([], ["--merge"])
            and re.fullmatch("[1-9][0-9]*", args[0]) and re.fullmatch("[0-9a-f]{40}", args[1]),
            "usage: verified-merge PR FULL_HEAD_SHA [--merge]")
    path, head = f"pulls/{args[0]}", args[1]
    pr = pull(path, head)
    expected = identity(pr)
    base = pr["base"]["sha"]
    require(api(f"compare/{base}...{head}?per_page=1")["status"] == "ahead",
            "Head must include main")
    files = api(f"{path}/files?per_page=100")
    require(0 < len(files) == pr["changed_files"], "Incomplete file list")
    for item in files:
        for name in (item["filename"], item.get("previous_filename", "")):
            require(not name.startswith((".github/", ".codex/"))
                    and name.split("/")[-1] not in ("tenon.trust", "verified-merge.py"),
                    "Policy and issuer changes need separate handling")
    checks(pr)
    protection()
    require(identity(pull(path, head)) == expected, "PR, head or base changed")
    if len(args) == 2:
        print(f"Verified {REPO} #{args[0]} at {head} against {base}. Dry run.")
        return
    result = api(f"{path}/merge", "--method", "PUT", "-f", f"sha={head}", "-f", "merge_method=merge")
    require(result["merged"] is True, "GitHub did not confirm the merge")
    print(f"Merged {head} as {result['sha']}")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (KeyError, ValueError, TypeError, subprocess.SubprocessError) as error:
        sys.exit(f"Cannot verify merge. Check GitHub before retrying. {error}")
