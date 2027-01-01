# Poly1305 and ChaCha20-Poly1305 (RFC 8439), 2027-01-01

`programs/chacha20.tn` also has `poly1305`, which makes the tag of a message, and `chacha20_poly1305_seal` and `chacha20_poly1305_open`, which encrypt and authenticate in place. These two are what a program normally calls: a cipher alone does not notice a changed message.

Key, message and extra data are `secret`: no jump and no address depends on them, and no trace of them is left in registers, on the stack or in the scratch buffer. The one thing that leaves the secret is whether the tag was right.

## What is proven, tested and assumed

- **Proven** (L2, Z3 and Bitwuzla, and Z3 with four other seeds), for every length that the `need` lines allow: the tag is the remainder by 2^130 - 5 that the contract defines as a sequence over pieces of 16 bytes, cut to 128 bits after the second half of the key is added. Seal and open use block 0 of the key stream for the tag and the blocks from 1 on for the message. Open changes nothing if the tag is wrong.
- **Tested, not proven**, that these definitions are what the standard means: all twelve examples of RFC 8439 for Poly1305 (2.5.2 and A.3), the two for the combination (2.8.2 and A.5), 20,000 random messages for each against a plain version in C, one changed bit in each of them, 100,000 against the Rust crates, and 993,161 against OpenSSL through Python's `cryptography`.
- **Challenged:** another agent compared the contracts, before seeing the code of seal and open, with the task and with OpenSSL: 65 messages with lengths around 16 and 64 and empty ones, 122 with one changed bit, the largest size and the block numbers. It found no wrong demand. `reveal ok` was added on its advice, so that a Tenon caller may branch on the answer. For Poly1305 alone it found nothing either.
- **Assumed:** a CPU whose `mul`, `add`, `xor` and the others used here take the same time for all values, which Intel and AMD state for the modes they name.

## Speed

`python3 bench/chacha20poly1305/run.py`, one Intel Xeon at 2.1 GHz on a shared machine, best of 15 rounds, nanoseconds for one message with a new key and 13 bytes of extra data.

| What | Bytes | Tenon | The crates, AVX2 | Tenon / AVX2 | Tenon / plain Rust |
|---|---|---|---|---|---|
| tag | 16 | 9 | 873 | 0.01 | 0.33 |
| tag | 256 | 108 | 1366 | 0.08 | 0.52 |
| tag | 4096 | 1404 | 2485 | 0.56 | 0.62 |
| tag | 65536 | 23964 | 23410 | 1.02 | 0.60 |
| seal | 16 | 258 | 1260 | 0.20 | 0.85 |
| seal | 256 | 677 | 1773 | 0.38 | 0.91 |
| seal | 1024 | 2337 | 2285 | 1.02 | 0.93 |
| seal | 4096 | 8864 | 5223 | 1.70 | 0.90 |
| seal | 65536 | 140314 | 55967 | 2.51 | 0.90 |
| open | 16 | 256 | 1257 | 0.20 | 0.79 |
| open | 1024 | 2385 | 2323 | 1.03 | 0.90 |
| open | 65536 | 137649 | 58103 | 2.37 | 0.90 |

So it beats the plain Rust versions at every length, and the vector versions up to about 1000 bytes. The crates' vector version of Poly1305 is slower than their own plain one up to about 4000 bytes here; we did not look for the reason, so take the last column as the fair one for short messages. For long messages the cipher is what costs the time, and that needs 32-bit additions, shifts and shuffles of vectors.

Crates: `poly1305` 0.8.0, `chacha20poly1305` 0.10.1 with `chacha20` 0.9.1.

## What got in the way

- Contracts had no numbers of more than 128 bits and no remainder by 2^130 - 5 (D147), and no solver compares such remainders of products (D148).
- Three calls that go on with one sum had sequences of their own, which nothing could connect (D149).
- Two proofs used a solver's luck and failed with other seeds. Both were mended (D149).
- `aead_tag` takes about 40 s to check, most of it for 16 bytes that are read one by one. All blocks together take 50 s, and `tenon build` with both solvers 95 s.
- A wrong version of seal or open takes from 20 s to 6 minutes to refuse (GAPS.md).

## Use from C

```c
uint32_t key[11];      /* 32 bytes of key, then 12 bytes of nonce */
uint32_t work[16];
uint8_t data[LENGTH + 16];      /* the message, then room for the tag */
chacha20_poly1305_seal(data, LENGTH + 16, aad, aad_length, key, work);
if (length < 16 || !chacha20_poly1305_open(data, length, aad, aad_length, key, work)) { /* refused; data is unchanged */ }
```

Use a nonce only once with a key. **Check the length first:** `size` counts the tag, and a received message may be shorter than 16 bytes, which these blocks do not allow. Pass a valid pointer for `aad` even if its length is 0, not NULL. No two regions may overlap. With `poly1305` alone, `tag` may not be part of the message, and a key may be used for one message only. Call these three, not their helpers: only they clear registers and stack.
