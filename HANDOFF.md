# Tenon development handoff

Updated 2027-01-02 UTC. Start with [AGENTS.md](AGENTS.md). The newest
decisions: D162, trusted blocks that may use the ports of a device, and a first
driver, [programs/com1.tn](programs/com1.tn); D163 and D165, `sha256_sha` now
takes about as long as Rust's crate with the SHA instructions; D164, a long question without
an answer ends the work on a claim that a run has already shown to be false.
D166 and D167: the AVX2 cipher has its twenty rounds in
one piece and takes about as long as Rust's crate.
D168: linked lists and trees with numbers as links need nothing new in the
language (SPEC.md section 18, `programs/list.tn`). D169: ghost regions, so that
the ranks cost nothing. Its agent test passed (D170). D171: the lists
use one. D172: the checker compares sums of bits by algebra. Next: a CRC-32 that
takes eight bytes at a time, in a change of its own.
`programs/sha256.tn` and `programs/chacha20.tn` share their definitions
(`defs NAME`, D159).
[GAPS.md](GAPS.md) lists what is open.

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

D121 [compares grouped SMT input](evidence/speed/README.md#reusing-variables-in-grouped-prefix-proofs).
All 216 requests matched D120. Selection improved on all nine prefixes,
including setup. End-to-end results varied with load.

D124 [measures whole checks](evidence/speed/README.md#where-a-check-spends-its-time-d124).
D121 made none of them faster by an amount that shows. The solver takes
about 85% of the CPU time, a third of it reading text that mostly repeats.
Shorter text and solver state kept between questions were not adopted.
What helped most was not asking again about claims already shown false, and
comparing repairs with a small budget: refusals of 32 to 170 s now take
2 to 66 s. Compare two builds with `evidence/speed/refusals.py`.

D125 tried one solver process for many questions of `tenon serve` and left
it out: 149 instead of 146 of 180 ordinary edits under 1 s is too little for
new trusted code. D126 then looked at the ordinary edits that take longer.
Two thirds have their verdict within 1 s and spend the rest on repairs, and
looking for fewer repairs loses some. The work on 1 s per edit ends here.

D128 adds the first component of many blocks, `programs/http.tn`: request
line and headers of HTTP/1.1, called from C, about as fast as `httparse`.
[What got in the way](evidence/http/README.md#what-got-in-the-way) lists its
gaps. D127, D130 and D132 mended three of them. D131 and D134 add the body:
length, chunks, and the rule that decides between them. D139 joins the last
of these with the headers: `http_headers` reads all of them in one call, checks
`Host`, and says how long the body is. Its contract needs the induction of
D138. It is also the slowest block to check: D141 and D142 took that from
about 80 s to 25 s, and no single cause is left.

D146 adds the first cipher, `programs/chacha20.tn`, whose contract states the
rounds of RFC 8439 (D143, D144). It is as fast as Rust's `chacha20` crate up to
64 bytes and about 3 times slower on long messages, because it
works on one block at a time; D153 adds a version for AVX2. [Figures and gaps](evidence/chacha20/README.md).

D150 adds Poly1305 and the two combined to the same file: `chacha20_poly1305_seal`
and `chacha20_poly1305_open`. They take less time than the plain Rust crates and up
to 2.5 times that of the AVX2 ones. [Figures and use from C](evidence/chacha20poly1305/README.md).

The proposer and independent reviewer enrolled in separate sessions under
the existing issuer. Only those sessions should use their own identities.
Check the actual proposal and approval in `programs/trusted.log` before merging.
Keep CI within the zero budget described in [AGENTS.md](AGENTS.md).

## Routine merge rollout (D122)

Keep D121 independent. Reconcile with current main before signing D122.
The merge helper is itself a trusted change. It needs a certified proposal,
independent approval and ordinary review before installation. Follow
[MERGING.md](MERGING.md). Never use this helper to merge its own rollout.
