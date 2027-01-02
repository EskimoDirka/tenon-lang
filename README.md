# Tenon

Tenon is a typed, verified assembly language for x86-64, written by AI agents for AI agents. You write real machine instructions together with a contract that says what the code must do. The tool proves that the code keeps the contract and stays inside its memory, or refuses it and shows an input that breaks it. It never adds, removes, reorders or replaces an instruction.

Today it is for small, critical routines: parsers, encryption, checksums, arithmetic on big numbers, hot loops, and a first driver. Programs in other languages can call them through C.

**Status: an early research project (v0.1 in progress). Do not rely on it in production.** The language still changes. AI agents wrote the compiler, the contracts, the proofs and these documents. A person sets the goals and the trust rules. No outside expert has audited it.

The name: a tenon is the part of a wood joint cut to fit its slot exactly, so the joint holds without nails.

## Goals, and where they stand

When two goals conflict, the one higher up wins.

| Goal | Today |
|---|---|
| **Soundness:** never accept an unsafe program as safe | The first rule for every change. The checker is tested, reviewed and signed by a second agent, not proven. Reviews have found holes, and there may be more |
| **Control of the machine:** each instruction is the one that was written, with memory safety and a stated level of proof | Done for the 73 instructions that Tenon knows. Others are refused. A proof about the encoded bytes is planned, not built |
| **Agents get programs right,** in few tries and with few tokens | They mostly do, but C and Rust take fewer tokens in our benchmark ([below](#do-agents-write-better-code-in-it)) |
| **Fast feedback:** an answer in under 1 second after an edit | Reached for small blocks. Hard blocks take seconds, the slowest about 2 minutes |
| **Speed:** match or beat Rust on small, critical routines | Reached for some, close for others ([below](#speed)) |

In the long term, agents should be able to build whole applications with Tenon. That is not possible today.

## Example

```tenon
block copy
  in rdi = dst: &mut [u8; n]
  in rsi = src: &[u8; n]
  in rdx = n: u64
  clobber rax, rcx, flags
  stack 0
  give forall i in 0..n: dst[i] == src[i]
{
  xor ecx, ecx
  test rdx, rdx
  je @done
loop @next
  inv rcx < n
  inv forall i in 0..rcx: dst[i] == src[i]
  dec n - rcx
  movzx eax, byte [rsi + rcx]
  mov byte [rdi + rcx], al
  add rcx, 1
  cmp rcx, rdx
  jb @next
@done:
  ret
}
```

`give` is the promise, `inv` is what holds on each pass of the loop, and `dec` is a number that shrinks, so the loop ends. [samples/copy_over.tn](samples/copy_over.tn) is the same copy with one pass too many. Tenon refuses it. Part of its answer:

```json
{"code":"E-BOUNDS","line":16,"text":"movzx eax, byte [rsi + rcx]","message":"this access can leave `src`","example":{"kind":"run","in":{"n":1},"at":{"rcx":1}}}
```

It also suggests a repair that it has checked.

## Try it

You need x86-64 Linux, Rust, Python 3 with pip, curl and unzip. The tests and C programs also need a C compiler and binutils.

```sh
git clone https://github.com/EskimoDirka/tenon-lang && cd tenon-lang
tools/get-z3.sh                 # once: fetch the pinned solver
tools/get-bitwuzla.sh           # once: the second one, for `build`
cargo build --locked --release
target/release/tenon check samples/copy.tn
target/release/tenon check samples/copy_over.tn        # refused, exit status 1
target/release/tenon run samples/copy.tn copy n=5 src=text:hello
target/release/tenon build samples/copy.tn /tmp/copy   # writes copy.s and copy.h for C
cargo test --locked
```

## What is proven, what is only tested

Every block of code gets a level:

| Level | Meaning |
|---|---|
| L0 safe | types, memory bounds, registers, flags and stack use are checked for every input |
| L1 tested | the contract also held on generated inputs, which can be repeated |
| L2 proven | a solver proved the contract for every input, and that the contract allows only one result, except where it says otherwise |
| L3 | reserved: a proof about the encoded bytes. **Not built** |

A timeout or an unknown answer is never a pass.

**Proven (L2), by two independent solvers, Z3 and Bitwuzla.** `tenon build` asks both, `tenon check` only Z3. All of [programs/](programs), proven again by CI on every change:

- [parse_u64](programs/parse_u64.tn) reads a decimal number.
- [mod_add256](programs/mod_add256.tn) adds 256-bit numbers modulo a third.
- [crc32](programs/crc32.tn) is the checksum of zip, gzip and PNG.
- [alloc.tn](programs/alloc.tn) and [heap.tn](programs/heap.tn) are memory allocators: an arena, a pool of 64-byte blocks, and one for blocks of any size.
- [bytes.tn](programs/bytes.tn) is a library that copies, fills, searches, compares and reverses bytes, and inserts one. [bytes_avx2.tn](programs/bytes_avx2.tn) has faster versions of four of them for CPUs with AVX2.
- [chacha20.tn](programs/chacha20.tn) has ChaCha20, Poly1305 and the two combined (RFC 8439): seal encrypts a message and adds a tag, open checks the tag and only then decrypts. No jump or address depends on the key or the message. Each has a second version for CPUs with AVX2. [Seal and open, with figures](evidence/chacha20poly1305/README.md), [the cipher alone](evidence/chacha20/README.md).
- [sha256.tn](programs/sha256.tn) is the hash SHA-256 (FIPS 180-4) for a message of any length, in constant time for each length, with a second version for CPUs with SHA instructions. [How to use it, and figures](evidence/sha256/README.md).
- [list.tn](programs/list.tn) searches and changes linked lists whose links are numbers. [How it is proven, and figures](evidence/lists/README.md).
- [http.tn](programs/http.tn) reads the request line, headers and chunks of HTTP/1.1 and decides how long the body is, for callers in C. [How to use it, and figures](evidence/http/README.md).

**Proven only if something about a device holds:** [com1.tn](programs/com1.tn) is a driver for the first serial port of a PC. It sets the port up and sends bytes, without an operating system and without interrupts. It does not receive.

- Proven by both solvers: which bytes go to which port, that no byte is lost, doubled or swapped on the way there, that the code asks the chip before each byte, and that it stops after the number of tries it was given.
- Assumed: that the port leads to a 16550 chip or one like it, that the settings mean what its manual says, and that the chip sends what it accepted. Three sentences in the code say so. Every report repeats them and says `L2-if` instead of `L2`. The order in which different ports are set up is not proven either, only reviewed. A second agent compared the code with the manual and signed it.
- Tested on a PC emulated by QEMU, where 275 bytes arrived as sent. **Not tried on a real serial port.**

**What such a proof rests on.** It is only as good as the parts below, and they are tested, **not proven**:

- Our model of the instructions. The tests compare it with real processors, and have passed on Intel and on AMD.
- Our encoder. The tests compare it with `iced-x86` and `objdump`.
- Our checker, about 16,000 lines of Rust with the rest of the tool. Both solvers get their questions from it, so a mistake there can fool both. We plant bugs in it on purpose to see that the tests notice, and a second agent must review and sign each change to it. These reviews have found real holes that the tests had missed.
- The solvers, the Rust compiler, the assembler and linker, the operating system and the CPU.
- The caller. C code that calls a block must pass valid memory and keep every `need` line. Nothing checks that.

A proof also cannot tell that a contract asks for the wrong thing. Tenon refuses contracts that contradict themselves or allow two results, and lets other agents attack them. That lowers the risk and does not remove it. The full list of trusted parts is in [DECISIONS.md](DECISIONS.md#trusted-base).

## Speed

The goal is to match or beat Rust on small, critical routines. Measured, not proven, and mixed. The time of Tenon divided by the time of Rust, so below 1 Tenon is faster. All in this table are from one Intel machine:

| Routine | Compared with | Tenon / Rust |
|---|---|---|
| Reading the head of an HTTP request | `httparse` | 0.93 to 1.28 |
| ChaCha20-Poly1305, AVX2 | the crates with AVX2 | 0.17 to 0.76 up to 4 KB, 1.00 to 1.01 at 64 KB |
| ChaCha20 alone, AVX2 | `chacha20` with AVX2 | 0.94 to 1.15 up to 256 bytes, 0.96 to 1.04 above |
| SHA-256, SHA instructions | `sha2` with SHA instructions | 0.98 to 1.07 up to 64 bytes, 1.04 to 1.09 above |
| Searching a linked list | safe Rust with the same arrays | 0.68 to 1.05 |
| Adding at the front of a list | the same | 1.33 to 1.46 |

[HTTP](evidence/http/README.md), [ChaCha20-Poly1305](evidence/chacha20poly1305/README.md) and [SHA-256](evidence/sha256/README.md) have the details, also for CPUs without these instructions. [Lists](evidence/lists/README.md) are far slower than in Rust when a node goes into the middle, because the proof needs numbers in memory that all move. Ghost regions, arrays that only the proof sees, [remove that](evidence/ghosts/README.md): 3.0 ns as in Rust, for lists of 10 and of 1000. The library does not use them yet. The byte routines, on one Intel and one AMD machine:

- At 16 KiB the portable byte search takes up to 6 times as long as Rust's `memchr`. With AVX2 it takes 0.93–1.2 times as long on Intel and 1.33–1.76 times as long on AMD.
- On the Ryzen 5 7600X, AVX2 speeds up Tenon's 1000-byte copy by 1.38–1.79× and fill by 1.80–1.99×. At 16 KiB both versions take about as long as Rust.

The method and all numbers of the byte routines are in [evidence/speed/](evidence/speed/README.md).

## Do agents write better code in it?

On success, not shown so far. In our benchmark of small tasks, agents got 45 of 48 right in Tenon. In C and Rust they got 32 of 32 right, with far fewer tokens, but nothing proves those results. Against [Zero](https://github.com/vercel-labs/zerolang), the closest project, there was no clear difference when Zero proves only memory safety. When both had to prove the whole result, agents did better in Tenon, in a small test with Zero's experimental prover. We wrote the tasks and both guides ourselves. See [evidence/milestone4/](evidence/milestone4/README.md).

A feature that is only there for speed goes in only if agents do not find everyday Tenon harder with it. So each group of new instructions had a test of its own. In two of them, for vector arithmetic and for the SHA instructions, agents wrote 60 of 60 programs right each time. In the one after them, for ghost regions, it was 24 of 24, and the new feature took fewer attempts than the old way. These tests are small, and compare Tenon only with itself. Two features for shorter contracts, definitions with parameters and definitions that blocks share, did no harm but saved no tokens. See [evidence/speed/](evidence/speed/README.md#does-rep-make-everyday-tenon-harder-to-write).

## Known gaps

The main ones. [GAPS.md](GAPS.md) lists every gap we know, with the plan for it.

- Whole applications are not possible yet: there are no threads, recursion or floating point, and no way to call the operating system. Linked structures work with numbers as links, not with pointers in memory. The only device is the serial port of a PC.
- Tenon reports use after free where an allocator's contract says which memory is in use, but not a pointer kept until its block was handed out again. The allocator for blocks of any size looks for room from the start each time, so with many blocks it is much slower than `malloc`.
- 73 instructions: 45 for whole numbers, jumps and calls, 2 for a device, 5 for vectors of 16 bytes, 14 for vectors of 32 bytes (AVX2), and 7 for SHA-256. Vectors can be searched, compared, shuffled and added, but not multiplied.
- Some correct programs are refused, because the solver runs out of steps.
- Small blocks take under a second to check. Hard ones take 5 to 40 seconds, and the slowest, one step of SHA-256, about 2 minutes. Some wrong versions take minutes too, and a few had no answer after 15.
- `secret` keeps chosen data out of jumps and addresses. It does not cover speculation or power use, and it relies on the CPU for equal instruction timing.

If Tenon accepts a program that breaks its contract or its memory bounds, that is the most serious kind of bug. Please report it with the program and the input.

## Documents

- [REFERENCE.md](REFERENCE.md): the short reference that agents start with, printed by `tenon help`
- [SPEC.md](SPEC.md): every rule, and the source of truth
- [DECISIONS.md](DECISIONS.md): what was chosen, why, and what is trusted
- [GAPS.md](GAPS.md): known gaps, each with its fix or the reason it is accepted
- [bench/](bench/README.md): the agent benchmark
- [evidence/](evidence/README.md): results, programs that agents wrote, and scripts from the design stage, which are not the checker
- `samples/`: programs to accept and to reject

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE.md) or [MIT](LICENSE-MIT.md), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Tenon by you, as defined in the Apache 2.0 license, shall be dual licensed as above, without any additional terms or conditions.

The solvers are not part of this repository. The scripts in `tools/` download them, and they have licenses of their own.
