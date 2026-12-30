# Tenon development handoff

Updated 2026-12-30 UTC. Start with [AGENTS.md](AGENTS.md). D114 builds on the
repair optimization and test scheduling change in PR #16 (`3d521ac`).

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

## Verification speed

D113 screens candidate repairs on the failing group of inputs first. D114
tries smaller solver questions for each loaded byte and falls back to all
facts when needed. See [paired results](evidence/speed/README.md#fewer-facts-for-vector-reads)
and the reproduction above them. On one Ryzen the missing-offset case went
from 16.88 to 6.57 seconds with D114. Check the opt-in regression with
`cargo test --locked --test broken_library missing_avx2_hit_offset -- --ignored`.

Next, measure the cost of fallback on programs that need quantified facts.
Use `tests/vectors.rs`'s `vector_lane_needs_a_quantified_fact` as a starting
point. Compare complete reports excluding stats and recheck with both solvers.
The other slow inputs in D112 were not saved.

The proposer and independent reviewer enrolled in separate sessions under
the existing issuer. Only those sessions should use their own identities.
Check the actual proposal and approval in `programs/trusted.log` before merging.
Keep CI within the zero budget described in [AGENTS.md](AGENTS.md).
