# Tenon development handoff

Updated 2026-12-30 UTC. Start with [AGENTS.md](AGENTS.md). The baseline compiler and
library for D113 are on main at `af5096a` (PR #15).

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

PR #15 merged at `af5096a`. D113 starts with a reproducible missing offset in
`find_byte_avx2`. [Measurements and commands](evidence/speed/README.md#rejecting-a-wrong-avx2-search)
show a shorter repair search. The original verdict still takes about 15 seconds.
Profile the longest solver questions next and compare complete reports against
the baseline. Keep checking that good repairs remain available.

The proposer and independent reviewer enrolled in separate sessions under
the existing issuer. Only those sessions should use their own identities.
Check the actual proposal and approval in `programs/trusted.log` before merging.
Keep CI within the zero budget described in [AGENTS.md](AGENTS.md).
