# Tenon development handoff

Updated 2026-12-30 UTC. Start with [AGENTS.md](AGENTS.md). The latest compiler and
library changes covered here are on main at `59e120b` (PR #14).

## Where development stands

- D109 records agent trials and the checker's improved handling of range claims.
- D110–D111 cover seven AVX2 instructions and agent tests on fixed-size tasks.
- D112 adds optional AVX2 copy, fill, search and comparison. Callers choose the
  library and must meet its CPU requirement. Keep the portable routines available.
- The Ryzen 5 7600X passed all 16 tests in `cargo test --locked --test avx2`.
  `target/release/tenon build programs/bytes_avx2.tn target/bytes_avx2`
  verified all four routines at L2 with Z3 and Bitwuzla.
- [AMD benchmark results](evidence/speed/README.md#avx2-on-amd-2026-12-30-utc) now cover
  all four D112 routines. Long searches improved but still trail `memchr`.
  For further speed work, test fill around the 1536-byte cutoff on both CPUs.

## Review status

The transition uses the existing issuer and approval logs. Documentation and
performance evidence need no new signing identity. Before proposing trusted code
or signing program changes, arrange certification with Ron and an independent
reviewer. No Codex certificate was issued as part of this handoff.

## Suggested next work

Profile failed proofs before changing the checker. D112 reports eight planted
mistakes that took 32–233 seconds to reject. Start with the fast regression
cases in `tests/broken_library.rs`, then recover or recreate a slow case and
record the exact input, solver versions, time and diagnostic. Keep rejection
and the quality of the counterexample as regression criteria. See [GAPS.md](GAPS.md)
for other priorities and the conditions for extending the AVX2 library.
