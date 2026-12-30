# Working on Tenon

Start with [HANDOFF.md](HANDOFF.md), then check `git status -sb` and the latest commits.
Fetch before relying on a cached `origin/main`. Work on a topic branch and preserve local edits.

## Sources of truth

- [SPEC.md](SPEC.md) defines the language. [REFERENCE.md](REFERENCE.md) is the short guide printed by the tool.
- Read the relevant entries in [DECISIONS.md](DECISIONS.md). Append new decisions and mark replacements. Distinguish proven, tested, sourced and assumed claims.
- Update [GAPS.md](GAPS.md) in the same PR for gaps found or left open. Move fixed gaps to Closed with the test that demonstrates the fix.
- Keep reproducible measurements in `evidence/`. Update the handoff when the next task or a blocker changes. Keep personal paths, credentials and private conversations out of the public repo.

## Build and verify

Run from the repository root on x86-64 Linux. Use the pinned solvers in `tools/`.
Run `tools/get-z3.sh` and `tools/get-bitwuzla.sh` if missing. The Z3 installer needs Python with pip.
Build with `cargo build --release --locked`. Run focused tests first, then
`cargo test --locked --no-fail-fast` for compiler changes. See `.github/workflows/test.yml`
for script tests and dual-solver builds. A benchmark or a single-solver check alone cannot establish a dual-solver proof.

## Independent review applies to every agent

- Follow SPEC's signed log rules and D51, D93 and D108. Keep the existing issuer. Only Ron can authorize a local issuing session. Never read out, copy, upload, regenerate or commit private keys.
- For a first signature, use a single agent key outside the checkout with owner-only permissions. Follow `tenon key new`, issuer certification of the public value, then `tenon key accept` as described in SPEC. Never reuse another agent's identity or give a helper a second identity in the same session.
- Use `tools/check-commits.py` and `tools/check-trust.py` for the exact file rules. Keep trusted changes and Tenon programs or their logs in separate commits. Logs are append-only. Use Tenon's commands for proposals and approvals.
- A trusted change must include current main. Run `tools/check-trust.py print HEAD` on the committed change. The proposer signs that fingerprint and a separate certified reviewer reads the change and signs the same fingerprint. Recheck it after edits. Without a reviewer, leave the proposal pending.
- Before submitting, check the commit range with `tools/check-commits.py origin/main HEAD`. Run the trust check with the base revision's script and binary as in `.github/workflows/trust.yml`. Preserve the required `trust` and `commits` checks.

For a trusted change, run the following from the repository root with the release binary.
Each signer supplies their own certified key path and review reason. The reviewer independently
computes and compares the fingerprint with the proposal before approving.

```sh
fingerprint=$(tools/check-trust.py print HEAD) || exit 1
target/release/tenon trusted programs/trusted.log propose "$fingerprint" --id "$PROPOSER_KEY" --why "$CHANGE_REASON"
```

In the independent reviewer's checkout of the proposed revision, after review and tests,

```sh
fingerprint=$(tools/check-trust.py print HEAD) || exit 1
target/release/tenon trusted programs/trusted.log approve "$fingerprint" --id "$REVIEWER_KEY" --why "$REVIEW_REASON"
```

## CI budget

Keep GitHub Actions spending at $0. On this public repo, use the standard
`ubuntu-latest` runners. Keep profiling and raw temporary outputs local.
Avoid paid runners and billable storage. Recheck [GitHub's billing rules](https://docs.github.com/en/billing/concepts/product-billing/github-actions)
before changing runners, adding stored artifacts or caches, or making the repository private.
