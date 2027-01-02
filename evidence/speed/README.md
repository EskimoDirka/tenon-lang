# Speed of Tenon, 2026-12-29

One Intel Xeon 2.1 GHz cloud machine, 4 cores, Rust 1.100.1. All numbers are **tested** on that machine only, unless marked otherwise. Decisions drawn from them: D60 to D70.

## Running speed against Rust

`python3 bench/speed/run.py`, full output in `results.txt`. Time of one call divided by the time of ordinary Rust; below 1 Tenon is faster. Rust is what an agent would normally write (`copy_from_slice`, `iter().position`, `fill`, `reverse`, `copy_within`), with full optimization, built for CPUs with AVX2. Every version must give the same answer before it is timed.

| Routine | 100 bytes | 16 KB | Note |
|---|---|---|---|
| `add192` | 0.99 for its 24 bytes | | 1.22 against the build for any CPU: about equal |
| `find_byte`, a byte per pass | 1.00 | 1.00 | the same loop as Rust's |
| `find_byte_words`, 8 bytes per pass | 0.32 | **0.25** | proven, no vectors |
| `find_crlf` | 2.21 | 1.99 | not tuned; the library has a fast one since D82 |
| `reverse` | 3.49 | 30 | Rust uses vectors; 3.6 against the build for any CPU. The library has a faster one since D100 |
| `insert_byte` | 3.81 | 49 | Rust calls the C library's `memmove`. The library has a faster one since D100 |
| `copy`, a byte per pass | 9.58 | 42 | Rust calls the C library's `memcpy` |
| `copy_words`, 8 bytes per pass | 2.17 | 5.4 | proven |
| `copy_words2`, 16 bytes per pass | 1.80 | 3.1 | proven |
| `copy_words4`, 32 bytes per pass | 1.83 | 2.8 | proven since D67 |

Rust's best library for finding a byte (`memchr`, which uses AVX2) takes 0.19 and 0.03 of ordinary Rust's time. So Tenon beats the ordinary Rust loop, and loses to the library by about 9 times at 16 KB.

**Sketches of vector code**, written by hand in `bench/speed/src/main.rs`. They are not Tenon and not proven. They show what vectors could give:

| Sketch | 100 bytes | 16 KB |
|---|---|---|
| copy, 16-byte registers (SSE2) | 1.73 | 2.7 |
| copy, 32-byte registers (AVX2) | 1.63 | **1.07** |
| find a byte, 16-byte registers | 0.20 | 0.10 |
| find a byte, 32-byte registers | 0.14 | 0.05 |

## The library, and the CPU's own block copy

`programs/bytes.tn` (D69), proven. Time divided by the time of ordinary Rust, from `results.txt` and runs with `SKEW` set to 1 and 16 (buffers that start that many bytes after a multiple of 64), each with Rust built for any CPU and for AVX2:

| Routine | 8 to 32 bytes | 100 bytes | 1000 bytes | 16 KB |
|---|---|---|---|---|
| `find_byte`, with vectors (D78) | 0.23 to 0.64 | 0.13 | 0.08 | 0.08 |
| the same against `memchr` | 0.33 to 0.75 | 0.85 to 0.95 | 2.1 to 2.3 | 3.0 to 3.1 |
| the same before D78, against a Rust loop | 0.34 to 0.57 | 0.26 to 0.28 | 0.24 | 0.25 |
| `find_difference`, with vectors (D78), against a Rust loop | 0.13 to 0.55 | 0.07 to 0.13 | 0.04 to 0.09 | 0.04 to 0.08 |
| the same against Rust's `==` | 0.80 to 0.92 | 0.97 to 1.1 | 1.9 to 2.2 | 2.5 |
| the same before D78, against `==` | 0.90 to 1.1 | 1.4 | 2.8 to 3.1 | 3.8 to 3.9 |
| `find_crlf`, with vectors (D82), against a Rust loop | 0.97 to 1.1 at 8, 0.25 to 0.28 at 32 | 0.17 to 0.18 | 0.13 | 0.13 |
| the same against `memmem` of the `memchr` library | 0.79 to 0.88 at 8, 0.14 to 0.15 at 32 | 0.24 to 0.49 | 1.0 to 1.4 | 1.6 to 1.9 |
| `copy_bytes`, with vectors (D84) | 0.60 to 0.83 | 1.0 to 1.3 | 1.8 to 2.5 | 0.98 to 1.0 |
| the same before D84 | 0.70 to 1.0 | 1.5 to 1.9 | 1.9 to 2.4 | 0.87 to 1.0 |
| the same without `rep` | 0.75 to 1.0 | 1.5 to 1.7 | 2.8 to 3.4 | 3.4 to 5.5 |
| `fill_bytes`, with vectors (D84) | 0.73 to 0.83 | 0.88 to 1.3 | 1.0 to 2.3 | 0.87 to 0.99 |
| the same before D84 | 0.72 to 1.0 | 1.0 to 1.5 | 1.6 to 2.4 | 0.87 to 1.0 |
| the same without `rep` | 0.72 to 1.0 | 1.1 to 1.5 | 2.0 to 3.0 | 3.5 to 5.4 |
| `insert_byte` (D100), shifting all bytes | 1.0 to 1.2 | 0.89 to 1.0 | 1.5 to 1.6 | 1.7 to 3.3 |
| `reverse_bytes` (D100), Rust built for any CPU | 1.3 to 1.4 at 8, 0.61 to 0.65 at 32 | 0.76 to 0.84 | 0.51 to 0.52 | 0.49 to 0.52 |
| the same, Rust built for AVX2 | 1.1 at 8, 0.91 at 32 | 1.0 | 2.3 to 2.5 | 2.5 to 4.1 |
| sketch of `rep movsb`, a copy | 1.0 to 1.2 | 1.1 to 1.3 | 2.3 to 2.5 | 0.97 to 1.0 |
| sketch of `rep stosb`, a fill | 0.88 to 1.1 | 0.83 to 1.1 | 1.6 to 2.1 | 0.99 |
| sketch of the AVX2 copy | 0.58 to 1.3 | 1.6 to 2.3 | 1.3 to 1.9 | 1.1 to 3.1 |

Between these lengths, before and after D84 in one session (`SIZES=64,100,200,500,700,1000`), time divided by Rust's:

| Bytes | Copy before | Copy now | Fill before | Fill now |
|---|---|---|---|---|
| 64 | 1.2 to 1.3 | 0.75 to 0.92 | 1.0 to 1.3 | 0.73 to 0.96 |
| 100 | 1.4 to 2.0 | 1.0 to 1.3 | 1.1 to 1.3 | 0.88 to 1.3 |
| 200 | 1.9 to 2.7 | 1.3 to 1.5 | 1.1 to 1.8 | 0.98 to 1.5 |
| 500 | 2.1 to 3.0 | 1.7 to 1.9 | 1.4 to 2.8 | 1.1 to 1.6 |
| 700 | 2.5 to 2.8 | 1.4 to 2.0 | 1.8 to 2.6 | 1.1 to 1.8 |
| 1000 | 2.3 to 2.7 | 1.8 to 2.5 | 1.3 to 2.2 | 1.0 to 2.2 |

From 1024 bytes on, before D84 from 512 on, `copy_bytes` and `fill_bytes` use `rep movsb` and `rep stosb` (D73). Nanoseconds per call, the range over three alignments and two Rust builds:

| Bytes | Copy, loop | Copy, `rep` | Fill, loop | Fill, `rep` |
|---|---|---|---|---|
| 200 | 8.9 to 11 | 11 to 14 | 6.5 to 17 | 12 to 13 |
| 512 | 15 to 22 | 16 to 20 | 13 to 23 | 16 to 20 |
| 1000 | 24 to 41 | 20 to 23 | 24 to 34 | 18 to 21 |
| 4096 | 90 to 146 | 35 to 39 | 80 to 138 | 33 to 36 |

`==` only answers yes or no, `find_difference` says where. **Correction:** the AVX2 copy above (1.07) was timed with buffers that happened to be well aligned. With others it takes 3 times as long as Rust. So `rep movsb` comes first (D70).

With 32-byte registers (`programs/bytes_avx2.tn`, D112), measured beside the versions above on 2026-12-30, with `SKEW` 0, 1 and 16 and both Rust builds. Rows are in `results-avx2-library.txt`:

