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

So up to one block it is as fast as the crate, and for long messages about three times slower. The crate computes several blocks at once in vector registers. Tenon has no 32-bit additions, shifts or shuffles of vectors.

Reaching them needs new instructions, and by our rule an instruction for speed goes in only if fresh agents still write everyday programs as well with it.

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

`key` and `nonce` are the bytes of the standard, aligned to 4. Use a nonce once only with a key. Call `chacha20_xor`, not its two helpers: only it clears registers and stack. ChaCha20 alone does not notice a changed message; for that use `chacha20_poly1305_seal` and `chacha20_poly1305_open` in the same file, see [the other README](../chacha20poly1305/README.md).
