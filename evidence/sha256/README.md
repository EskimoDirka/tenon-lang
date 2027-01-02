# SHA-256 (FIPS 180-4), 2027-01-01

`programs/sha256.tn` computes the SHA-256 digest of a message of any length, callable from C. Message, digest and scratch memory are `secret`: no jump and no address depends on them, and no trace of the message is left in registers, on the stack or in the scratch memory.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds): the 32 bytes are those that the contract defines, for every length a region can have (up to 2^56 bytes), with the padding, the schedule and the rounds written as sequences over the whole message.
- **Is that definition SHA-256?** It is tested, not proven, that the contract means what the standard means: the standard's examples and random messages against a plain version in C (`tests/sha256.c`), and 100,000 random messages against the Rust crate `sha2`, each for both versions.
- **Challenged:** another agent, without seeing the code, worked out the contract itself in Python and compared it with Python's `hashlib`: 541 messages of 0 to 2499 bytes, and the padding alone for lengths around 2^29, 2^32, 2^53 and 2^56. It found no input for which the contract demands or allows a wrong result. With D161 another agent worked out both contracts again with an evaluator of its own, for 12 lengths up to 200 bytes, and the constants from the roots of the primes: all match.
- **Refused:** 31 mistakes planted in the code (`tests/sha256.rs`), one of them right for every message below 512 MB.
- **Assumed:** a CPU whose `add`, `xor`, `and`, `ror`, `shr`, `bswap` and `mov`, and the instructions of SPEC section 17, take the same time for all values, which Intel and AMD state.

The length of the message is not a secret. It shows in the running time.

## Speed

Two versions with the same contract: `sha256` runs on every x86-64 CPU, `sha256_sha` only on one with the SHA instructions (D161, D163, D165). `python3 bench/sha256/run.py`, one Intel Xeon at 2.1 GHz on a shared machine, best of 25 rounds taken in turn, nanoseconds for one message, with `work` at a multiple of 16 bytes and not cleared. The crate is `sha2` 0.11.3, once with its plain Rust (`--cfg sha2_backend="soft"`) and once as it is, where it uses the SHA instructions.

| Bytes | `sha256` | Crate, plain Rust | Ratio | `sha256_sha` | Crate, SHA instructions | Ratio |
|---|---|---|---|---|---|---|
| 0 | 253 to 254 | 213 to 215 | 1.18 to 1.19 | 71 to 72 | 67 | 1.06 to 1.07 |
| 32 | 234 to 236 | 214 | 1.09 to 1.10 | 66 | 66 to 67 | 0.98 to 1.00 |
| 64 | 463 to 464 | 400 to 403 | 1.15 | 102 to 103 | 96 to 97 | 1.06 to 1.07 |
| 256 | 1075 to 1079 | 998 to 1005 | 1.07 to 1.08 | 232 to 233 | 214 to 215 | 1.08 to 1.09 |
| 1024 | 3489 to 3525 | 3375 to 3385 | 1.03 to 1.04 | 735 to 738 | 695 to 700 | 1.05 to 1.06 |
| 4096 | 13071 to 13341 | 12880 to 12908 | 1.01 to 1.03 | 2737 to 2750 | 2626 to 2646 | 1.04 |
| 65536 | 207337 to 207867 | 202941 to 203319 | 1.02 | 42701 to 43076 | 41126 to 41140 | 1.04 to 1.05 |

Four runs on 2027-01-02 for the SHA instructions, three for plain Rust (D165). At other times of that day, when the machine was busier, the same code of `sha256` came out between 2 % faster than the crate and 2 % slower from 64 bytes on.

The first version with these instructions took 1.2 to 1.9 times as long as the crate. These things were slow in it, found by changing the finished code by hand: the schedule came before the rounds and not beside them, constants were written 8 bytes at a time and read 16 at a time, the last block was made word by word (D163), and the first round waited until the whole table of constants was written (D165). Our benchmark was unfair to Tenon, too: until D165 it cleared `work` before each call, which the code does not need. That alone made up to 0.2 of the ratio for short messages.

What is left is mostly the state, which goes through memory between two blocks. `work` should lie at a multiple of 16 bytes: with the first version, other places cost up to a third more.

## What got in the way

- The checker could not prove eight rounds in one pass, nor that the words of one block are those of the whole message. Both came with D156.
- Tenon has no constant data, so `sha256_table` writes the constants into the scratch memory (D157). With the SHA instructions the first block of each message does it while it computes (D165).
- A `def` belonged to one block, so the same lines stood in several headers. With `defs fips180` (D159) the file has 37 KB in place of 51.

## Use from C

`tenon build programs/sha256.tn sha256` writes `sha256.s` and `sha256.h`.

```c
uint8_t digest[32];
uint32_t work[136];
sha256(message, length, digest, work);
```

`digest` and `work` must not overlap the message or each other. Afterwards `work[0..72]` is zero and the rest holds the public constants. Call `sha256` or `sha256_sha`, not their helpers: only they clear registers and stack.

`sha256_sha` takes the same arguments. Ask first whether the CPU has the SHA instructions, SSSE3 and SSE4.1; with `-DTENON_CHECK` the header asks too, and stops the program if not.