| Routine | 8 | 32 | 100 | 200 | 500 | 1000 | 2000 | 16 KB |
|---|---|---|---|---|---|---|---|---|
| `find_byte_avx2` against `memchr` | 0.42 to 0.50 | 0.47 to 0.53 | 0.71 to 0.72 | 0.59 to 0.66 | 0.65 to 0.72 | 0.67 to 0.75 | 0.83 to 0.97 | 0.93 to 1.2 |
| `find_byte` | 0.42 to 0.54 | 0.53 to 0.70 | 0.73 to 0.77 | 1.0 to 1.1 | 1.4 to 1.6 | 1.8 to 2.0 | 2.4 to 2.6 | 3.3 to 3.6 |
| `find_difference_avx2` against `==` | 0.90 to 1.0 | 0.90 | 0.97 to 1.0 | 0.95 to 1.0 | 0.97 to 1.2 | 0.97 to 1.3 | 1.0 to 1.4 | 1.0 to 1.5 |
| `find_difference` | 0.83 to 0.90 | 1.1 to 1.2 | 1.2 to 1.3 | 1.3 to 1.6 | 1.6 to 1.8 | 2.0 to 2.2 | 2.5 to 2.6 | 3.0 to 3.3 |
| `copy_bytes_avx2` against Rust | 0.81 to 0.84 | 0.90 | 0.97 to 1.1 | 0.93 to 1.0 | 1.0 to 1.3 | 1.0 to 1.4 | 1.4 to 1.5 | 0.96 to 1.0 |
| `copy_bytes` | 0.81 to 0.84 | 0.80 to 0.81 | 1.0 to 1.2 | 1.1 to 1.2 | 1.7 to 1.8 | 1.9 to 2.4 | 1.4 to 1.5 | 0.97 to 1.0 |
| `fill_bytes_avx2` against Rust | 0.75 to 0.82 | 0.82 to 0.90 | 0.85 to 0.99 | 0.92 to 0.95 | 0.95 to 1.3 | 1.1 to 1.8 | 1.5 to 1.6 | 0.99 to 1.0 |
| `fill_bytes` | 0.75 to 0.82 | 0.82 to 0.91 | 0.78 to 1.0 | 0.91 to 1.2 | 1.2 to 1.7 | 1.5 to 2.3 | 1.5 to 1.6 | 0.99 to 1.0 |

## On an AMD processor

The same library (commit 2963fc1) on a Ryzen 5 7600X, a desktop PC: **tested** with the same program, lengths 8 to 16384, three alignments and two Rust builds. The times are the lowest of three runs, because the PC was in use: the runs differed by 0.7 % at the median and by up to 24 % for 95 of 100 measurements. `results-amd.txt` has the times behind this table.

| Library routine against | 8 | 32 | 100 | 1000 | 16 KB |
|---|---|---|---|---|---|
| copy: Rust | 0.65 to 0.87 | 0.63 to 0.75 | 1.3 to 1.8 | 1.3 to 1.6 | 0.97 to 1.0 |
| fill: Rust | 0.59 to 0.61 | 0.59 to 0.67 | 0.81 to 1.1 | 1.8 to 2.2 | 0.99 to 1.1 |
| `find_byte`: a Rust loop | 0.62 to 0.65 | 0.26 to 0.27 | 0.16 | 0.10 | 0.11 |
| `find_byte`: `memchr` | 0.31 to 0.44 | 0.50 to 0.59 | 0.73 to 0.82 | 2.3 to 2.8 | 5.7 to 5.9 |
| `find_difference`: a Rust loop | 0.38 to 0.59 | 0.28 to 0.36 | 0.08 to 0.17 | 0.07 to 0.13 | 0.06 to 0.12 |
| `find_difference`: `==` | 0.59 to 0.72 | 0.91 to 1.3 | 0.85 to 0.94 | 2.0 to 2.5 | 3.4 to 3.7 |
| `find_crlf`: a Rust loop | 1.0 to 1.1 | 0.28 to 0.33 | 0.21 to 0.30 | 0.19 to 0.20 | 0.17 to 0.18 |
| `find_crlf`: `memmem` | 0.62 to 0.78 | 0.17 to 0.21 | 0.32 to 0.69 | 1.5 to 2.1 | 2.5 to 2.7 |

- **As on Intel:** equal or faster up to 32 bytes with one exception (`find_difference` against `==` at 32), and copies and fills equal at 16 KB.
- **Worse than on Intel:** long searches, 5.7 to 5.9 times the time of `memchr` instead of 3.0 to 3.1, because `memchr` gains more from its 32-byte registers here. Copies of 100 bytes, 1.3 to 1.8 instead of 1.0 to 1.3.
- **Better:** copies of 1000 bytes, 1.3 to 1.6 instead of 1.8 to 2.5.
- **The limit of 1024 bytes for `rep`** (D84) fits here too: at 700 bytes the loop takes 0.81 to 0.98 of the time of `rep`, at 1000 bytes 1.0 to 1.2.

## AVX2 on AMD, 2026-12-30 UTC

**Tested** on a Ryzen 5 7600X at commit `59e120b`, Linux 7.3.10, glibc 2.44,
Rust 1.100.1. The portable and AVX2 libraries ran side by side. The search
misses and the buffers compare equal, so both read the full input. Rust's
`==` returns equality while Tenon also locates a difference.

[Timings in ns per call](results-amd-avx2.txt) include three runs per configuration.
Take each version's lowest time across the three runs, then divide Tenon's time
by the named Rust baseline for the same size, alignment and Rust build.
The ranges span all six combinations of offset and build. Below 1 favors Tenon.
Across 576 sets of three times, the spread (maximum / minimum minus one) was
2.3% at the median and 23.6% at the 95th percentile. Treat small differences cautiously.

| Routine / baseline | 8 | 32 | 100 | 200 | 500 | 1000 | 2000 | 16 KiB |
|---|---|---|---|---|---|---|---|---|
| copy / Rust (portable) | 0.72–0.87 | 0.56–0.66 | 0.71–1.78 | 0.74–1.70 | 0.80–1.35 | 1.34–1.51 | 1.20–1.26 | 0.98–1.05 |
| copy / Rust (AVX2) | 0.71–0.72 | 0.51–0.68 | 0.69–0.97 | 0.55–1.06 | 0.59–0.95 | 0.79–1.02 | 1.20–1.26 | 0.98–1.03 |
| fill / Rust (portable) | 0.53–0.56 | 0.53–0.57 | 0.98–1.13 | 1.06–1.50 | 1.29–1.39 | 1.84–2.22 | 1.42–1.58 | 0.99–1.06 |
| fill / Rust (AVX2) | 0.53–0.56 | 0.53–0.57 | 0.79–0.95 | 0.81–1.02 | 0.84–1.06 | 1.02–1.14 | 1.42–1.58 | 0.99–1.06 |
| find_byte / memchr (portable) | 0.41–0.50 | 0.69–0.84 | 0.83–1.11 | 1.25–1.29 | 1.84–2.05 | 2.43–2.57 | 3.28–3.63 | 5.67–5.89 |
| find_byte / memchr (AVX2) | 0.42–0.49 | 0.50–0.51 | 0.73–0.95 | 0.63–1.10 | 0.59–1.05 | 0.72–1.28 | 0.87–1.37 | 1.33–1.76 |
| find_difference / == (portable) | 0.62–0.67 | 1.04–1.22 | 0.98–1.13 | 1.12–1.43 | 1.40–2.33 | 2.38–2.89 | 2.79–3.29 | 3.52–3.75 |
| find_difference / == (AVX2) | 0.63–0.67 | 0.62–0.64 | 0.56–1.29 | 0.76–1.39 | 1.03–1.36 | 1.06–1.54 | 1.03–1.48 | 1.00–1.58 |

At 16 KiB the portable search took 319.5–321 ns. AVX2 took 73–74.5 ns
at offset 0 and 93–96 ns at offsets 1 and 16. Across paired configurations
the speedup was 3.33–4.38× for search and 2.26–3.73× for comparison.
At 1000 bytes the speedup was 1.38–1.79× for copy and 1.80–1.99× for fill.
At 2000 bytes both versions use `rep` and fill still takes 1.42–1.58 times Rust's time.
These results cover cached data on one AMD machine.

