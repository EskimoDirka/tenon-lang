# Routine Tenon merges

Use the normal review process in [AGENTS.md](AGENTS.md) first, including
local tests, checking the actual signed log, and the base revision's checks.
An eligible evidence-only change still needs seven successful jobs. Only
the base trust checker can determine that trusted-code signatures are unnecessary.

## GitHub administrator

In [main ruleset 30819892](https://github.com/EskimoDirka/tenon-lang/rules/30819892),
keep enforcement active on the default branch, block force pushes, leave the
bypass list empty and keep every existing required check. Require branches
to be up to date before merging. Require these exact checks from GitHub
Actions (app 15368), including the spaces and parentheses.

- `trust` and `commits`
- `test (0)`, `test (1)` and `test (2)`
- `scripts` and `programs`

Keep repository auto-merge disabled. No new token, paid runner, cache or
artifact is needed. GitHub's [strict checks](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/managing-rulesets/available-rules-for-rulesets#require-status-checks-to-pass-before-merging)
protect against main advancing. Its [merge endpoint](https://docs.github.com/en/rest/pulls/pulls#merge-a-pull-request)
rejects a different head SHA.

## Local administrator

After this change is reviewed, signed and merged, install only the audited
version from a clean, verified main checkout. The destination and every
parent must be controlled by root. Run the installed tool as the ordinary
GitHub user with an existing github.com login in the default gh configuration.

```sh
python3 -I tests/verified-merge.py
sudo install -o root -g root -m 0755 tools/verified-merge.py /usr/local/bin/tenon-verified-merge
cmp tools/verified-merge.py /usr/local/bin/tenon-verified-merge
```

For a trusted Tenon checkout only, put this single [Codex rule](https://developers.openai.com/codex/rules/)
in a local, untracked `.codex/rules/tenon-merge.rules` and restart Codex.
Do not approve a checkout script, interpreter, shell, gh or git prefix.
The policy applies only where this project configuration loads. It does
not grant a new GitHub role or override managed restrictions.

```python
prefix_rule(pattern=["/usr/local/bin/tenon-verified-merge"], decision="allow")
```

## Each merge

Supply the PR number and the full 40-character head from the reviewed
revision. The first command reads GitHub only. The second verifies everything
again and immediately requests a merge commit. No delayed merge is queued.

```sh
/usr/local/bin/tenon-verified-merge "$PR" "$REVIEWED_HEAD"
/usr/local/bin/tenon-verified-merge "$PR" "$REVIEWED_HEAD" --merge
```

Each check and both workflow runs must link uniquely to this PR and both
revisions. Both [workflow run names](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#run-name)
must record the triggering PR number, main and the current base SHA.
Missing or ambiguous [check associations](https://docs.github.com/en/rest/checks/runs#get-a-check-run)
stop the helper. A PR title or a previously green commit cannot substitute
for these records. Verify this first on an open PR created after rollout.

Only open, clean, non-draft owner PRs from this repository to main with at
most 100 changed files are eligible. Handle workflow, Codex configuration,
issuer and helper changes separately. If a check is pending or GitHub is
recomputing mergeability, wait and recheck the same head. After a timeout,
inspect the PR before retrying. Confirm the resulting merge commit and
the normal push checks. Never substitute a new head without reviewing it.

## Rollback

Remove only the local tenon-merge.rules file and restart Codex. Have the
local administrator uninstall the dedicated executable. Keep the strict
GitHub protections and return to individually authorized merges. Revert
tracked changes through a separately signed and reviewed PR if needed.
