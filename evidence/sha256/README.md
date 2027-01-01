# SHA-256 (FIPS 180-4), 2027-01-01

`programs/sha256.tn` computes the SHA-256 digest of a message of any length, callable from C. Message, digest and scratch memory are `secret`: no jump and no address depends on them, and no trace of the message is left in registers, on the stack or in the scratch memory.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds): the 32 bytes are those that the contract defines, for every length a region can have (up to 2^56 bytes), with the padding, the schedule and the rounds written as sequences over the whole message.
- **Is that definition SHA-256?** It is tested, not proven, that the contract means what the standard means: the standard's examples and random messages against a plain version in C (`tests/sha256.c`), and 100,000 random messages against the Rust crate `sha2`.
- **Challenged:** another agent, without seeing the code, worked out the contract itself in Python and compared it with Python's `hashlib`: 541 messages of 0 to 2499 bytes, and the padding alone for lengths around 2^29, 2^32, 2^53 and 2^56. It found no input for which the contract demands or allows a wrong result.
- **Refused:** 20 mistakes planted in the code (`tests/sha256.rs`), one of them right for every message below 512 MB.
- **Assumed:** a CPU whose `add`, `xor`, `and`, `ror`, `shr`, `bswap` and `mov` take the same time for all values, which Intel and AMD state.

The length of the message is not a secret. It shows in the running time.

## Speed

`python3 bench/sha256/run.py`, one Intel Xeon at 2.1 GHz on a shared machine, best of 25 rounds taken in turn, nanoseconds for one message. The crate is `sha2` 0.11.3, once as it is, where it uses the CPU's SHA instructions, and once with its plain Rust (`--cfg sha2_backend="soft"`).

| Bytes | Tenon | Crate, plain Rust | Tenon / plain | Crate, SHA instructions | Tenon / SHA instructions |
|---|---|---|---|---|---|
| 0 | 254 to 257 | 224 | 1.15 | 71 | 3.6 |
| 32 | 235 to 256 | 212 | 1.11 | 70 | 3.7 |
| 64 | 427 to 466 | 420 | 1.02 | 102 | 4.5 |
| 256 | 1095 to 1099 | 1069 | 1.02 | 229 | 4.8 |
| 1024 | 3609 to 3638 | 3659 | 0.99 | 729 | 5.0 |
| 4096 | 13664 to 13665 | 13815 | 0.99 | 2806 | 4.9 |
| 65536 | 213586 to 214822 | 219924 | 0.98 | 43990 | 4.9 |

So with ordinary instructions it is as fast as plain Rust from 64 bytes on. Below that it loses about 25 to 30 ns, probably because each call writes the 64 constants and clears its memory. The CPU's own instructions are 4 to 5 times faster, and no ordinary code closes that gap. Tenon does not have them yet.

## What got in the way

- The checker could not prove eight rounds in one pass, nor that the words of one block are those of the whole message. Both came with D156.
- Tenon has no constant data, so `sha256_table` writes the constants into the scratch memory (D157).
- A `def` belongs to one block, so the same lines stand in several headers. The header of `sha256` has almost 50 lines.

## Use from C

`tenon build programs/sha256.tn sha256` writes `sha256.s` and `sha256.h`.

```c
uint8_t digest[32];
uint32_t work[136];
sha256(message, length, digest, work);
```

`digest` and `work` must not overlap the message or each other. Afterwards `work[0..72]` is zero and the rest holds the public constants. Call `sha256`, not its helpers: only it clears registers and stack.