To repeat on a CPU with AVX2 and x86-64-v3 support, run from the repository root
with the pinned solvers installed. The harness checks answers before timing and
builds Rust for both x86-64 and x86-64-v3. Keep the named Rust baseline,
`tenon library` and `tenon library avx2` from each output. Use the ns column,
since the harness's last column compares against the plain Rust loop.

```sh
cargo build --release --locked
for trial in 1 2 3; do
  for skew in 0 1 16; do
    ONLY=copy,fill_bytes,find_byte,difference SIZES=8,32,100,200,500,1000,2000,16384 SKEW=$skew \
      python3 bench/speed/run.py > "target/amd-$trial-$skew.txt" || exit 1
  done
done
```

## Can the checker prove wide copies?

Vectors move 16 or 32 bytes in one step, so this must work first. Before D67, a copy of 24 or 32 bytes per pass was refused: the solver runs out of its budget. The 32-byte copy uses only instructions that Tenon has.

A prototype could prove it, and D67 built it into the checker. It proves a `forall` about bytes that were just written in two parts: each written byte alone, then everything else. With it:

| Bytes per pass | `main` before milestone 5 | Prototype |
|---|---|---|
| 8 | L2, 2.1 s | L2, 1.2 s |
| 16 | L2, 4.0 s | L2, 2.2 s |
| 24 | refused, 5.3 s | L2, 2.6 s |
| 32 | refused, 4.7 s | L2, 3.6 s |

On top of milestone 5's parallel questions (D52), the finished version takes 0.6 s for 8 bytes, 1.2 s for 16 and 1.2 s for 32. Without it, that checker takes 0.9 s and 1.9 s and refuses 32. `sabotage.py` plants bugs in it.

## Does `rep` make everyday Tenon harder to write?

32 agent runs, one per task, model and version (D72; rows in `rep-agents.jsonl`, where `tenon-rep` is the new version). `python3 bench/ratio.py tenon-rep tenon evidence/speed/rep-agents.jsonl`:

| Model | Right, old / new | At the first attempt, old / new | Tokens, new / old |
|---|---|---|---|
| `claude-opus-5-6` | 8 of 8 / 8 of 8 | 8 / 8 | 1.01 (0.998 to 1.02) |
| `claude-haiku-5-5` | 8 of 8 / 8 of 8 | 8 / 4 | 1.07 (0.96 to 1.20) |

No task asks for a copy, and no run used `rep`. In the full comparison haiku got 12 of 24 at the first attempt on these tasks. The command record of `parse_u16` with opus and the new version also holds one test call of ours, made before the runs.

## Do vectors make everyday Tenon harder to write?

62 agent runs, two per task, model and version (D76; rows in `vector-agents.jsonl`, where `tenon-vec` is the new version). `python3 bench/ratio.py tenon-vec tenon evidence/speed/vector-agents.jsonl`:

| Model | Right, old / new | At the first attempt, old / new | Tokens, new / old |
|---|---|---|---|
| `claude-opus-5-6` | 16 of 16 / 16 of 16 | 14 / 15 | 0.99 (0.97 to 1.01) |
| `claude-haiku-5-5` | 14 of 15 / 15 of 15 | 11 / 12 | 0.92 (0.70 to 1.20) |

No task asks for a vector. The second haiku runs of `find_header_end` were left out to stay below the token limit.

## Can agents write code with 32-byte registers?

36 agent runs, two per task, model and version (D111; rows in `avx2-agents.jsonl`, where `tenon-avx2` is the new version). `python3 bench/ratio.py tenon-avx2 tenon evidence/speed/avx2-agents.jsonl`:

| Model | 16-byte tasks right, old / new | At the first attempt, old / new | Tokens, new / old | 32-byte tasks right | At the first attempt |
|---|---|---|---|---|---|
| `claude-opus-5-6` | 6 of 6 / 6 of 6 | 6 / 6 | 1.01 (0.98 to 1.03) | 6 of 6 | 6 |
| `claude-haiku-5-5` | 6 of 6 / 6 of 6 | 5 / 4 | 1.01 (0.68 to 1.51) | 6 of 6 | 6 |

Tasks without vectors were not run again: agents see the same text byte for byte, and both versions gave the same reports on all older programs.

## Can agents write code with the 32-bit instructions, and do `def` parameters help?

60 agent runs, two per task, model and version (D152; rows in `words-agents.jsonl`, where `tenon` is the version before D151, `tenon-words` the one after it, and `tenon-plain` the one after it without parameters of `def`). `python3 bench/ratio.py tenon-words tenon evidence/speed/words-agents.jsonl`, and the same with `tenon-plain`. All 60 programs are right.

| Model | Tasks | Right at the first attempt, without / with | Tokens, with / without |
|---|---|---|---|
| `claude-opus-5-6` | 32-byte registers, before and after D151 | 5 / 5 of 6 | 1.14 (0.87 to 1.49) |
| `claude-haiku-5-5` | 32-byte registers, before and after D151 | 3 / 3 of 6 | 0.96 (0.64 to 1.42) |
| `claude-opus-5-6` | the new instructions | 4 of 6 | |
| `claude-haiku-5-5` | the new instructions | 5 of 6 | |
| `claude-opus-5-6` | `def` without and with parameters | 6 / 6 of 6 | 0.98 (0.90 to 1.05) |
| `claude-haiku-5-5` | `def` without and with parameters | 4 / 5 of 6 | 1.04 (0.64 to 1.68) |

Negative numbers in `other_calls` are agents that ran two commands in one call.

60 agent runs, two per task, model and version (D160; rows in `sha-defs-agents.jsonl`, where `tenon` is the version before D158 and D159, `tenon-sha` the one with the SHA instructions, and `tenon-defs` the one with shared definitions). `python3 bench/ratio.py tenon-defs tenon evidence/speed/sha-defs-agents.jsonl --tasks TASK,TASK`. All 60 programs are right on the hidden cases.

| Model | Tasks | Right at the first attempt, without / with | Tokens, with / without |
|---|---|---|---|
| `claude-opus-5-6` | the SHA instructions | 5 of 6 | |
| `claude-haiku-5-5` | the SHA instructions | 6 of 6 | |
| `claude-opus-5-6` | everyday, before and after shared definitions | 6 / 6 of 6 | 0.99 (0.96 to 1.03) |
| `claude-haiku-5-5` | everyday, before and after shared definitions | 1 / 4 of 6 | 1.12 (0.65 to 1.95) |
| `claude-opus-5-6` | a file with definitions in a header / in a set | 6 / 6 of 6 | 0.94 (0.70 to 1.25) |
| `claude-haiku-5-5` | a file with definitions in a header / in a set | 5 / 6 of 6 | 1.07 (0.71 to 1.60) |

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

**With D52,** which deals the questions out to eight solver processes: `delete_range` 6.9 s, `hex_decode` 3.8 s, `reverse` 1.5 s, `insert_sorted` 1.0 s, `copy_line` 1.0 s, `insert_byte` 0.6 s.

Most of those questions do not change in an edit (`reuse.py`):

| Edit | Questions | Solver time | Not asked before | Their time | Longest one |
|---|---|---|---|---|---|
| `delete_range`, break the fill | 111 | 15.6 s | 16 | 1.7 s | 1.0 s |
| `delete_range`, break the move | 114 | 14.0 s | 44 | 5.3 s | 1.8 s |
| `delete_range`, reword one `inv` | 121 | 16.4 s | 64 | 7.3 s | 1.1 s |
| `copy_line`, break the fill | 237 | 2.5 s | 81 | 0.8 s | 0.06 s |

Two checks ran at a time, so single times are a little high.

## Wrong programs, before and after D79

One check on four cores. "Same report" leaves out the numbers of `--stats`.

| Programs | Before | After | Same report |
|---|---|---|---|
| 16-byte comparison, a `cmp` moved behind its jump (D77) | 36.4 s, 1340 questions | 12.7 s, 547 questions | yes |
| 12 vector programs, 3 of them right, together | 106 s | 80 s | 12 of 12 |
| 39 programs from `bench/solutions/tenon` and `programs`, one jump or `inv` changed at random, together | 141 s | 131 s | 39 of 39 |

With D80, which stops at unsafe code (four cores, one run each):

