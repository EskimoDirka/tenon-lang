# Tenon development handoff

Updated 2026-12-30 UTC. Start with [AGENTS.md](AGENTS.md). PR #17 merged
D114 at `93ad17b`. D115 builds on that revision.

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

D113 screens repairs on the failing group first. D114 tries smaller solver
questions for loaded bytes. D115 tries four positions together after a bit
scan and uses its range before trying each possible value. A failed shortcut
falls back to the previous checks. The [paired results](evidence/speed/README.md#four-positions-per-question-after-a-bit-scan)
show a median of 3.48 s to reject the missing offset on one Ryzen, down from
6.61 s on D114. Run the opt-in regression with
`cargo test --locked --test broken_library missing_avx2_hit_offset -- --ignored`.

Next, measure more faulty loops from the AVX2 library. The original slow
inputs in D112 were not saved. Preserve each new input, compare reports
excluding stats, and track extra questions when grouped proofs fail.
`tests/vectors.rs` covers partial groups and the quantified fallback.

The proposer and independent reviewer enrolled in separate sessions under
the existing issuer. Only those sessions should use their own identities.
Check the actual proposal and approval in `programs/trusted.log` before merging.
Keep CI within the zero budget described in [AGENTS.md](AGENTS.md).
