# ChaCha20 (RFC 8439), 2026-12-31

`programs/chacha20.tn` encrypts or decrypts a message of any length in place. Its key, the key stream and the message are `secret`: no jump and no address depends on them, and no trace of them is left in registers, on the stack or in the scratch buffer.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds): each byte of the result is the byte of the message XOR the byte of the key stream that the contract defines, for every length, key, nonce and first block number that the `need` lines allow.
- **Is that definition ChaCha20?** The contract writes the standard's half quarter-rounds as a sequence and does not mention the code. It is tested, not proven, that this is what the standard means: the examples 2.3.2, 2.4.2 and A.1 (first), 20,000 random messages against a plain version in C, and 100,000 against the Rust crate `chacha20`.
- **Challenged:** another agent compared the contracts, without seeing the code, with its own ChaCha20 written from RFC 8439: lengths from 0 to 2^38, the last block numbers, and a wrap of `ctr + j`. It found no input for which they demand or allow a wrong result.
- **Assumed:** a CPU whose `add`, `xor`, `rol` and `mov` take the same time for all values, which Intel and AMD state.

## Speed

`python3 bench/chacha20/run.py`, one Intel Xeon at 2.1 GHz, best of 15 rounds, nanoseconds for one message with a new key. The machine is shared and its speed changes: in two of five runs the clock moved between the two programs, which gave ratios up to 1.65 for 64 bytes and 5.3 for 1024. The other runs agree with this one within 5 %.

| Bytes | Tenon | Crate `chacha20` 0.9.1, AVX2 | Tenon / crate | Tenon / the crate's plain Rust |
|---|---|---|---|---|
| 16 | 118 | 127 | 0.93 | 1.11 |
| 64 | 116 | 116 | 1.01 | 1.08 |
| 256 | 451 | 162 | 2.78 | 1.05 |
| 1024 | 1775 | 565 | 3.14 | 1.06 |
| 4096 | 7047 | 2218 | 3.18 | 1.04 |
| 65536 | 112682 | 35237 | 3.20 | 1.05 |

So up to one block it is as fast as the crate, and for long messages about three times slower. The crate computes several blocks at once in vector registers.

`chacha20_xor_avx2` does so too, with four blocks at a time, since D151 and D153. The same program, 2027-01-01, one Intel Xeon at 2.1 GHz on a shared machine; 200,000 random messages gave the same bytes:

| Bytes | Tenon, AVX2 | Crate, AVX2 | Tenon / crate | Tenon / the crate's plain Rust |
|---|---|---|---|---|
| 16 | 140 | 140 | 1.00 | 1.18 |
| 64 | 130 | 123 | 1.06 | 1.16 |
| 256 | 189 | 175 | 1.08 | 0.40 |
| 1024 | 651 | 573 | 1.13 | 0.39 |
| 4096 | 2809 | 2333 | 1.20 | 0.40 |
| 65536 | 44642 | 37059 | 1.20 | 0.40 |

**All rounds in one piece (D167), 2027-01-02.** The state went through memory between two double rounds, and at the start 32 bytes were read right after they had been written in small pieces, for which the CPU waits. Now `chacha20_rounds_avx2` has all 20 rounds in a row and its state in registers from the start, and `xor_four` takes 256 bytes without a loop. The same benchmark on one Intel Xeon, old and new code in turn, two runs of each; 100,000 random messages gave the same bytes as the crate:

| Bytes | Old code, ns | New code, ns | Crate, AVX2, ns | Old / crate | New / crate |
|---|---|---|---|---|---|
| 16 | 127, 117 | 116, 167 | 123 to 146 | 0.99 to 1.04 | 1.02, 1.23 |
| 64 | 128, 117 | 118, 167 | 114 to 133 | 1.06 to 1.13 | 1.07, 1.31 |
| 256 | 186, 176 | 161, 198 | 155 to 187 | 1.11 to 1.18 | 1.04, 1.06 |
| 1024 | 675, 675 | 563, 706 | 562 to 697 | 1.18, 1.19 | 1.00, 1.01 |
| 4096 | 2608, 2593 | 2193, 2195 | 2203 to 2213 | 1.18 | 0.99 |
| 65536 | 41514, 41190 | 34791, 34707 | 34993 to 35154 | 1.18 | 0.99 |

Up to 64 bytes the code is the same as before. In the second run of the new code the clock changed while the short messages were timed, as the crate's times show. Three more runs of the new code later that day gave 0.94 to 1.00 times the crate's time for 16 bytes, 1.06 for 64, 1.00 to 1.15 for 256, 1.00 to 1.04 for 1024, 0.96 to 1.01 for 4096 and 0.99 for 65536.

- **Proven** like the rest, by both solvers; `chacha20_rounds_avx2` also with four other Z3 seeds and `chacha20_four_near` with two.
- **Checked by the second agent** on a real CPU: both new blocks on 300 inputs each against its own ChaCha20, also where the block number wraps, 840 messages of all lengths up to 799, and 3,000 rounds of seal and open against Python's `cryptography`.
- The rounds take 1700 changed versions to test and 640 steps of the contract to follow for each block. Checking them takes about 35 s.

## What got in the way

- A step of a sequence could use only the element just before it, so no contract could state the rounds. Now it may use all earlier ones (D143).
- The solver had no answer in minutes. With the steps followed back (D144) the three blocks take 8 to 10 s together.
- The dense numbering `16 * j + word` for the key stream was not provable, so a block has 1024 places in both sequences, of which it uses 656 and 16.
- There are no arrays on the stack, so the caller hands over 64 bytes of scratch space, which the block clears.
- `wipe` counts each stack slot, so the block writes 14 zeros by `push` before it returns. The space of the blocks it calls is among them.

## Use from C

`tenon build programs/chacha20.tn chacha20` writes `chacha20.s` and `chacha20.h`.

```c
uint32_t scratch[16];
chacha20_xor(message, length, key, 1, nonce, scratch);
```

`chacha20_xor_avx2` is called the same way with `uint32_t scratch[64]`, on a CPU with AVX2 only: ask `__builtin_cpu_supports("avx2")` first.

`key` and `nonce` are the bytes of the standard, aligned to 4. Use a nonce once only with a key. Call `chacha20_xor` or `chacha20_xor_avx2`, not their helpers: only they clear registers and stack. ChaCha20 alone does not notice a changed message; for that use `chacha20_poly1305_seal` and `chacha20_poly1305_open` in the same file, see [the other README](../chacha20poly1305/README.md).