| Program | Before | After |
|---|---|---|
| `tests/programs/bsf_of_zero.tn`, `bsf` of a number that can be 0 | 39.7 s | 0.37 s |
| the same mistake in another version of the comparison | 37.3 s | 0.28 s |
| 78 programs, right and wrong | | same report |

## Edits with `tenon serve` (D81)

The block is checked once with a new server, then with one line changed at random (a jump or an `inv`), then unchanged again. Four cores, one run each. "Without" is the same check without a server. Measured before each question got a solver process of its own. After that, 13 of these edits were measured again, with times 1.3 s lower to 0.08 s higher, and first checks with a server took up to 1.9 s longer than without.

| Block | Edits: without, with | Unchanged: without, with |
|---|---|---|
| `delete_range` | 12.2, 5.1 s; 10.1, 0.5 s | 6.4, 0.12 s |
| `hex_decode` | 4.4, 3.5 s; 5.8, 1.1 s | 4.4, 0.21 s |
| `reverse` | 2.0, 2.0 s; 3.8, 1.9 s | 2.4, 0.09 s |
| `insert_sorted` | 2.0, 0.1 s; 1.6, 0.5 s | 1.1, 0.08 s |
| `copy_line` | 1.3, 0.2 s; 1.3, 0.4 s | 0.9, 0.13 s |
| `insert_byte` | 0.9, 0.2 s; 0.9, 0.06 s | 0.7, 0.05 s |
| `parse_u64` | 1.4, 1.0 s; 0.9, 0.6 s; 1.2, 0.3 s | 0.7, 0.07 s |
| `queue_push` | 1.9, 1.0 s; 2.2, 0.08 s | 1.0, 0.11 s |
| `three_fields` | 4.7, 0.5 s; 5.3, 0.7 s | 4.7, 0.44 s |
| three vector blocks | 9 edits, 0.1 to 14.8 s; 0.01 to 13.2 s | 7.6 to 9.1, 0.1 to 0.5 s |

Vector blocks again on 2026-12-29, after D83 to D90, four random edits each, with a server:

| Block | First check, unchanged | Edits |
|---|---|---|
| `find_byte` | 10.2, 0.49 s | 1.0, 0.1, 0.5, 0.3 s |
| `find_crlf` | 2.7, 0.27 s | 2.7, 0.3, 0.3, 0.6 s |
| `copy_bytes` | 1.5, 0.19 s | 0.6, 0.3, 1.5, 2.1 s |
| `find_difference` | 8.3, 0.43 s | 5.9, 10.2, 0.6, 0.4 s |

## Not measured

- Blood's own speed. Its claims in D61 are **sourced**. We read its source, but its compiler was not run: the session's safety check blocked that.
- Other CPU models and data that is not in the cache.

## Rejecting a wrong AVX2 search

**Tested**, Ryzen 5 7600X, Rust 1.100.1 release builds, Z3 5.5.0.
Remove the 64-byte offset for a hit in the second half of a 128-byte step.
This is a new reproduction of a slow rejection. The exact eight slow inputs
from D112 were not recorded. Compare `af5096a` with D113 in separate processes
without a solver server. Three pairs ran in the order new/old, old/new, new/old.

| Seconds for one check | Pair 1 | Pair 2 | Pair 3 | Median |
|---|---|---|---|---|
| Before | 16.273 | 16.378 | 16.645 | 16.378 |
| D113 | 15.242 | 14.799 | 14.787 | 14.799 |

All six reports were byte-for-byte identical. Each rejected the block with
`E-GIVE` on line 11 and no proposed repair. For the reported input of length
186, the first occurrence of byte 20 is at offset 100. The routine returned 36.
Median time fell by 9.6%. Most time still goes into the original verdict.

From the repository root, repeat with each release binary and compare the
saved JSON reports. Each check should exit 1.

```sh
cargo build --locked --release
sed -n '/^block find_byte_avx2$/,/^}$/p' programs/bytes_avx2.tn |
  sed '/^  add rax, 64$/d' > target/missing-offset.tn
time target/release/tenon check target/missing-offset.tn > target/missing-offset.json
```

The corresponding regression can be run separately with
`cargo test --locked --test broken_library missing_avx2_hit_offset -- --ignored`.

## Fewer facts for vector reads

**Tested** on the same Ryzen 5 7600X with Rust 1.100.1 and Z3 5.5.0.
A profile of D113 on the missing-offset example above attributed 15.59 s of a
16.13 s check to proving that no earlier byte matched on one return path.
That claim used 129 questions, one for positions outside the load and one per
byte read. Grouping four bytes per question took 9.47 s for the whole check
in a trial. Groups of 8, 16 and 32 took 16.74, 19.58 and 21.38 s respectively.

D114 keeps individual byte checks. It tries each byte without quantified facts
before using the full question. On the broken example both versions asked
1,043 questions. The first pass proved the loaded bytes with less work.

| Check | D113 seconds | D114 seconds | Median reduction |
|---|---|---|---|
| Missing offset | 16.564, 17.277, 16.884 | 6.573, 6.977, 6.352 | 61.1% |
| find_byte_avx2 | 15.053, 16.850, 16.652 | 6.714, 7.070, 7.468 | 57.5% |
| find_difference_avx2 | 16.728, 17.630, 18.514 | 7.019, 7.398, 7.630 | 58.0% |
| find_byte | 3.907, 3.870, 4.445 | 2.555, 2.747, 3.480 | 29.7% |
| find_difference | 4.069, 4.286, 4.460 | 2.514, 2.366, 2.643 | 41.3% |
| find_crlf | 1.554, 1.706, 1.625 | 0.923, 0.938, 0.959 | 42.3% |

For each pair, time a fresh release process from launch to exit, with no
server. Use `tenon check FILE BLOCK --stats` for the named blocks in
`programs/bytes_avx2.tn` or `programs/bytes.tn`. For the fault use the file
generated above with no block name. Run each pair in table order with D114
first, repeat with D113 first, then repeat with D114 first. Compare the JSON
after removing only the top-level `stats` field. All 18 comparisons matched.
The D113 binary was built from the code in PR #16. These timings cover
`check` with Z3 alone. A separate `build` with Z3 and Bitwuzla 0.11.1
verified all four AVX2 library blocks at L2.

## Four positions per question after a bit scan

**Tested** on a Ryzen 5 7600X. Same six inputs and timing procedure as D114
above, including a fresh process per check and Z3 5.5.0. Build the baseline
from `8943c10` and the candidate from D115, both with
`cargo build --release --locked`. For each row run D115 then D114. Repeat
the table in reverse version order, then in the original order. Times include
launch and output. All 18 JSON comparisons matched after removing `stats`.

| Check | D114 seconds | D115 seconds | Median reduction |
|---|---|---|---|
| Missing offset | 7.020, 6.563, 6.612 | 3.522, 3.243, 3.476 | 47.4% |
| find_byte_avx2 | 7.919, 6.922, 7.118 | 3.858, 3.487, 3.346 | 51.0% |
| find_difference_avx2 | 7.378, 7.036, 7.508 | 4.094, 3.629, 3.946 | 46.5% |
| find_byte | 2.833, 2.694, 2.806 | 2.383, 2.373, 2.439 | 15.1% |
| find_difference | 2.492, 2.530, 2.551 | 1.973, 2.004, 2.044 | 20.8% |
| find_crlf | 0.952, 0.916, 0.970 | 0.831, 0.850, 0.909 | 10.7% |

For the missing offset, the checker asked 702 questions instead of 1,043.
The slowest path's claim about preceding bytes went from 129 questions to
33 in profiling, including one for positions outside the load. The bound
on the result took one question instead of 64. Separate instrumented trials
using groups of 8 or 16 were slower. Those trials also grouped checks without
a bit scan, so their timings are excluded from the table.

The fallback test in `tests/vectors.rs` uses 19 positions. A complete set of
load facts takes six questions. If byte 17 needs a quantified fact, it takes
ten. This tests the extra work when a group fails on the last three positions.
A separate build of `programs/bytes_avx2.tn` proved all four blocks at L2
with Z3 and Bitwuzla 0.11.1.

## Longer buffers for faulty stores

