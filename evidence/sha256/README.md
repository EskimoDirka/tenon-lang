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

Two versions with the same contract: `sha256` runs on every x86-64 CPU, `sha256_sha` only on one with the SHA instructions (D161, D163). `python3 bench/sha256/run.py`, one Intel Xeon at 2.1 GHz on a shared machine, best of 25 rounds taken in turn, nanoseconds for one message. The crate is `sha2` 0.11.3, once with its plain Rust (`--cfg sha2_backend="soft"`) and once as it is, where it uses the SHA instructions.

| Bytes | `sha256` | Crate, plain Rust | Ratio | `sha256_sha` | Crate, SHA instructions | Ratio |
|---|---|---|---|---|---|---|
| 0 | 254 to 257 | 224 | 1.15 | 93 to 113 | 71 to 78 | 1.3 to 1.4 |
| 32 | 235 to 256 | 212 | 1.11 | 89 to 102 | 71 to 77 | 1.25 to 1.4 |
| 64 | 427 to 466 | 420 | 1.02 | 130 to 165 | 103 to 117 | 1.2 to 1.4 |
| 256 | 1095 to 1099 | 1069 | 1.02 | 260 to 312 | 228 to 255 | 1.1 to 1.2 |
| 1024 | 3609 to 3638 | 3659 | 0.99 | 801 to 899 | 745 to 797 | 1.07 to 1.13 |
| 4096 | 13664 to 13665 | 13815 | 0.99 | 2934 to 3183 | 2695 to 3062 | 1.04 to 1.09 |
| 65536 | 213586 to 214822 | 219924 | 0.98 | 45075 to 50397 | 43454 to 47516 | 1.02 to 1.06 |

Without the SHA instructions it is as fast as plain Rust from 64 bytes on. With them it takes 1.02 to 1.06 times as long as the crate at 64 KB, 1.1 to 1.2 times at 256 bytes and 1.2 to 1.4 times up to 64 (D163; four runs on 2027-01-02, the left half of the table is from the day before). The first version with these instructions took 1.2 to 1.9 times as long. Three things were slow in it, found by changing the finished code by hand: the schedule came before the rounds and not beside them, constants were written 8 bytes at a time and read 16 at a time, and the last block was made word by word.

What is left at short lengths is likely the table of constants, which each call writes, and the scratch memory, which the test clears before each call. `work` should lie at a multiple of 16 bytes: with the first version, other places cost up to a third more.

## What got in the way

- The checker could not prove eight rounds in one pass, nor that the words of one block are those of the whole message. Both came with D156.
- Tenon has no constant data, so `sha256_table` writes the constants into the scratch memory (D157).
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
