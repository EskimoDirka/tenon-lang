# Speed of Tenon, 2026-12-29

One Intel Xeon 2.1 GHz cloud machine, 4 cores, Rust 1.100.1. All numbers are **tested** on that machine only, unless marked otherwise. Decisions drawn from them: D60 to D66.

## Running speed against Rust

`python3 bench/speed/run.py`, full output in `results.txt`. Time of one call divided by the time of ordinary Rust; below 1 Tenon is faster. Rust is what an agent would normally write (`copy_from_slice`, `iter().position`, `fill`, `reverse`, `copy_within`), with full optimization, built for CPUs with AVX2. Every version must give the same answer before it is timed.

| Routine | 100 bytes | 16 KB | Note |
|---|---|---|---|
| `add192` | 0.99 for its 24 bytes | | 1.22 against the build for any CPU: about equal |
| `find_byte`, a byte per pass | 1.00 | 1.00 | the same loop as Rust's |
| `find_byte_words`, 8 bytes per pass | 0.32 | **0.25** | proven, no vectors |
| `find_crlf` | 2.21 | 1.99 | not tuned |
| `reverse` | 3.49 | 30 | Rust uses vectors; 3.6 against the build for any CPU |
| `insert_byte` | 3.81 | 49 | Rust calls the C library's `memmove` |
| `copy`, a byte per pass | 9.58 | 42 | Rust calls the C library's `memcpy` |
| `copy_words`, 8 bytes per pass | 2.17 | 5.4 | proven |
| `copy_words2`, 16 bytes per pass | 1.80 | 3.1 | proven |
| `copy_words4`, 32 bytes per pass | 1.83 | 2.8 | proven only by the prototype below |

Rust's best library for finding a byte (`memchr`, which uses AVX2) takes 0.19 and 0.03 of ordinary Rust's time. So Tenon beats the ordinary Rust loop, and loses to the library by about 9 times at 16 KB.

**Sketches of vector code**, written by hand in `bench/speed/src/main.rs`. They are not Tenon and not proven. They show what vectors could give:

| Sketch | 100 bytes | 16 KB |
|---|---|---|
| copy, 16-byte registers (SSE2) | 1.73 | 2.7 |
| copy, 32-byte registers (AVX2) | 1.63 | **1.07** |
| find a byte, 16-byte registers | 0.20 | 0.10 |
| find a byte, 32-byte registers | 0.14 | 0.05 |

## Can the checker prove wide copies?

Vectors move 16 or 32 bytes in one step, so this must work first. On `main`, a copy of 24 or 32 bytes per pass is refused: the solver runs out of its budget. The 32-byte copy uses only instructions that Tenon has.

`wide-copy.patch` is a prototype (82 lines, not reviewed, not merged). It proves a `forall` about bytes that were just written in two parts: each written byte alone, then everything else. With it:

| Bytes per pass | `main` | Prototype |
|---|---|---|
| 8 | L2, 2.1 s | L2, 1.2 s |
| 16 | L2, 4.0 s | L2, 2.2 s |
| 24 | refused, 5.3 s | L2, 2.6 s |
| 32 | refused, 4.7 s | L2, 3.6 s |

Tenon's own tests pass with it. Three wrong 32-byte copies (one byte too far, a wrong register, a wrong place) were refused.

## Time to check an edit

`python3 evidence/speed/scale.py`: one small block in a file of similar blocks.

| Lines in the file | Check of one block | Edit |
|---|---|---|
| 24 | 0.27 s | 0.27 s |
| 25,000 | 0.39 s | 0.37 s |
| 250,000 | 1.95 s | 1.47 s |
| 1,000,000 | 18.6 s | 10.6 s |

Growth in the last step comes mostly from reading the file (9.4 s): the parser compares every block's name with all earlier ones (`src/syntax.rs`, "duplicate" check).

**Harder blocks miss the 1 second target whatever the file size:** `delete_range` 14 s, `hex_decode` 12 s, `insert_sorted` 4.4 s, `reverse` 3.3 s, `copy_line` 2.8 s, `insert_byte` 1.4 s, `quic_varint` 0.6 s. Nearly all of it is the solver, which answers a block's questions one after another.

Most of those questions do not change in an edit (`reuse.py`):

| Edit | Questions | Solver time | Not asked before | Their time | Longest one |
|---|---|---|---|---|---|
| `delete_range`, break the fill | 111 | 15.6 s | 16 | 1.7 s | 1.0 s |
| `delete_range`, break the move | 114 | 14.0 s | 44 | 5.3 s | 1.8 s |
| `delete_range`, reword one `inv` | 121 | 16.4 s | 64 | 7.3 s | 1.1 s |
| `copy_line`, break the fill | 237 | 2.5 s | 81 | 0.8 s | 0.06 s |

Two checks ran at a time, so single times are a little high.

## Not measured

- Blood's own speed. Its claims in D61 are **sourced**. We read its source, but its compiler was not run: the session's safety check blocked that.
- Other CPUs, AMD in particular, and data that is not in the cache.