D116, Ryzen 5 7600X, Z3 5.5.0, default seed. Build D115 (`5f4fe92`)
and D116 with `cargo build --release --locked`, keeping a separate binary
for each. From the repository root run
`python3 evidence/speed/avx2_faults.py PATH_TO_D115 PATH_TO_D116`.
The script makes five single-block files from `programs/bytes_avx2.tn`
in a temporary directory. Each check starts a fresh process with `--stats`.
Wall times include launch and output. The second pair reverses version order.

| Check | D115 seconds | D116 seconds | Questions D115 → D116 |
|---|---|---|---|
| missed-store | 13.941, 12.981, 13.938 | 1.448, 1.480, 1.493 | 634 → 1445 |
| wrong-store | 13.539, 13.379, 13.646 | 3.430, 3.353, 3.406 | 750 → 1613 |
| fill_bytes_avx2 | 0.646, 0.649, 0.637 | 0.646, 0.641, 0.638 | 917 → 917 |
| copy_bytes_avx2 | 1.243, 1.230, 1.144 | 1.167, 1.194, 1.168 | 937 → 937 |
| skip-byte | 5.898, 6.076, 5.783 | 5.962, 5.931, 5.580 | 611 → 611 |
| wrong-load | 6.308, 6.371, 5.976 | 6.285, 6.370, 6.247 | 823 → 823 |
| wrong-mask | 12.848, 13.797, 13.355 | 13.331, 13.763, 13.191 | 2303 → 2303 |

Median time fell 89.4% for the fill with a duplicated store and 74.8% for
the copy with the wrong register. Both versions reject both blocks. In each
report the first diagnostic changes from `E-UNKNOWN` to `E-INV` at the
second loop head with `n = 257` and `rcx = 128`. This lets the checker look
for repairs, which explains the higher question counts. In a separate trial
with just the 257-byte probe, disproving an inverted jump took about 9–10 s.
With the 2048-byte screen the checker finds a checked two-jump alternative
that bypasses the faulty path. Its speed as executable code was not measured.

All other fields match after excluding statistics and those first diagnostics.
Run `cargo test --locked --test broken_library wide_store_counterexamples -- --ignored`
to apply both suggestions in memory and check the resulting blocks again.
The three search faults and two valid routines are controls. These measurements
give no evidence of a general speedup on valid programs.

Separate release builds with Z3 5.5.0 and Bitwuzla 0.11.1 proved all four
original AVX2 routines and both repaired single-block files at L2.

## Isolating AVX2 comparison errors

On a Ryzen 5 7600X, build D116 (`feb34ab`) and D117 as above. Run
`python3 evidence/speed/avx2_faults.py PATH_TO_D116 PATH_TO_D117 --mask`.
The same process timing and order reversal apply. The script checks all
reports after removing statistics and accounting for the test and
diagnostic changes described below. These are single-solver timings with
Z3 5.5.0 and the default seed.

| Check | D116 seconds | D117 seconds | Questions D116 → D117 |
|---|---|---|---|
| wrong-mask | 15.005, 13.533, 13.829 | 2.071, 1.823, 1.953 | 2303 → 384 |
| find_difference_avx2 | 4.091, 3.866, 3.905 | 4.063, 3.908, 3.969 | 880 → 880 |
| missed-store | 1.525, 1.488, 1.529 | 1.513, 1.489, 1.467 | 1445 → 1445 |
| wrong-store | 3.854, 3.580, 3.569 | 3.897, 3.491, 3.512 | 1613 → 1613 |
| fill_bytes_avx2 | 0.734, 0.653, 0.643 | 0.747, 0.656, 0.655 | 917 → 917 |
| copy_bytes_avx2 | 1.259, 1.210, 1.164 | 1.246, 1.162, 1.187 | 937 → 937 |
| skip-byte | 6.955, 5.790, 6.093 | 6.300, 5.891, 5.993 | 611 → 611 |
| wrong-load | 6.399, 6.437, 6.446 | 6.122, 6.116, 6.359 | 823 → 823 |

Repeating `ymm4` instead of combining it with `ymm6` in `vpand` loses
differences in bytes 96 through 127 of the first step. In a separate
instrumented D116 run the initial verdict took 3.89 s (793 queries) and
repair search 10.87 s (1510 queries). With the new inputs in a trial
that tried the last vector first, the verdict took 1.78 s (384 queries)
and repair screening 0.13 s (zero queries). The table uses the final
ascending vector order. Median rejection time fell 85.9%.

Both versions reject the faulty block. D116 reports L1 after 227 passes.
D117 reports L0 with a failed test after 230 passes and skips mutation
testing. The same two diagnostics now have execution examples in a
different order. At length 128, byte 127 differs and the block returns
128. At length 256 the same difference breaks the invariant after one
step. The valid comparison passes 235 tests instead of 227 and took
1.6% longer at the median. The other six reports matched exactly apart
from statistics. Three pairs on one machine do not resolve small changes.

To omit each of the four vectors in turn, run
`cargo test --locked --test broken_library missing_avx2_comparison_operand -- --ignored`.

A separate release build proved all four routines in `programs/bytes_avx2.tn`
at L2 with Z3 5.5.0 and Bitwuzla 0.11.1.

## Single matches at AVX2 search boundaries

On a Ryzen 5 7600X, build D117 (`5e9f5e7`) and D118 with
`cargo build --release --locked`. From the repo root run
`python3 evidence/speed/avx2_faults.py PATH_TO_D117 PATH_TO_D118 --search`.
Each time includes a fresh process and its output, with Z3 5.5.0 and the
default seed. The second pair reverses the order of the binaries.
The first four rows were rerun after the first ordering correction.
The six controls below them are from the initial D118 run. Their headers
do not select the search probes. The final correction moves solver proposals
ahead of the probes. None of these ten cases needs solver-proposed inputs.

| Check | D117 seconds | D118 seconds | Questions D117 → D118 |
|---|---|---|---|
| skip-byte | 6.007, 5.819, 5.980 | 1.954, 1.896, 1.980 | 611 → 366 |
| wrong-load | 6.304, 6.414, 6.373 | 1.507, 1.503, 1.502 | 823 → 368 |
| find_byte_avx2 | 3.476, 3.556, 3.515 | 3.324, 3.446, 3.890 | 864 → 864 |
| missing-offset | 3.146, 3.473, 3.382 | 3.091, 3.223, 3.325 | 702 → 702 |
| wrong-mask | 1.935, 2.092, 2.032 | 1.932, 2.119, 2.061 | 384 → 384 |
| find_difference_avx2 | 3.940, 4.282, 4.066 | 4.006, 4.153, 4.038 | 880 → 880 |
| missed-store | 1.401, 1.568, 1.550 | 1.414, 1.622, 1.578 | 1445 → 1445 |
| wrong-store | 3.291, 3.840, 3.467 | 3.269, 3.747, 3.173 | 1613 → 1613 |
| fill_bytes_avx2 | 0.583, 0.701, 0.587 | 0.592, 0.694, 0.583 | 917 → 917 |
| copy_bytes_avx2 | 1.087, 1.243, 1.094 | 1.104, 1.295, 1.077 | 937 → 937 |

Median rejection time fell 67.3% for a 129-byte step and 76.4% for
a duplicated load. In a separate instrumented D117 run the initial
verdict and repair search took 3.70 and 1.80 seconds for the skipped
byte, 2.64 and 3.33 for the wrong load. A trial with just the four
inputs below needed no solver queries for repairs on either fault.

- At length 129 the skipped match at offset 128 leads to a return of 129.
  At length 257 it breaks the invariant. D117 stopped after five unfinished
  tests. D118 reports a failed test and retains the decrease error.
- With the wrong load, the only match at offset 64 is missed at length
  128. At length 256 it breaks the invariant. The report falls from L1
  to L0 because the tests now expose the error.

Both faults still fail with the same diagnostic codes and lines. The
examples now come from runs, diagnostic order can change and mutation
testing is skipped. The older missing-offset case gets a different failed
input. The correct search passes 304 tests instead of 294 and took 2.0%
less time at the median. All other reports matched after removing statistics.
Three pairs on one machine do not establish a speed change on correct code.

Run `cargo test --locked --test broken_library avx2_search_boundary_faults -- --ignored`
to check both failures and the longer invariant examples.

A separate release build proved the four AVX2 routines at L2 with Z3
5.5.0 and Bitwuzla 0.11.1.

## Bit scan retries on AVX2 searches

