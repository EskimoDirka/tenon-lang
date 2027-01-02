# Ghost regions, 2027-01-02

What D169 adds: arrays that only the proof sees. SPEC.md section 19 has the rules, `tests/programs/ghost_list.tn` the list of `programs/list.tn` with its ranks as a ghost.

- **Proven** (L2, Z3 and Bitwuzla): the four list blocks, in about 7 s with Z3 alone and 9 s with both, and the four small ones in `tests/programs/ghosts.tn`.
- **Tested:** `tests/ghost.rs` (accepted, refused, the same bytes without the `ghost` lines, used from C), `tests/walk.rs` (real runs on made-up lists against what the checker assumes), and 300,000 random steps against the same list in Rust.
- **Planted bugs:** `python3 evidence/ghosts/sabotage.py` breaks the checker on purpose. All 22 were noticed on 2027-01-02, four of them only after a test was added or the bug planted in a better place. One, a call that leaves ghosts as they were, comes from the review.
- **Not done:** no fresh agent has used a ghost. That needs a test with a token limit, and the change is not merged before.

## Speed

One Intel Xeon at 2.1 GHz, best of 15 rounds, nanoseconds. "Rust" is safe Rust with the same arrays. The benchmark is `bench/list` with the `rank` arguments taken out.

| What | Ranks in memory | Ranks as a ghost | Rust | Ghost / Rust |
|---|---|---|---|---|
| search 10 nodes | 5.8 | 5.5 | 6.6 | 0.84 |
| search 1000 | 1466 | 1547 | 1550 | 1.00 |
| search 100,000, places at random | 864473 | 1029921 | 933237 | 1.10 |
| add at the front, any length | 1.2 | 1.2, 1.5 | 0.9 | 1.33 to 1.66 |
| insert in the middle and remove, 10 nodes | 10.9 | 3.0 | 3.0 | 1.00 |
| the same, 1000 | 341 | 3.1 | 3.1 | 1.00 |
| the same, 100,000 | 37786 | 5.9 | 3.0 | 1.94 |

Each column is one run, so read small differences as noise. The last line varied before too: the code stripped by hand took 2.4 to 4.4 ns.
