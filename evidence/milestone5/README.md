# Milestone 5: three real routines, 2026-12-29

| Routine | What it does | Contract |
|---|---|---|
| [`parse_u64`](../../programs/parse_u64.tn) | reads a decimal number, stops at the first byte that is no digit or would not fit | digits taken, and their value |
| [`mod_add256`](../../programs/mod_add256.tn) | (a + b) mod m for 256-bit numbers | the exact result; `a` and `b` are `secret` |
| [`crc32`](../../programs/crc32.tn) | the checksum of zip, gzip and PNG | the definition, bit by bit |

**Proven:** all three are L2 with a contract that allows one result, under Z3 5.5.0 and Bitwuzla 0.11.1 (`tenon build`, run again by CI). Every report lists what that assumes, among it our instruction model, checker and encoder.

**Tested:** `tests/routines.c` calls them from C and compares them with other code: 2,000 random texts for `crc32` (a version that works from the highest bit), 100,000 random additions (checked bit by bit; those with `a` or `b` not below `m` are left out), 20,000 texts for `parse_u64` (`strtoull`).

**Attacked:** three separate agents got one task and one header each, and tried to have a wrong program accepted. None did, in about 25 programs. What they found beside that:
- `mod_add256` may leave secret numbers in registers and old stack space. In `GAPS.md`.
- `r` may not overlap `a`, `b` or `m`, and `v` may not overlap the text. The header says so with `&mut`, a C caller must know it.
- `parse_u64` may read all `n` bytes, also after the number ends. `n` must be the true length.

The challengers saw the headers as they are now. They had one attempt each, with `claude-opus-5-6`, the model that wrote the headers. Three more, with the same task and `sonnet` as the model, tried 19 wrong programs. None was accepted, and they found no mismatch between contract and task.

**Not claimed:** speed. `crc32` works bit by bit, and nothing here is compared with other libraries.

## How long an edit takes

`python3 evidence/milestone5/edits.py target/release/tenon KEYFILE`, on a cloud machine with 4 cores. The time runs from the new text to the full answer: checked, proven, tested, mutated, signed and written.

| Correct edit, ten times | Median | Longest | `build` with both solvers |
|---|---|---|---|
| `parse_u64` | 0.54 s | 0.56 s | 0.81 s |
| `mod_add256` | 0.53 s | 0.73 s | 1.10 s |
| `crc32` | 0.70 s | 0.71 s | 1.06 s |

| Wrong edit | From | To | Refused after |
|---|---|---|---|
| `parse_u64` | `cmp r8, 5` | `cmp r8, 6` | 5.98 s |
| `parse_u64` | `add rax, 1` | `add rax, 2` | 11.38 s |
| `mod_add256` | `sbb rax, 0` | `sub rax, 0` | 0.30 s |
| `mod_add256` | `cmovae r10, r12` | `cmovb r10, r12` | 0.30 s |
| `crc32` | `shr eax, 1` | `shr eax, 2` | 0.20 s |
| `crc32` | `xor eax, edx` | `add eax, edx` | 0.22 s |

The goal was under 1 second for an edit. It holds for correct edits of all three, and for the wrong ones we tried in two. For wrong edits of `parse_u64` it does not: most of that time went into looking for repairs. With the faster search of D57, the two take 4.08 s and 2.21 s, and the other rows stay within 0.2 s of the table. The reviewer found another wrong parser that takes 9.3 s.

## Planted faults

`sabotage.py` breaks Tenon on purpose, one line at a time, 54 times. The tests missed 9 of these when they were first planted. They were extended, and notice all now. Reading by a second agent found 12 problems that neither tests nor planted faults had shown. None of them led to a wrong proof of a routine, but five could have let an unreviewed or unproven change pass.