D119, Ryzen 5 7600X, Rust 1.100.1, Z3 5.5.0, default seed, four logical
CPUs at nice 16. The baseline is D118 (`b795143`). The candidate changes
only the group size after a bit scan from four to eight. Earlier trials
in D115 also changed grouping for other proofs.

### Reproduce

Run from the repository root with the pinned tools installed. Use a
temporary source tree for both the experiment and the counters. The
release binaries in the first pair have no instrumentation.

```sh
set -e
work=$(mktemp -d)
git archive b795143 | tar -x -C "$work"
cp evidence/speed/scan.patch "$work/"
(
    cd "$work"
    for mode in plain trace; do
        source_file=src/solve.rs
        if [ "$mode" = trace ]; then patch -p1 < scan.patch; fi
        cp "$source_file" original
        for size in 4 8; do
            sed "s/chunks(if group { 4 }/chunks(if group { $size }/" original > "$source_file"
            nice -n 16 taskset -c 2-5 cargo build --release --locked -j2
            cp target/release/tenon "$mode$size"
        done
        cp original "$source_file"
    done
)
nice -n 16 taskset -c 2-5 python3 evidence/speed/avx2_faults.py "$work/plain4" "$work/plain8" --scan
nice -n 16 taskset -c 2-5 python3 evidence/speed/avx2_faults.py "$work/trace4" "$work/trace8" --trace
```

Use four available CPUs if numbers 2–5 are unavailable. The driver runs
`check --stats` in fresh processes, compares reports after removing only
`stats` and requires rejection of the missing offset. It reverses the
binary order for the second of three timed rounds. The separate trace
runs once per binary and case.

### Proof attempts

Each `scan` line reports the goal, whether the case split proved it,
the query count within the split and elapsed microseconds on that worker.
A false result triggers the whole-goal proof. A failed `group` triggers
individual byte checks. `full-byte` counts retries of those checks with
all facts and `full-rest` counts retries for positions outside the runs.
A proof attempt can issue more than one query, for example when the solver
tries a second memory representation.

| Check | Failed groups, 4 → 8 | Prefix queries, 4 → 8 | Prefix worker seconds, 4 → 8 |
|---|---:|---:|---:|
| find_byte_avx2 | 0/72 → 16/36 | 76 → 185 | 5.56 → 14.91 |
| find_difference_avx2 | 0/72 → 14/36 | 76 → 170 | 5.72 → 14.55 |
| missing-offset | 0/72 → 8/36 | 76 → 115 | 4.91 → 9.22 |

All six traces had one full retry outside the runs, zero full byte
retries and zero whole-goal retries. One of three bounds fell back to
enumeration (`enumerate-bound`) in each trace. The bounds together cost
35 queries. The two correct searches each spent 160 queries on the byte
at the returned index. The failed execution already exposed that claim
on the faulty path and the missing-offset trace had no hit questions.

Worker times overlap. In the baseline the two wide prefix proofs cost
33 questions each and the narrow one cost ten, including the retry.
The two wide paths dominate even though every four-byte group succeeds.

### Wall time and total queries

| Check | Four positions (s) | Eight positions (s) | Median seconds, 4 → 8 | Queries, 4 → 8 |
|---|---|---|---|---|
| find_byte_avx2 | 4.287, 4.129, 6.905 | 8.520, 8.666, 13.091 | 4.287 → 8.666 | 864 → 973 |
| find_difference_avx2 | 4.707, 4.876, 7.720 | 9.302, 9.042, 12.229 | 4.876 → 9.302 | 880 → 974 |
| missing-offset | 3.345, 5.138, 4.790 | 7.408, 7.720, 9.800 | 4.790 → 7.720 | 702 → 741 |

All nine reports matched their counterpart after removing statistics.
The missing offset still failed with a concrete `E-GIVE` on line 11.
Times varied substantially, especially in the last round. Eight positions
took longer in every pair. The prefix query increases account for the
entire increase in each total. Keep four positions for these proofs.

On the unchanged baseline, `grouped_vector_proofs_cover_every_lane`,
`vector_lane_needs_a_quantified_fact` and the opt-in
`missing_avx2_hit_offset` passed. A separate release build of
`programs/bytes_avx2.tn` verified all four blocks at L2 with Z3 5.5.0
and Bitwuzla 0.11.1. The discarded candidate was timed with Z3 only.

## Timing four positions after a bit scan

D120, baseline `9ad696c`, Ryzen 5 7600X, Rust 1.100.1, pinned Z3
5.5.0, default seed. Each search loads four vectors. At `@hit` it scans
the first 64 bits if that mask is nonzero. Otherwise it scans the second
64 and adds 64 to the index. The fault removes the addition, so classify
groups by the **mask actually scanned**, even on the broken path.

### Reproduce the group timings

Run from the repository root with the pinned tools. Use two available
logical CPUs in place of 2 and 3 if necessary. The patch files apply
independently to the baseline. Keep raw traces in the temporary directory.

```sh
set -e
work=$(mktemp -d)
git archive 9ad696c | tar -x -C "$work"
run() { nice -n 16 taskset -c 2,3 "$@"; }
for variant in plain lanes trim; do
    git show 9ad696c:src/solve.rs > "$work/src/solve.rs"
    if [ "$variant" != plain ]; then
        patch -d "$work" -p1 < "evidence/speed/$variant.patch"
    fi
    (cd "$work" && run cargo build --release --locked -j1)
    cp "$work/target/release/tenon" "$work/$variant"
done
for round in 1 2 3; do
    run python3 evidence/speed/avx2_faults.py "$work/plain" "$work/lanes" --trace > "$work/r$round"
done
python3 evidence/speed/lanes.py "$work/r1" "$work/r2" "$work/r3" > "$work/lanes.csv"
run python3 evidence/speed/avx2_faults.py "$work/plain" "$work/trim" --scan
```

The trace records only the two 128-byte prefix paths. Each row gives the
mask start, group start, selected bit fact count, success, query count
and three durations in nanoseconds. With these controls the first group
selects bit facts exactly when scanning the first mask. The summary checks
that all 16 groups in that half of the run select 128 facts each and the
other 16 select none, with one successful query per group. It requires
both paths and every offset for each control in every round.

- Selection includes instantiating four positions, joining the goals,
  finding loads and matching bit facts.
- Wait is the change in `Solver.time` around the group proof. It includes
  Z3 communication, scheduling delays and reading the answer.
- Build is the rest of the group proof, including preparing assertions,
  emitting SMT, cache lookups and bookkeeping. Shared work before the
  group loop and printing the trace are excluded.

The [192 group medians](lanes.csv) give milliseconds per group across
three observations. The script also prints medians across 16 groups by
control, mask start and half (0 or 1) on standard error.
These are elapsed times on a worker. Workers overlap.

| Control | Mask start | Positions | Select ms | Build ms | Wait ms |
|---|---:|---|---:|---:|---:|
| find_byte_avx2 | 0 | within 0–63 | 0.89 | 7.08 | 79.25 |
| find_byte_avx2 | 0 | after 64–127 | 6.58 | 0.85 | 58.05 |
| find_byte_avx2 | 64 | before 0–63 | 6.35 | 0.94 | 5.89 |
| find_byte_avx2 | 64 | within 64–127 | 0.87 | 7.35 | 101.54 |
| find_difference_avx2 | 0 | within 0–63 | 1.06 | 7.36 | 71.29 |
| find_difference_avx2 | 0 | after 64–127 | 12.94 | 0.90 | 52.61 |
| find_difference_avx2 | 64 | before 0–63 | 13.01 | 1.03 | 6.11 |
| find_difference_avx2 | 64 | within 64–127 | 1.06 | 7.35 | 90.25 |
| missing-offset | 0 | within 0–63 | 0.90 | 7.32 | 82.52 |
| missing-offset | 0 | after 64–127 | 6.42 | 0.83 | 54.52 |
| missing-offset | 64 | before 0–63 | 6.28 | 0.95 | 5.51 |
| missing-offset | 64 | within 64–127 | 0.88 | 7.30 | 65.25 |

All 576 groups succeeded with one query each. The nine traced reports
matched the plain reports after removing statistics. The total query
counts were 864, 880 and 702 respectively. Inside the mask, even a group
of four brings in both first-bit implications for every bit. Waiting
dominates there and after the mask. Before it, selection alone can cost
more than the solver, particularly for the two-buffer comparison.
The filter tests whether any selected load occurs in each bit fact.
Outside the mask it must exhaust the loads to find no match.

