# Tenon development handoff

Updated 2026-12-30 UTC. Start with [AGENTS.md](AGENTS.md). PR #22 merged
D119 at `9ad696c`. D120 records measurements on that revision.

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

D116 tries longer buffers after a failed AVX2 store. The [five new faults](evidence/speed/README.md#longer-buffers-for-faulty-stores)
include a duplicated store and a wrong register, now rejected in 1.48 and
3.41 seconds with concrete invariant failures. Run the opt-in test
`cargo test --locked --test broken_library wide_store_counterexamples -- --ignored`.

D117 adds eight comparison cases to isolate each vector in a 128-byte step.
The [wrong-mask median](evidence/speed/README.md#isolating-avx2-comparison-errors)
fell from 13.83 to 1.95 seconds. Run
`cargo test --locked --test broken_library missing_avx2_comparison_operand -- --ignored`
to check all four omissions.

D118 tries single matches at vector boundaries before random draws.
The [paired checks](evidence/speed/README.md#single-matches-at-avx2-search-boundaries)
show median rejection times of 1.95 s for `skip-byte` and 1.50 s for
`wrong-load`. Run
`cargo test --locked --test broken_library avx2_search_boundary_faults -- --ignored`
to reproduce the concrete failures.

D119 [profiles the bit scan proofs](evidence/speed/README.md#bit-scan-retries-on-avx2-searches).
Keep the groups of four. All succeeded on the three controls. Groups of
eight triggered individual checks and slowed all three cases.

D120 [times individual groups](evidence/speed/README.md#timing-four-positions-after-a-bit-scan).
Z3 dominates within and after the mask. Before the mask, matching loads
to bit facts took about 13 ms per group for the comparison, twice the wait.

Next, test computing the variables mentioned by each vector bit fact once
per prefix proof. Reuse them across groups in `prove_lanes`, preserving
fact order. Compare the actual SMT input per group against D120 as well
as selection and end-to-end times on both searches and the missing offset.
Include the 32-byte path to check whether setup costs outweigh savings.

The proposer and independent reviewer enrolled in separate sessions under
the existing issuer. Only those sessions should use their own identities.
Check the actual proposal and approval in `programs/trusted.log` before merging.
Keep CI within the zero budget described in [AGENTS.md](AGENTS.md).