### Dropping the selected-bit implications

For each bit k, `is_first_bit` says the bit is set if the scan returns k
and clear if k precedes the result. The prefix needs the latter. In a
temporary build, `trim.patch` drops vector implications guarded by equality
from the grouped attempt only. This syntactic filter can discard useful
premises. The normal individual retries remain available. The last
command above compares plain binaries in three rounds, reversing order
in round two.

| Control | Plain seconds | Trimmed seconds | Median seconds, plain → trimmed | Queries each |
|---|---|---|---|---:|
| find_byte_avx2 | 7.524, 7.754, 7.618 | 7.066, 7.477, 6.896 | 7.618 → 7.066 | 864 |
| find_difference_avx2 | 7.448, 10.816, 7.395 | 8.805, 7.121, 7.567 | 7.448 → 7.567 | 880 |
| missing-offset | 9.988, 7.340, 5.184 | 10.509, 9.713, 5.198 | 7.340 → 9.713 | 702 |

Reports matched in all nine pairs after removing statistics. The byte
search improved in all three pairs. The comparison improved only in
round two and the faulty search took longer every time, by just 14 ms
in the last pair. Wall times varied substantially on this shared machine.
A one-job rebuild overlapped parts of rounds one and two of the trace
experiment. No rebuild overlapped these plain comparisons. Keep the
current selection rule. These three pairs per case give little confidence
in the size of any effect and no consistent improvement across controls.

On the unchanged checker, `grouped_vector_proofs_cover_every_lane`,
`vector_lane_needs_a_quantified_fact` and the ignored test
`missing_avx2_hit_offset` passed. The latter checks a concrete
`E-GIVE` at line 11. A separate release build of `programs/bytes_avx2.tn`
verified all four routines at L2 with Z3 5.5.0 and Bitwuzla 0.11.1.
The temporary trace and trimmed binaries ran Z3 only.

## Reusing variables in grouped prefix proofs

D121 compares D120 (`1b00216`) with `9a51798` on a Ryzen 5 7600X,
Rust 1.100.1, pinned Z3 5.5.0, default seed. The two searches and
the missing-offset fault each exercise three prefix proofs. The short
path has eight groups of four. Each wide path has 32 groups of four.

### Reproduction

Run from the repository root. Use two available logical CPUs. The
instrumentation edits only temporary copies. Keep the solver requests
local. The plain checks use separate binaries without instrumentation.

```sh
set -e
work=$(mktemp -d)
run() { nice -n 16 taskset -c 2,3 "$@"; }
for rev in 1b00216 9a51798; do
    mkdir "$work/$rev"
    git archive "$rev" | tar -x -C "$work/$rev"
    for mode in plain trace; do
        if [ "$mode" = trace ]; then
            python3 evidence/speed/prefix.py "$work/$rev/src/solve.rs"
        fi
        (cd "$work/$rev" && run cargo build --release --locked -j1)
        cp "$work/$rev/target/release/tenon" "$work/$rev-$mode"
    done
done
run python3 evidence/speed/compare_prefix.py "$work/1b00216-trace" "$work/9a51798-trace"
run python3 evidence/speed/avx2_faults.py "$work/1b00216-plain" "$work/9a51798-plain" --scan
run python3 evidence/speed/avx2_faults.py "$work/9a51798-plain" "$work/1b00216-plain" --scan
```

The trace copies the bytes at the write to the solver, including the
echo marker. The comparison keys groups by run length, scanned half and
group index because proofs can interleave. It checks the bit fact count,
one successful query per group, the complete bytes without normalization,
total query counts and reports excluding statistics. Selection starts
before instantiating the four goals and ends before calling
`proved_by_all`. Setup is timed once per prefix and precedes selection.
Neither timer includes writing trace files.

### Plain check times

Seconds in paired order, D120 first in odd rounds. The last three rounds
overlapped other work including local validation on a separate CPU and
unrelated Rust builds. Keep them separate given the large swings in load.

| Control | Rounds | D120 | D121 | Queries |
|---|---|---|---|---:|
| find_byte_avx2 | 1–3 | 8.328, 7.678, 7.200 | 7.891, 11.560, 7.208 | 864 |
| find_difference_avx2 | 1–3 | 8.219, 7.572, 7.794 | 7.694, 7.604, 7.056 | 880 |
| missing-offset | 1–3 | 7.159, 5.367, 5.314 | 8.872, 5.409, 5.457 | 702 |
| find_byte_avx2 | 4–6 | 18.668, 19.622, 8.201 | 9.822, 7.819, 13.473 | 864 |
| find_difference_avx2 | 4–6 | 21.902, 8.562, 8.228 | 23.951, 7.891, 7.934 | 880 |
| missing-offset | 4–6 | 15.168, 6.275, 8.707 | 13.469, 8.842, 7.239 | 702 |

All 18 pairs matched after removing statistics. D121 finished sooner in
three byte searches, four comparisons and two fault checks. In the first
three rounds median seconds went from 7.678 to 7.891, 7.794 to 7.604
and 5.367 to 5.457 respectively. These timings do not establish a general
wall time improvement.

### Selection by prefix

One complete traced pair per control, with a separate single-job test
build running on another CPU. Milliseconds summed over all groups of
each prefix. D120 setup rounds to zero. The last column includes setup.

| Control | Bytes | Mask start | D120 | D121 setup | D121 total |
|---|---:|---:|---:|---:|---:|
| find_byte_avx2 | 32 | 0 | 2.049 | 0.061 | 0.406 |
| find_byte_avx2 | 128 | 0 | 126.676 | 2.685 | 5.605 |
| find_byte_avx2 | 128 | 64 | 176.684 | 1.997 | 4.551 |
| find_difference_avx2 | 32 | 0 | 2.724 | 0.601 | 1.195 |
| find_difference_avx2 | 128 | 0 | 229.596 | 3.199 | 7.178 |
| find_difference_avx2 | 128 | 64 | 231.642 | 2.261 | 5.894 |
| missing-offset | 32 | 0 | 1.579 | 0.059 | 0.394 |
| missing-offset | 128 | 0 | 124.138 | 1.856 | 4.515 |
| missing-offset | 128 | 64 | 120.500 | 1.987 | 4.823 |

All 216 paired requests matched byte for byte, including the 24 groups
on the short paths. Every group succeeded on its first query. Even eight
groups amortized setup here. The test covers these inputs only. The sets
retain variables for the duration of one prefix and may cost more for a
prefix that fails early. Peak memory was not measured.

The release build of `programs/bytes_avx2.tn` separately verified all four
blocks at L2 with Z3 5.5.0 and Bitwuzla 0.11.1. The focused tests include
`grouped_vector_proofs_find_nested_loads_across_groups`, the existing
partial group and quantified fallback cases, and the opt-in
`missing_avx2_hit_offset` regression.

## Where a check spends its time (D124)

**Tested** on 2026-12-30: four cores of an Intel Xeon at 2.1 GHz, Z3 5.5.0, Z3 alone, no server. Don't compare these times with those from the Ryzen above.

### Whole checks with and without D121

Build `1b00216` (D120, twice under two names) and `6dab6f7` (D121). Twelve rounds, the order drawn anew each time. All reports were the same. Seconds are medians. Ratios are the median of the twelve ratios to D120, with a 95 % bootstrap interval.

| Check | D120 | D121 | D121 / D120 | D120 against itself |
|---|---|---|---|---|
| `find_byte_avx2` | 8.40 | 8.00 | 0.95 (0.91 to 1.02) | 1.02 (0.90 to 1.09) |
| `find_difference_avx2` | 9.67 | 9.49 | 0.97 (0.94 to 1.02) | 0.98 (0.96 to 1.05) |
| missing offset | 5.93 | 6.28 | 1.04 (0.95 to 1.09) | 1.04 (0.98 to 1.06) |

Tenon's own CPU time fell by about 0.4 s of 2.3 to 4.1 s in a second run with counters, spread over four cores.

### Parts of a check

CPU seconds over all threads, D121, `parts.py`. "Own" is all that Tenon does itself, tests and mutants too.

| Check | Questions | Text | Own | of it simplify, print | Solver |
|---|---|---|---|---|---|
| `find_byte_avx2` | 864 | 41 MB | 3.4 | 0.41, 0.61 | 20.7 |
| `find_difference_avx2` | 880 | 53 MB | 3.5 | 0.49, 0.75 | 23.1 |
| missing offset | 702 | 25 MB | 1.9 | 0.25, 0.39 | 17.3 |
| `copy_bytes_avx2` | 937 | 2.2 MB | 0.8 | 0.02, 0.04 | 2.9 |
| `parse_u64` | 59 | 0.2 MB | 0.1 | 0.00, 0.00 | 1.4 |

### Reading

`reading.py` sends the same questions again, to one solver for each part of the check, and once more without `(check-sat)`. "Repeated" is the share of the text whose terms were in the question before, whatever their number. All groups of four are in it, those of the 32-byte paths too. "Short" writes each term that is used once where it is used.

| Check | Answer | Read only | Repeated | Short: text, answer, read |
|---|---|---|---|---|
| `find_byte_avx2` | 24.9 s | 8.0 s | 85 % | 18 MB, 22.3 s, 4.6 s |
| `find_difference_avx2` | 24.3 s | 9.8 s | 88 % | 26 MB, 20.8 s, 5.4 s |
| missing offset | 16.9 s | 5.7 s | 87 % | 10 MB, 18.9 s, 3.1 s |
| `copy_bytes` | 2.5 s | 1.2 s | 75 % | 0.6 MB, 2.2 s, 1.1 s |
| `parse_u64` | 1.6 s | 0.2 s | 24 % | 0.1 MB, 1.8 s, 0.2 s |

After `(reset)`, the first declaration makes Z3 build its solver again, 1.7 ms each time. A process of its own for a question, as in `tenon serve`, takes 8 ms.

A trial build with short text took 6.7 instead of 8.9 s for `find_byte_avx2` and 6.9 instead of 9.0 s for `find_difference_avx2`, medians of three. For 18 other blocks the differences went both ways.

### Slow refusals

Seconds before (`d71b25b`) and with D124, one run each on a quiet machine:

| Wrong edit | Before | D124 |
|---|---|---|
| `copy_bytes_avx2`, first `inv forall i in 0..rcx` left out | 170.1 | 33.2 |
| `fill_bytes_avx2`, the same | 89.7 | 53.0 |
| `copy_bytes`, `inv forall i in n - 64..n` left out | 31.9 | 1.8 |
| `bsf_of_zero.tn`, last `jne @found` as `je` | 121.6 | 66.3 |

`python3 evidence/speed/refusals.py OLD NEW 2 11`, and the same with `2 23`, check 91 blocks as they are and 293 edits of them. 377 reports were the same, 7 had another example, none another verdict, message or repair; 84 offer a repair. Most edits were never slow: 729 and 682 s in all for the first, 963 and 768 s for the second, both running at once.

## One solver process for many questions (D125)

**Tested** on 2026-12-30, the same machine as for D124, one run each, with a server that starts empty for each block. "Before" is `d25f263`, "shared" is that with `one-process.patch`. Up to five edits for each block, drawn by `serve_edits.py`. All reports were the same.

| Blocks | What | Before, shared | Under 1 s |
|---|---|---|---|
| 39 of `bench/solutions/tenon` | first check | 56.2, 48.1 s in all | 27, 30 |
| | 180 edits | 114.1, 110.4 s | 146, 149 |
| 8 of the library and one more solution | first check | 18.3, 13.2 s | 2, 2 |
| | 40 edits | 142.1, 131.3 s | 16, 20 |

For ordinary programs the median of the ratios is 0.94; 51 edits took over 10 % less time and 26 over 10 % more, so much of the rest is noise. First checks of `copy_bytes_avx2` took 3.3 and 1.6 s, of `parse_u64` 0.60 and 0.52 s.

Starting the next process ahead, for four library blocks: `copy_bytes_avx2` first 3.57, 3.30 s, and 1.36 s when shared. Unchanged: 0.31, 0.58 and 0.31 s.

`afresh.py` compares a new process with a shared one: 307 questions from seven checks, 29 with an example, each asked three more times among the others in another order. No answer, value or number of steps differs. Only questions of less than 0.3 s were taken.

## Where slow ordinary edits spend their time (D126)

**Tested** on 2026-12-30, the same machine and the same 180 edits of `bench/solutions/tenon` as for D125, one run each. `repairs-shared.patch` adds the lines `PH` (a phase starts) and `Q` (a question) on standard error, and the first sketch. "Now" is `ddda2e7` with those lines alone. 173 of the edits are refused, 64 of these with a repair.

| | Now | Shared | Shared, fewer repairs |
|---|---|---|---|
| Under 1 s | 146 | 147 | 152 |
| All edits | 117.5 s | 112.5 s | 99.0 s |
| Verdict | 52.7 s | 55.3 s | 52.7 s |
| Tests and mutants after it | 7.0 s | 6.6 s | 6.2 s |
| Test runs of repairs | 14.7 s | 13.6 s | 8.7 s |
| Proofs of repairs | 40.8 s | 34.7 s | 29.0 s |
| Reports that differ | | 0 | 3, each without its repair |

What could be gained at most, from the times of "Now": with test runs for nothing 152 edits under 1 s, with proofs of repairs for nothing 159, with both for repairs 165. In 7 edits a single question takes over 1 s.

## Wrong lines in seal and open (D155)

**Tested** on 2027-01-01: four cores of an Intel Xeon, Z3 5.5.0, Z3 alone, no server, one run each on a quiet machine. "Before" is `672ed76`. The edits are those of `mistakes_in_seal_and_open_are_refused` in `tests/chacha20.rs` and some drawn by `refusals.py`.

| Block | Edits | Before | D155 |
|---|---|---|---|
| `aead_tag` | 6 | 1.4, 1.4, 1.5, 1.6, 1.6, 1.7 | 1.1, 1.2, 1.3, 1.2, 1.2, 1.2 |
| `chacha20_poly1305_seal` | 8 | 4.3, 4.9, 5.2, 5.4, 10.4, 20.6, 20.6, 21.1 | 3.4, 3.8, 4.6, 4.4, 5.8, 5.8, 6.1, 6.4 |
| `chacha20_poly1305_open` | 7 | 4.2, 6.1, 16.1, 22.5, 23.0, 42.0, 44.6 | 2.7, 4.6, 3.9, 4.5, 3.8, 19.1, 4.0 |

The edit of open that stays at about 20 s is a wrong jump. Most of that time goes to the proof of the repair, which the report did not offer before, because one claim had ended as `E-UNKNOWN`.

Where the time went, for the third edit of seal: a run shows the mistake in the first second. The solver then got about 40 questions for the hardest of the other claims, and the checker wrote others of 19 to 20 MB, 0.7 s each, that no solver was asked, since they were over 2 MB. For unsafe code, the last edits of open, 18 of 23 s went to the hint about facts from memory.

How many questions, and how long each may take, in seconds. The first three blocks are `poly1305_word`, `http_name_is` and `next_length` with a wrong jump. The first two come with a repair, and the time includes its proof.

| Limit | word | name | length | seal | open | seal | open, with repair |
|---|---|---|---|---|---|---|---|
| none (before) | 4.5 | 10.2 | 10.1 | 20.5 | 43.8 | 20.3 | 39.4 |
| 8 of 2 million steps | 6.7 | 15.7 | 11.3 | 6.5 | 3.9 | 6.4 | 20.0 |
| **8 of the usual 20 million** | 4.4 | 10.2 | 9.4 | 6.5 | 4.2 | 6.9 | 20.1 |
| 16 of 2 million | 6.7 | 16.5 | 11.2 | 10.1 | 7.3 | 10.2 | 22.8 |
| 30 of 20 million | 4.5 | 10.0 | 9.9 | 19.4 | 13.9 | 19.7 | not measured |

`python3 evidence/speed/refusals.py OLD NEW 2 11 ' -> '`, and the same with seed 23, compare 584 random edits of all blocks but the three that it leaves out. 567 reports were the same. 15 had another example or a list of open claims. 2 differ, both the wrong jump in open and in its AVX2 version: the repair is new. No error, message or repair was lost. In all 2421 s instead of 2635 s, both comparisons running at once: most edits were never slow.
