# Tenon language reference, v0.1 draft

Status: DRAFT. This file is the source of truth: when code and SPEC.md disagree, that is a bug in one of them. The syntax is text: JSON and a stored graph were tried and gained nothing that counts (DECISIONS D47).

**This build** (milestone 5) has everything below. Trusted blocks can use one device so far, the first serial port of a PC (section 10).

Tenon is assembly for x86-64 with contracts. You write real instructions. The tool checks them and never adds, removes, reorders or replaces one.

```text
tenon help [SECTION|vectors|pointers|CODE]   the short reference (REFERENCE.md), a section of this file, or an error code, as plain text
tenon fmt FILE                          give the file its canonical spelling (section 9)
tenon check FILE [BLOCK...] [--seed N] [--stats]   check every block, or only these; print one JSON report
tenon serve [--stop]                    remember solver answers in the background, or stop doing so
tenon build FILE OUT                    prove every block with two solvers, then write OUT.s and OUT.h for C (section 8)
tenon run FILE BLOCK NAME=VALUE...      run a checked block on this CPU: n=5 src=text:hello or src=0x68656c6c6f
tenon run FILE BLOCK --trace NAME=VALUE...   step through any block on the model, accepted or not
tenon known FILE LINE                   what the checker knows just before this line
tenon list FILE BLOCK                   show the exact bytes of each instruction
tenon read FILE [BLOCK [--header]]      text and fingerprints, without checking
tenon edit FILE BLOCK WHO --base REV|new [--uses NAME=CREV,...] [--why TEXT]   new block text on standard input
tenon repair FILE BLOCK N WHO --base REV [--why TEXT]   apply the N-th repair of the block's report
tenon remove FILE BLOCK WHO --base REV --why TEXT
tenon review FILE                       open proposals and challenges
tenon approve|reject|dismiss FILE N --id KEYFILE --why TEXT
tenon challenge FILE BLOCK WHO --why TEXT NAME=VALUE... [--result NAME=VALUE... | --code FILE]
tenon key new KEYFILE                   make a key, print its public part
tenon key issue ISSUERFILE NAME PUBLIC  issuer only: certify that NAME has this key
tenon key accept KEYFILE NAME CERT ISSUER
tenon key renew FILE                    let the log of FILE name a new issuer
tenon trusted LOG [propose|approve PRINT --id KEYFILE --why TEXT]   reviews of Tenon's own trusted code
```

`WHO` is `--id KEYFILE`, or `--as NAME` where there is no `tenon.trust` file (section 9). Section 9 covers `read` to `dismiss`, `key` and `trusted`, section 7 covers `challenge`. In `NAME=VALUE`, `NAME` is one of the block's own names. A region is given whole, lowest address first; `0x` is an empty one.

Exit status: 0 accepted, 1 rejected or failed, 2 bad usage. In `run`, a `&mut` region you do not give starts as zeros; `model_agrees` compares the CPU with Tenon's own model and is `null` when the regions total over 2048 bytes.

**Fast checks after an edit:** `tenon serve` starts a server in the background and returns. It prints `"started":false` if one was running. It keeps the answers of the solver in memory, and `check`, `edit`, `repair` and `approve` ask it by themselves. A question is remembered by its whole text, so a report is the same with and without a server, except that `assumed` then lists `tenon-serve`. The answer of `edit`, `repair` and `approve` has an `assumed` for it too. `--stats` shows how many answers were `remembered`. `build`, `run` and `challenge` never ask it. Each build of Tenon, each Z3 file and each user has a server of its own, in `/tmp/tenon-UID` or in the directory that `TENON_RUN` names, which must be closed to all others. It ends with `tenon serve --stop`, or after 4 hours without a question.

**To find out why a block fails:** `run --trace` lists what each step changed (the first and last 60 steps) and stops at the first broken rule. `known` lists, for each way to reach the line, what registers and memory hold and which facts are proved or assumed there. There `load0` is the first value read from memory, `rcx@next` is `rcx` at the head of `loop @next`, `&src + 1` is a pointer, and `copy.dst@25` is what the call on line 25 left in `copy`'s `dst`.

## 1. A block

A program is a list of blocks with one empty line between them. There are no comments. A block is the unit of checking, editing and calling.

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

Header lines come in this order. `assume`, `in`, `out`, `cpu`, `use`, `def`, `live`, `need`, `seq`, `give`, `loose`, `secret`, `reveal`, `wipe` may be absent, and all but `cpu` and `wipe` may repeat; `clobber`, `stack` and at least one `give` are required.

| Line | Meaning |
|---|---|
| `assume "TEXT"` | Only in a `trusted block`: what it takes for granted about a device (section 10). |
| `in REG = name: TYPE` | `name` is the value of REG **on entry**. It never changes, even if REG does. Any order; a type may use a name declared on a later `in` line. |
| `out REG = name: TYPE` | `name` is the value of REG at `ret`. |
| `clobber REGS, flags` | Exactly the registers whose final value may differ from entry and which are not `out`. Comma-separated, 64-bit names even if only `eax` or `al` is written: `clobber rax, rcx, flags`. An input register you leave unchanged is not listed. `clobber none` if empty. Order: rax, rcx, rdx, rbx, rbp, rsi, rdi, r8 to r15, flags. |
| `stack N` | Exactly the most bytes used below the entry `rsp`: 8 for each value pushed, and for each call 8 plus the callee's `stack`. |
| `cpu avx2` | Only a CPU with AVX2 can run this block (section 16). `cpu sha`: only one with the SHA instructions (section 17). |
| `use NAME` | This block may use the definitions of the set `defs NAME` of this file (section 6). |
| `def name = EXPR` | Shorthand usable in contract lines. Memory inside a `def` means memory on entry. It may use `in` names and earlier `def` names. |
| `def name(a, b) = EXPR` | The same with parameters: `name(x, y)` means EXPR with `x` and `y` in place of `a` and `b`, in brackets. Section 6. |
| `live NAME[i]: EXPR` | Element `i` of this region may be touched only while the line is true (section 15). |
| `need EXPR` | Must be true on entry. The caller proves it. |
| `seq s[0] = FIRST, s[k + 1] = STEP, k < END` | Names the sequence of numbers `s[0]` to `s[END]` for contract lines (section 6). |
| `give EXPR` | True at every `ret`. This block proves it. |
| `loose NAME` or `loose NAME[a..b]` | This output is deliberately not fixed by the contract: an `out`, a `&mut` region, or its elements `a` to `b - 1`. The range may use entry and `out` names and `def`s, not `REGION[...]`. A line that frees nothing, because `give` fixes the value anyway, is `C-LOOSE`. Needs approval (section 9). |
| `secret NAME` | The value of this `in` name, or for a region its contents, must not show in the running time (section 7). |
| `reveal NAME` | An `out` or a `&mut` region that callers may treat as public at `ret`, although secrets went into it (section 7). Needs approval (section 9). |
| `wipe` | At every `ret`, nothing secret is left in `clobber` registers, in the flags, or in stack space that the block used (section 7). |

The body holds one instruction or label per line. The last instruction is `ret` or `jmp`. Unreachable code and unused labels are errors.

## 2. Registers and values

- Body code uses machine register names: `rax`/`eax`/`ax`/`al`, and so on. The name gives the width. `ah bh ch dh` do not exist here.
- Value types: `u8 u16 u32 u64`, on a register of the same width. `in dl = want: u8` says nothing about the rest of `rdx`; reading `rdx` is then `E-JUNK`.
- A register not listed in `in` holds junk. Reading junk is an error. `xor eax, eax` (any register with itself) is allowed and gives 0.
- Where paths meet at a label, a register is known only if it is known on every way in.
- Writing a 32-bit register zeroes the upper 32 bits. Writing 8 or 16 bits leaves the rest as it was.
- `rsp` changes only through `push`, `pop`, `call`, `ret`, and cannot be named. Everything pushed is popped before `ret`, on every path. Paths that meet at a label, and every pass through a loop, have the same number of values pushed. Otherwise `E-STACK`.
- `push` may save anything, junk and pointers too; `pop` gives back exactly what was pushed. So `push rbx` ... `pop rbx` keeps `rbx` out of `clobber`. The caller's stack cannot be read.
- Everything not listed in `clobber` or `out` keeps its entry value.

## 3. Memory

A **region** is a range of bytes this block may touch. Regions come only from pointer inputs:

| Type | Permission |
|---|---|
| `&[T; len]` | read only, shared; may overlap other `&` regions |
| `&mut [T; len]` | read and write; overlaps no other region, no code, no stack |

`T` is `u8 u16 u32 u64` (little-endian; any alignment). `len` is an entry name or a number, counted in elements.

- A pointer register is (region, byte offset). `add`, `sub` and `lea` with an integer move the offset and keep the region; the pointer is the first operand. After `add` and `sub` the flags are unknown. An offset may leave the region as long as no access happens there.
- Address forms: `[base]`, `[base + d]`, `[base + index]`, `[base + index*s + d]`, with `s` 2, 4 or 8. `base` is a pointer and comes first, `index` a 64-bit integer, `d` a number from 1 to 2^31 - 1.
- Always write the size: `byte`, `word`, `dword`, `qword`.
- **Bounds rule.** An access of `s` bytes at offset `off` in a region of `B` bytes is legal only if `s <= B` and `off <= B - s`. This is proved for every input. There is no hidden run-time check.
- The register of a region cannot be named in a contract line, compared, stored to memory, or made from an integer. A `u64` loaded from memory is an integer, not a pointer.
- An empty region (`len` 0) allows no access; its pointer may hold any value.

- A region is at most 2^56 bytes long, which is more than an x86-64 program can address. So `n + 1` cannot overflow when `n` is the length of a region, and an index is never `MAX`. A number that is no length has no such limit. The report lists this under `assumed`.

A block can also return a pointer into one of its regions, or take one back: section 15.

Callers guarantee that a region is mapped, does not wrap around the address space, and is not changed by anyone else during the call.

## 4. Instructions

These 44, the six of section 14, the seven of section 16 and the seven of section 17 (SHA-256, `tenon help sha`) are all there are; anything else is `E-INSTR`. Destination first. At most one memory operand. `r` register, `m` memory, `i` constant. Two-operand forms use equal widths, except where noted.

| Instruction | Forms | Flags afterwards |
|---|---|---|
| `mov` | r,r · r,m · m,r · r,i · m,i | unchanged |
| `movzx` | r32, r8/m8/r16/m16 | unchanged |
| `lea` | r64, address (also on integers: `lea rax, [rdi + rdi*4 + 7]`) | unchanged |
| `bswap` | r32 or r64 | unchanged |
| `push` `pop` | r64 | unchanged |
| `add` `sub` `cmp` | r,r · r,m · m,r · r,i · m,i | cf zf sf of |
| `adc` `sbb` | r,r · r,m · r,i | read cf; set cf zf sf of |
| `neg` | r | cf zf sf of |
| `and` `or` `xor` `test` | r,r · r,m · m,r · r,i · m,i (`test`: no r,m) | zf sf; cf = of = 0 |
| `not` | r | unchanged |
| `imul` | r64,r64 · r64,m64 | cf of; zf sf unknown |
| `mul` | r64: `mul rdi` puts `rax * rdi` in rdx:rax, high half in rdx | cf of; zf sf unknown |
| `div` | r64: `div rsi` divides `rax` by `rsi`, unsigned: quotient in rax, remainder in rdx. `rdx` must be 0 before, and the divisor not 0, else `E-DIV` | unknown |
| `shl` `shr` `sar` | r, constant 1..width-1 | cf zf sf; of unknown |
| `rol` `ror` | r, constant 1..width-1 | cf; zf sf unchanged; of unknown |
| `cmove` `cmovne` `cmovb` `cmovae` | r64,r64 | unchanged |
| `rep movsb` `rep stosb` | none; registers are fixed, see below | unchanged |
| `jmp` `je` `jne` `jb` `jae` `jbe` `ja` `jl` `jge` `jle` `jg` | label | unchanged |
| `call` | block name | unknown |
| `ret` | none | unchanged |

- `jb jae jbe ja` compare unsigned; `jl jge jle jg` signed. Reading an unknown flag is `E-FLAG`.
- The flags are unknown on entry, so set them before the first `adc` or `sbb`.
- Constants are sign-extended from 32 bits, except `mov r64, i`, which takes any 64-bit value. Write a constant as an unsigned number of the operand's width; in 32- and 64-bit forms, write the last 32768 values as -32768 to -1.
- Each line encodes to exactly one instruction with one fixed encoding: the shortest form in the encoder table. Jump sizes are chosen shortest-first by a fixed rule and shown in the listing.
- `rep movsb` copies `rcx` bytes from `[rsi]` to `[rdi]`. `rep stosb` sets `rcx` bytes at `[rdi]` to `al`. Afterwards `rdi`, and for the copy `rsi`, have moved up by that many bytes, and `rcx` is 0; list all three in `clobber`. All the bytes must lie in the regions, and the bytes read may not overlap the bytes written, else `E-BOUNDS`. With `rcx` = 0 nothing is touched. No `inv` is needed: afterwards each byte written is known. They are the fastest way to copy or fill from about 1000 bytes on. They need the direction flag clear, as the C ABI promises, and the report then lists `direction-flag-clear` under `assumed`.
- `div` takes 64-bit registers only. Clear `rdx` before each one, as `xor edx, edx`: the remainder of the last is in it. It is slower than all other instructions here, and its time can depend on the numbers, so a secret in it is `E-SECRET`. To divide by a power of 2, use `shr` and `and`.
- There is no signed division, no other string instruction, no float instruction, no macro. Vector instructions, and `bsf`, are in section 14 (`tenon help vectors`).

## 5. Control flow

- `@name:` is a label. Jumps to it go **forward** only.
- `loop @name` starts a loop. It emits nothing. Its last jump back to `@name` ends the loop's range. Only code inside that range may jump back to it, and nothing may jump into the middle of a loop from outside.
- After `loop` come `inv EXPR` lines (one or more) and exactly one `dec EXPR`.
  - `inv` must be true each time control reaches the loop head, including the first. Each `inv` may rely on the ones above it.
  - `dec` must get strictly smaller (unsigned) on every jump back. That proves the loop ends.
- In `inv` and `dec`, a register name means its current value.
- At the loop head the checker forgets registers and regions that the loop writes, itself or through a call, and pushed values that it pops and replaces. It remembers the rest. Do not restate unchanged facts such as `rdi`. Do state everything you need about what the loop changes, including the part of a region already written. `old` values are never forgotten.
- The flags are unknown at a loop head.
- A pointer register cannot be named in `inv`, so walk memory with an index: keep `rdi` fixed and use `[rdi + rcx]`. If a loop moves a pointer, its offset is forgotten.
- `inv` holds at the head, so for a loop entered only when `n > 0`, write `rcx < n`, not `rcx <= n`.

## 6. Contract expressions

```text
EXPR  = forall x in A..B: EXPR | exists x in A..B: OR | if OR then EXPR else EXPR | OR [=> EXPR]        both cover A <= x < B
OR    = AND {|| AND}      AND = CMP {&& CMP}      CMP = ! CMP | BITS [== != < <= > >= BITS]
BITS  = SUM {& SUM} | SUM {"|" SUM} | SUM {^ SUM} | SUM {>> SUM}
SUM   = MUL {+ - MUL}     MUL = ATOM {* / % ATOM}
ATOM  = number | MAX | name | register | REGION[BITS] | old REGION[BITS] | REGION[NUM..NUM] | SEQUENCE[BITS] | name(BITS, ..) | ( EXPR )
```

- All values are unsigned 64-bit. Smaller values are zero-extended. `MAX` is 2^64 - 1.
- `dst[i]` is element `i` now (at `ret` in a `give`). `old dst[i]` is element `i` on entry. `old` on a read-only region is an error; it cannot change.
- **Contracts may not overflow.** `+`, `-`, `*` must not wrap, the right side of `/` and `%` must not be 0, and an index must be in range, for every input. Otherwise `C-UNDEF`. The right side of `=>` and `&&` is judged assuming the left side; the right side of `||` assuming the left is false; a `forall` body assuming its range. So `n > 0 && buf[n - 1] == 0` is fine and `buf[n - 1] == 0` alone is not.
- Each `need`, `give` and `inv` line may rely on the lines of its kind above it, and `give` on `need`. Put `give r <= n` before `give forall i in 0..r: ...`.
- `forall` may only start a line, or follow `=>` or another `forall ..:`. It cannot sit under `!`, `&&`, `||`, in an `if` or in a `def`. `forall` and `if` run to the end of the line, so inside another expression they stand in brackets.
- **Some element.** `exists x in A..B: EXPR` says that at least one element is as EXPR says. It stands where `forall` may, but not under a `forall`, and has no `forall` or `exists` inside. To show it, the solver tries the indices that the code used, so stop at the element that you mean. "The buffers differ" is `r == 0 => exists i in 0..n: a[i] != b[i]`.
- **Division.** `a / b` is rounded down and `a % b` is the remainder.
- `old` is allowed only in `give`, `inv` and `dec`.
- Register names are allowed only in `inv` and `dec`, and only when the register holds a known integer.
- **Bits.** `&`, `|`, `^` bind weaker than `+` and stronger than `==`. Two different ones, or one and `>>`, need brackets. `a >> b` needs `b < 64`. There is no `<<` and no `~`: write `x * 8` and `x ^ MAX`.
- **Choice.** `if C then A else B`: both are numbers, or both true or false. Each side is judged assuming that it is chosen.
- **Names with parameters.** After `def blank(c) = c == 32 || c == 9`, write `give forall k in 0..r: blank(b[k])` and `give r < n => !blank(b[r])`. A use means the text with its arguments put in, so what an argument reads, and whether it makes sense, is judged where it stands: `r < n =>` protects `b[r]`. Parameters and arguments are numbers; the result is a number or true or false. EXPR must use every parameter, and has no `forall`. It may read a `&` region, but not a `&mut` one: hand the element over, `f(d[i])` or `f(old d[i])`. With every `def` written out, a line has at most 4000 names, numbers and operators.
- **Wide numbers.** `a[0..4]` is elements 0 to 3 of a `u64` region as one 256-bit number, element 0 lowest. Regions of smaller elements work too, `m[0..16]` on `u8`. The range covers 16 to 256 bytes, in steps of 8, and its length is written out: `m[16 * k..16 * k + 16]`. A constant from 2^64 on is written in hexadecimal, `0x` and up to 512 digits. Wide numbers take `+`, `-`, `*`, `&`, comparisons, `if` and `def`, also together with ordinary ones. `+` and `*` never overflow here, since the result is as long as it needs to be; `-` must not go below zero. No result may be longer than 64 times 64 bits, where `*` adds the lengths of both sides, `+` is one longer than the longer side and `&` as long as the shorter.
- **Remainders of wide numbers.** `x % P` for a P from 2^64 on that is written out, or a `def` of such a number: a power of two, or 2^k - c with c below 2^64 for k >= 128 and below 2^32 for a smaller k. That covers 2^130 - 5, 2^255 - 19 and `% 0x100000000000000000000000000000000` for "the low 128 bits". There is no `/` for wide numbers. The checker compares two remainders by the same P with exact algebra: each side is written as a sum of products, whatever the order of the code. Say what a loop holds as a remainder, `inv (r8 + r9 * 0x10000000000000000) % p == a[r15]`, and bound its highest register in another line. A claim that needs more than two different remainders of other kinds is mostly `E-UNKNOWN`.
- **Sequences** say what a loop computes. `seq crc[0] = 0xffffffff, crc[k + 1] = STEP, k < 8 * n` defines `crc[0]` to `crc[8 * n]`; any other index is `C-UNDEF`. FIRST and END use entry values, `def`s and earlier sequences. STEP may also use `k` and its own elements up to `crc[k]`: `crc[E]` there needs `E <= k`, so guard the first ones, `if k == 0 then 1 else f[k] ^ f[k - 1]`. So one sequence can hold a state of several words, `s[4 * round + word]`. Elements can be wide numbers: `seq a[0] = 0, a[k + 1] = (a[k] + m[16 * k..16 * k + 16]) * r % p, k < n`. Such a step ends with `% P`, so that its elements do not grow. Memory in them means memory on entry. STEP must be defined for every `k < END` **whatever numbers its own elements are**, so bound a sum in the step itself: `(s[k] & 0xffffffff) + d[k]`. Use a sequence in `give`, `inv` and `dec`: `inv rax == crc[8 * rcx]`. The solver looks at an element and up to 8 steps before it, so one pass of a loop may take 8 steps, or 8 rounds of a state where each word follows from words of the round before. For a longer way, say what holds all along it: `forall k in i..e + 1: x[k] == 2` is proven by induction, each element from the ones before, if every step follows from what is known about its place, such as a callee's `forall k in i..e: b[k] == 32`. The same way goes `forall k in 0..64: near[k] == words[64 * j + k]`, if both take the same steps there: a routine for one part of a message counts from 0, and its caller says with this line which part it was. As everywhere, what comes before the first place has to be known: if the steps look back further than the range, say first that those elements are equal. A callee's promise about a sequence of its own counts for yours, if yours begins with the same number, reaches as far and takes the same step: write STEP as the callee does, with the arguments in place of its inputs, as in `tests/programs/called_sums.tn`. So a sum goes on through several calls: `seq rest[0] = first[h], rest[k + 1] = ...`.
- **Sums of bits** in a sequence, as in CRC-32, are compared by exact algebra too, where a solver would run out of steps: `^`, `>>`, masks, a bit times a constant, `0 - (x & 1)`, and `if x & 1 == 1` with two constants. So code may take many bits at once from tables, and the contract still says one bit at a time. Say what is in a table bit by bit, each bit of its index with its constant, and with the range as it is read: `need forall i in 16..32: t[i] == (i & 1) * 0x77073096 ^ ((i >> 1) & 1) * 0xee0e612c ^ ...`. Say of a register that holds a smaller number how large it can be: `inv rax <= 0xffffffff`. At most eight steps of the sequence are looked at, and each claim must be about one element.

**Definitions for several blocks.** A set stands above the blocks. It is a line `defs NAME`, then its `def` lines, then an empty line; a block that says `use NAME` may use them like its own:

```tenon
defs words
  def low(w) = w & 0xffffffff
  def plus(v, w) = low(low(v) + low(w))

block add_words
  in edi = a: u32
  in esi = b: u32
  out eax = r: u32
  clobber flags
  stack 0
  use words
  give r == plus(a, b)
{
  mov eax, edi
  add eax, esi
  ret
}
```

Lines in a set use only their parameters and earlier lines of the same set, no names or registers of a block; what depends on a block's inputs goes in as an argument, or stays a `def` of the block. Names of parameters are free: they may be the same as names of the block. All other names must differ, in the block and in all sets that it uses. A block gets only the lines that it needs, and a `use` line that brings none is an error. A message about a shared line shows the block's `use` line.

## 7. What gets checked

Every block gets a level. A level is granted only when every obligation below it is proved.

| Level | Granted when |
|---|---|
| none (`null`) | Something in L0 failed. The block cannot be built or run. |
| L0 safe | Types, bounds, permissions, clobbers, flags, stack and callee requirements all check. |
| L1 tested | L0, and every `give` held on small and generated inputs, including the numbers written in the header and their neighbours, run on the instruction model. The report gives the seed and the count, which must be at least 10 unless the block has no inputs. If fewer come up, as with a table whose contents a `need` line gives, the solver names more. A run that does not end within the step limit is `unfinished` and also prevents L1. |
| L2 proven | L0, and every `inv`, `dec`, `give` and callee `need` is proved by the solver, the contract passes checks 1 to 3 below, and its header is approved and not under challenge. |
| L3 | Reserved. L2 plus the encoded bytes checked against the instruction model. |

- L0 does not promise that the block ends or gives the right answer.
- **L0 uses only facts that do not mention memory contents.** If safety depends on a value read from memory, compare it in code. A `need`, `inv` or callee `give` that mentions `REGION[...]` is ignored for L0, all of it: write `need n > 0` and `need d[0] == 0` as two lines, not one with `&&`. An `inv` without `REGION[...]` is itself part of L0.
- The solver has a fixed step budget, not a time limit. Running out is `E-UNKNOWN`, never a pass. As a backstop, a solver is given up after 120 s of its own processor time for one question; how busy the machine is does not count.
- `check` uses one solver, Z3. `build` puts every question to a second one too, Bitwuzla, which shares no code with it. If their answers differ, or one has none, the result is `E-UNKNOWN`. The report names those used in `solvers`. An L2 from `check` is good for working; what you ship comes from `build`.

**Contract checks**, run on every block before L2:

1. **Possible.** Some input satisfies all `need` lines, else `C-VACUOUS` and the block is rejected.
2. **Defined.** No contract line can overflow or index out of range, else `C-UNDEF`.
3. **Strong.** If two different results satisfy the contract for the same input, it is too weak: `C-WEAK`, with both results shown. "Result" means every `out` and every byte of every `&mut` region. Deliberate freedom is declared with `loose`. An element is free only if both results put it in a `loose` range. An element may be defined by the elements before it, in a region of any length: `n > 0 => d[0] == a` and `forall i in 1..n: d[i] == d[i - 1] ^ b[i]`. The check goes from the first element to the last, so a rule from the last to the first, `d[i] == d[i + 1]`, is refused as not proven. If the contract is still strong without one of the `loose` lines, that line must go: `C-LOOSE`.
4. **Mutation.** The tool breaks the code in small ways (`code`), and changes single bits of correct results (`result`), then sees whether safety rules or `give` lines notice; `inv` and `dec` are ignored. The report counts each as `caught`, `same` (no difference on the inputs tried), `loose` (differs only where `loose` allows) or `missed`, with an example of what got through. If the strength of a contract is unknown, `missed` above 0 is `C-MUTANT`.
5. **Challenge.** Another agent, given only the task text and the header (`tenon read FILE BLOCK --header`), looks for something the contract gets wrong and submits one input with `tenon challenge`:
   - with `--code FILE`: a block with the same header that reaches L2 but gives a wrong result on this input;
   - with `--result`: a wrong final value for every `out` and `&mut` region that the contract accepts;
   - with neither: the `need` lines refuse this input, though the task allows it.

   Give every input in all three cases. Example, for a contract that returns `n` where the task wants `MAX`:

   ```text
   tenon challenge prog.tn find --as eve --why "must return MAX when absent" n=1 want=5 buf=0x00 --result r=1
   {"v":1,"ok":true,"stands":true,"challenge":9,"claim":{"kind":"accepted-result",...}}
   ```

   The tool confirms these facts (`"stands":true`); that they are *wrong for the task* is the challenger's claim, stated in `--why`. A confirmed challenge is logged, and the block reports `C-CHALLENGED` and stays below L2 until its header changes or an agent who neither wrote the block nor raised the challenge dismisses it.

**Secrets.** Where a header says `secret NAME`, nothing computed from it may decide a jump, an address, or an argument that a callee does not call `secret` too; otherwise `E-SECRET`, and the block gets no level. Use `cmov`, masks and `adc`/`sbb` in place of jumps. The check follows whole registers and whole regions: a region that got one secret byte is secret from then on, and so is everything that a callee returns or writes after it got a secret. `xor r, r` clears. `rep stosb` of a secret byte is refused, because Intel takes it off its list; store such bytes in a loop. That the instructions of section 4 take the same time for all values is assumed, and listed as `timing-independent-of-values`. Intel's guidance promises it for the instructions on its list, on Core CPUs from Ice Lake on only with the mode DOITM switched on, which the operating system does. Speculation and power use are not covered.

`reveal NAME` makes a result public for callers: whether a tag matched, or the encrypted bytes. Within the block itself it stays secret, so put the comparison in a block of its own and jump in its caller. It covers a whole region, also bytes that the block did not write. A caller can rely on it for a region only where both headers give it the same type with the length as a number, since otherwise the callee may have got a part. The tool cannot tell whether a secret can be worked out from the result; that is why another agent must approve the line.

```tenon
block same_u64
  in rdi = x: u64
  in rsi = y: u64
  out rax = r: u64
  clobber rcx, flags
  stack 0
  give r == (if x == y then 1 else 0)
  secret x
  reveal r
  wipe
{
  xor eax, eax
  xor ecx, ecx
  cmp rdi, rsi
  mov ecx, 1
  cmove rax, rcx
  xor ecx, ecx
  ret
}
```

`wipe` asks that no secret stays behind: at every `ret`, each `clobber` register, the flags, and each stack slot that the block used hold nothing computed from a `secret`, else `E-SECRET`. Results may, and so may registers that the caller gets back unchanged. Each `out` must be a `u64`, so that `give` speaks of the whole register. A value stays in its slot after `pop`: push 0 over it. What a register held on entry counts as secret too, unless it is a 64-bit input, since the caller may keep a secret there. So set each `clobber` register on every way to `ret`. After a `call` of a block without `wipe`, all that its header lists in `clobber`, and its stack space, counts as secret again: clear it after the call. Regions are not covered: say in `give` what a scratch region holds at the end. Neither is what the operating system copies when it interrupts the code.

Checks 1 to 4 cannot tell that a strong contract asks for the wrong thing. Only check 5 and task examples address that.

## 8. Calls

`call name` calls a block of the same file, with registers as they stand. The callee may come before or after. The checker uses only the callee's header, never its body. Before the call:

- each `in` register of the callee holds what its type asks for: a pointer for a region (else `E-PTR`), a known value (else `E-JUNK`);
- each region passed fits: offset plus length stays inside the caller's region, counted in bytes, so 8 elements of `[u8; 8]` may be passed as `[u64; 1]`. An empty region may point anywhere;
- a `&mut` region comes from a `&mut` region (else `E-WRITE`) and shares no byte with any other region passed;
- a `ptr` of the callee leads into the region that the callee gets under that name, to the start of an element (else `E-CALL`; another region or a number is `E-PTR`), or is null;
- the callee's `need` lines hold, with its names standing for the values passed;
- the callee exists and does not lead back to this block. Recursion is not allowed.

A failure without a code above is `E-CALL`. Afterwards:

- the callee's `out` registers and `give` lines are known. A `ptr` it returns leads into your region, at the place where the part you passed begins plus `p` elements. The callee's `old d[i]` means just before this call;
- its `clobber` registers are junk and the flags are unknown, even if it does not list `flags`. Its other registers are as before;
- the bytes passed as `&mut` are known only through its `give` lines. All other memory is unchanged: say nothing about it.

A callee's `clobber` registers and `flags` belong in the caller's `clobber`, unless the caller saves them or uses them as `out`. The caller's `stack` is what it has pushed, plus 8, plus the callee's `stack`. So one `call` to a block with `stack 0` needs `stack 8`.

**A block's level is never above that of the blocks it calls.** The report names those that hold it back in `held_back_by`. If the caller's own safety relies on a callee's `give`, the callee must be L2, else the caller's level is `null`. For L0, a callee's `give` counts only if neither it nor any `need` of that callee mentions `REGION[...]`, because L0 does not check such a `need`.

### Calls from C

`tenon build prog.tn out` writes `out.s` and `out.h`, only if every block is L2 with both solvers; otherwise it removes older ones. Before anything is written, a decoder that shares no code with the encoder reads the bytes back and compares them with the program; `tenon list` and `tenon run` do the same. `out.s` holds the exact bytes of `tenon list`, block after block; assemble it with `cc -c out.s`. `out.h` holds the C declarations, each with the block's header as a comment. **C does not check that header.** The caller must keep every `need`, pass regions as long as it says, and let no `&mut` region share a byte with another.

A `ptr` is a C pointer, `NULL` for null. A result has no `const`, as with `strchr`, even if the region is `&`.

C can call a block whose inputs are in `rdi`, `rsi`, `rdx`, `rcx`, `r8`, `r9`, in this order and without gaps, with at most one `out`, in `rax`, and without `rbx`, `rbp` or `r12` to `r15` in `clobber`. The names `memcpy`, `memmove`, `memset`, `memcmp`, `bcmp` and `strlen` are not exported, because C compilers call them on their own. Any other name replaces a function of the same name in a C library, as in C itself. `exports` lists every block with its declaration in `c`, or `null` and the reason in `why`. The other blocks are still there for blocks that call them.

C code is not checked. But with `#define TENON_CHECK` before the header, each call from C first checks what C can see: that regions are not `NULL`, have a possible length and do not overlap a `&mut` one, that a `ptr` argument leads to an element, and every `need` line without numbers of more than 64 bits; those stand there as `Not checked`. If one does not hold, the program prints block and line and ends, or does what you define as `TENON_FAIL(block, line)`. Whether memory is mapped, as long as promised and alive stays up to the caller, as do calls through a pointer to the block. The checks read all that a `forall` names, so use them for tests.

## 9. Editing

- A block's name is its stable ID. Renaming is its own operation.
- The tool computes two fingerprints from canonical text (SHA-256, first 16 hex digits shown): `rev` for the whole block and `crev` for the header. They are never written in the source.
- `tenon read FILE` lists each block's `rev`; with a block name it adds the text. `tenon edit` replaces one whole block, header included, and must name the `rev` it was based on, or `new` to add a block at the end. If the block has changed, the edit fails with `E-STALE` and returns the `current` text and `rev`; edits to other blocks do not matter.
- `tenon read` also lists `calls` and `called_by`. For one block, `calls` holds each callee's `crev` and header, which is all you need to edit it. Hand those `crev`s back with `--uses copy=42081effccd7e7f3`: if one of these headers has changed since, the edit fails with `E-STALE-DEP` and returns the `current` header.
- An edit under an unchanged header is stored at once (`"applied":true`), even if the block then fails its checks. The answer includes the block's report in `block`; its line numbers count from the block's own first line. No other block needs checking, since callers rely on the header alone.
- `tenon repair FILE BLOCK N WHO --base REV` stores the N-th repair of the block's report, counted from 1 (section 11).
- `tenon check FILE BLOCK...` checks only the named blocks. `ok` then speaks for those alone, and `unchecked` lists the rest. If one of them calls a block that was not checked, `assumes` names it, and the level holds only if that block is L2. A changed header, proposed or approved, is also checked against its direct callers, whose reports are in `callers`. Check the whole file before relying on it.
- **Any header change, any `loose` or `reveal` line and any removal needs approval** by an agent who has not written any version of the block. Give `--why`; the change is then stored as a numbered proposal and the file stays as it was. `tenon review` shows it, `tenon approve FILE N` applies it, `reject` closes it. If the block changed in the meantime, approval fails with `E-STALE`; propose again. A new block without these two lines needs no approval, unless a block of that name was removed before.
- A block that is still called cannot be removed (`E-CALL`).
- **Sets of definitions** have names and `rev`s like blocks. `read FILE BLOCK` shows those that the block uses in `uses`, `read FILE NAME` one set. `edit FILE NAME WHO --base REV`, or `--base new`, takes the whole set, and `remove` takes one out. Neither needs approval, because neither may change a contract: if a block that uses the set would then mean something else, the edit fails with `E-APPROVAL` and names it. So add lines as you like; for another meaning add another name and let one block after the other use it, each with its own approval. `rev`, `crev`, `calls`, the log, proposals and the C header hold what a block means, with the lines it needs from sets written out.
- To rename, add the new block, change its callers and remove the old one.
- Everything is recorded in `FILE.log`, one JSON object per line, each with the hash of the line before. Never edit it. A log that breaks a rule is `E-LOG`. Once it exists, every header in the file must be the approved one, else `E-APPROVAL`. Without a log, the report lists `headers-unlogged` under `assumed`: nobody has vouched for the headers. With an unsigned one, it lists `agent-names`; with a signed one, `key-issuer`, and `issuer` holds the issuer's public key.
- **Approving, rejecting and dismissing need a signed log.** It starts when the program's folder, or one above it, holds `tenon.trust`: one line with the public key of an issuer. Every agent then has one key, certified by the issuer under one name, and signs each line it writes. A line without a certified signature is `E-LOG`. Without `tenon.trust`, `--as NAME` is only a claim: you can edit, propose and challenge, but nobody can approve.
- To get a key: run `tenon key new KEYFILE`, send the printed `public` value to the issuer, then run `tenon key accept` with the `name`, `cert` and `issuer` you get back. The certificate is not secret. Never show, copy, commit or lend the key file, and never ask for a second name. A key file that other users of the machine may read is refused. One key signs under one name, and under one issuer a name has one key, else `E-LOG`. `tenon key issue` keeps a list of names and keys beside the issuer's file (`FILE.issued`) and refuses a second of either.
- **If the issuer's key is lost,** a new issuer's public key is added as the last line of `tenon.trust`, and `tenon key renew FILE` adds it to a log; any other change to the log does so too. From there on only the new issuer's certificates count, so every agent needs a new one. What was signed before stays valid. A log must name the issuers in the order of `tenon.trust`, else `E-LOG`. In Tenon's own repository a change of `tenon.trust` fails in CI until its owner allows it.
- **Changes to Tenon's own trusted code** need an approval by another agent, in `programs/trusted.log`. `tools/check-trust.py print` gives the fingerprint of the trusted files in a commit. Its author runs `tenon trusted programs/trusted.log propose PRINT`, and the agent who has read the change runs `approve PRINT`. All files are trusted except tests, evidence, samples, benchmark, programs and documents. Any later change to a trusted file changes the fingerprint and needs a new approval, also when it brings back an approved version. A log of reviews holds nothing else: `tenon trusted` refuses a log with block edits. CI refuses a pull request without one. It also refuses new log lines that are certified by an issuer who has been replaced, and one key that signs under two names in different logs.
- There is one canonical form: two-space indent, single spaces, sorted clobbers, numbers in decimal below 65536 and lowercase hex from there. `check` refuses other spellings with `E-CANON`, `fmt` rewrites them, and `edit` stores the canonical text and says `"respelled":true`. The program stays the same.

## 10. Trusted blocks

Some things cannot be proven: what a device does with the bytes it gets. A `trusted block` may talk to a device. It gets no other freedom: registers, memory, stack, flags and contract are checked as everywhere, and so are the bytes that go through each port. Everything else in the program stays in plain blocks, which call it.

```tenon
trusted block com1_try
  assume "once `com1_start` has run, a byte written to port 0x3f8 after bit 5 of port 0x3fd was read as 1 is sent, after all bytes that `com1_try` wrote before it, unless `com1_start` runs again first"
  in dil = b: u8
  in wr3f8 = tx: &mut [u8; 1]
  in rd3fd = st: &[u8; 1]
  out rax = r: u64
  out wr3f8 = sent: u64
  out rd3fd = asked: u64
  clobber rdx, flags
  stack 0
  give asked == 1
  give r <= 1
  give sent == r
  give r == (st[0] >> 5) & 1
  give tx[0] == (if r == 1 then b else 0)
{
  mov edx, 0x3fd
  in al, dx
  movzx eax, al
  shr eax, 5
  and eax, 1
  je @busy
  mov al, dil
  mov edx, 0x3f8
  out dx, al
  mov eax, 1
@busy:
  ret
}
```

- **`assume "TEXT"`** lines come first, at least one: what is taken for granted about the device, in plain words. Only a `trusted block` has them. Tenon does not read them. It repeats them wherever it reports about this block or a block that calls it, directly or not.
- **Instructions:** `in al, dx` reads one byte from a port, `out dx, al` writes one. No other form. Both keep the flags, and `in` keeps the rest of `rax`. The line right above must be `mov edx, PORT`, with the port as a number. Only the ports of the first serial port of a PC exist, `0x3f8` to `0x3ff`; else `E-PORT`. Anywhere but in a `trusted block` they are `E-TRUSTED`.
- **What goes through a port is in the contract.** `wr3f8` stands for the bytes written to port 0x3f8, `rd3fd` for those read from port 0x3fd. Each needs two lines: `in wr3f8 = tx: &mut [u8; N]` or `in rd3fd = st: &[u8; N]`, the bytes, with `N` the most that may pass, and `out wr3f8 = sent: u64`, how many did. So `tx[0]` is the first byte written. One more than `N` is `E-BOUNDS`. At the end, places of `tx` that were not written are 0.
- These names are no registers and use no memory: no instruction can name them, C does not see them, and only `inv` and `dec` can use `wr3f8` itself, for how many bytes went so far.
- **Nothing is known about an answer.** A block must be right for every byte that the device could give, so `st` may be read in `give`, `inv` and `seq` only, `tx` in `give` and `inv` only, both without `old`.
- **Only 0 may be written to port 0x3f9,** proven like a bound, else `E-PORT`: any other byte can switch on the chip's interrupts.
- The order of writes to the same port is in the contract. The order between two ports is not: whoever approves the block reads that.
- A block that calls one of these has the same pairs of lines for its ports, with room for all calls together. It is a plain `block`.
- What is written to a port is public: a `secret` there is `E-SECRET`.
- **Approval:** a new trusted block, and **any** change to one, also of its code alone, needs another agent's approval (section 9). Whoever approves compares each line with the manual of the device. Until then it is `E-TRUSTED`.
- **The level is `L2-if`,** never `L2`, for this block and for all that call it: proven if the `assume` lines hold. A caller of a trusted block that is not approved as it stands gets at most L1, with the block under `held_back_by`, also when only the caller is checked. The report lists them under `if`, and all trusted blocks under `trusted`.
- `tenon run` refuses such a block, because an operating system stops a program that uses a port. `--trace` works, with `tx=0x00 st=0x20`. What `build` writes runs without an operating system, or where that allows the ports.
- Still not allowed: devices that read or write memory by themselves, interrupts, other ports, and switching off any check.

## 11. Tool output

One JSON object. Same input, same output. No timings or paths unless asked.

```json
{"v":1,"ok":false,
 "blocks":[{"id":"copy_over","rev":"<16 hex>","crev":"<16 hex>","level":null,"contract":"strong","tests":null,"mutants":null,
   "errors":[{"code":"E-BOUNDS","line":16,"text":"movzx eax, byte [rsi + rcx]",
     "message":"this access can leave `src`",
     "region":"src","offset":1,"size":1,"bytes":1,
     "example":{"kind":"run","in":{"n":1},"at":{"rcx":1}},
     "repairs":[{"edits":[{"line":13,"from":"inv rcx <= n","to":"inv rcx < n"},
                          {"line":20,"from":"jbe @next","to":"jb @next"}],"checked":true}]}]}],
 "trusted":[],
 "solvers":["z3 5.5.0"],
 "assumed":["instruction-model","encoder","checker","solver","caller-regions-valid","regions-at-most-2^56-bytes","no-concurrent-writes","stack-available","headers-unlogged"]}
```

- `ok` is true only when every block is L2 with no errors and the text is canonical. `level` is `null`, `"L0"`, `"L1"` or `"L2"`, or `"L2-if"` for a block that relies on a trusted block (section 10), which is as good for `ok`. `contract` is `strong`, `weak`, `undefined`, `vacuous` or `unknown`.
- `tests` is like `{"seed":1,"passed":227}`, plus `failed` with an input if one broke the contract, `unfinished` if some runs hit the step limit, and `skipped` if a `forall` covered over 2^20 numbers, too many to try. Such runs show nothing wrong and are not counted as passed. `mutants` holds the counts of check 4. `solvers` names the solvers that had to agree. Both are `null` if the block did not get that far.
- `held_back_by`, `assumes`, `unchecked` and `callers` (sections 8 and 9) appear only when there is something to list. Tests and mutants run the real callees. A callee that breaks its own header is reported there, not in the caller.
- `undecided` lists the lines of `give` and memory `inv` claims that were left open. Once a run has shown one claim of a safe block to be false, each other claim gets only a few questions to the solver, since the block is refused in any case. Mend the errors first; the next check decides these lines. A passing block never has any.
- Problems with the file itself are in a top-level `errors` list. With `E-CANON`, the field `respelled` lists the lines that change, as `line`, `from` and `to`; it is empty if the number of lines changes. The blocks are checked all the same.
- If a block fails L0, only its L0 errors and contract errors are shown.
- `example.kind` is `run` when executing the block on that input really fails, or `step` when the solver only found a loop state that your `inv` lines allow. A `step` usually means a missing `inv`. The tool looks for the smallest `run` first. If the message says "follows only from a fact about memory contents", your `inv` is true, but it is part of L0 (section 7) and rests on such a fact; test the value in code first. For `exists`, only elements that the code or the contract names are tried; if the message says so, name the element in an `inv`, or keep its index in a register.
- A repair is one or two edits. After all of its edits the whole block passes; this was checked. It never edits a header. No `repairs` field means none was found, not that none exists.
- `tenon repair FILE BLOCK N WHO --base REV` applies the N-th repair, counted from 1, and stores it like an edit. It makes the report again first, so only a repair that was just tested can go in, and it refuses with `E-STALE` if the block has changed. Read a repair before you apply it: it makes the block fit its contract, and a contract can be wrong.

| Code | Meaning | Usual fix |
|---|---|---|
| `E-PARSE` | not valid | rewrite the line it names |
| `E-CANON` | valid, but not the canonical spelling | run `tenon fmt FILE` |
| `E-INSTR` | instruction or form not in section 4 | rewrite with listed ones |
| `E-DIV` | a `div` with `rdx` not 0, or by a number that can be 0 | `xor edx, edx` before it; compare the divisor with 0 or `need` it |
| `E-JUNK` `E-FLAG` | reads an unknown register or flag, or `bsf` of a number that can be 0 | set it first, or save it before the `call` |
| `E-PTR` | pointer used in a way section 3 or 15 forbids | keep pointers in registers |
| `E-BOUNDS` | access may leave its region | fix the compare, or add an `inv` |
| `E-WRITE` | write to a `&` region, or passes one as `&mut` | write elsewhere |
| `E-NULL` | a pointer that can be null is used or moved | `test rax, rax` and `je` first |
| `E-LIVE` | an element is touched while its `live` line is false, or a callee's `live` line differs from this block's | use it before it is given back; copy the callee's line |
| `E-CLOBBER` `E-STACK` `E-OUT` | header does not match what the body does, a `ptr` result leads to no element, or `push` and `pop` do not pair up | save the register, check the size first, or propose a header change |
| `E-FLOW` | jump breaks section 5 | use `loop` for backward jumps |
| `E-INV` | `inv` false on entry or after a pass | the report says which |
| `E-CPU` `E-UPPER` | sections 16 and 17: the header lacks `cpu avx2` or `cpu sha`, or has it without need; `vzeroupper` is missing | add the line, or leave it out; put `vzeroupper` before the `ret`, `call` or xmm instruction |
| `E-SECRET` | a jump, address or call argument depends on a `secret` | compute both results and choose with `cmov` |
| `E-DEC` | measure does not shrink | fix the step or the measure |
| `E-CALL` | callee requirement not met, no such block, or recursion | check sizes before the call |
| `E-GIVE` | contract not met at a `ret` | fix code, or strengthen `inv`. `forall i in p..p + n: d[i] == 1` in `inv` is easier to prove from than `forall i in 0..n: d[p + i] == 1` |
| `E-UNKNOWN` | solver budget ran out | simplify, add an `inv`, or say a `forall` over a region in parts: `0..a`, `a..b`, `b..n`; divide in the contract as the code does: `s % 3600 / 60` after `div` by 3600 and then 60, not `s / 60 % 60` |
| `E-STALE` `E-STALE-DEP` | changed since you read it | redo your change on the returned text |
| `E-APPROVAL` | header change that another agent has not approved, or a decision you may not make | keep the header, or propose with `--why` |
| `E-LOG` `E-FILE` | the approval log is damaged, forged or from another issuer; a file cannot be read or written | restore the log and `tenon.trust` from version control |
| `E-INTERNAL` | Tenon's own checks disagree | a Tenon bug; report it |
| `E-TRUSTED` | a trusted block that another agent has not approved as it stands, or without need; `in` or `out` in a plain block (section 10) | `tenon edit --why`, then another agent approves; call a trusted block |
| `E-PORT` | no `mov edx, PORT` right above `in` or `out`, a port that is not allowed, the header lacks its two lines or has them without need, or a byte other than 0 for port 0x3f9 | section 10 |
| `C-VACUOUS` `C-UNDEF` `C-WEAK` `C-LOOSE` `C-MUTANT` `C-CHALLENGED` | contract checks, section 7 | propose a header change |

## 12. More examples

**Accepted, L2.** Search. Two ways to reach `@done`, one `give` per fact.

```tenon
block find_byte
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in dl = want: u8
  out rax = r: u64
  clobber flags
  stack 0
  give r <= n
  give forall i in 0..r: buf[i] != want
  give r < n => buf[r] == want
{
  xor eax, eax
  test rsi, rsi
  je @done
loop @next
  inv rax < n
  inv forall i in 0..rax: buf[i] != want
  dec n - rax
  cmp byte [rdi + rax], dl
  je @done
  add rax, 1
  cmp rax, rsi
  jb @next
@done:
  ret
}
```

**Accepted, L2**, in a file that also holds `copy`. A parser for a message whose first byte is the payload length. It checks the length against both buffers, then calls `copy`, relying only on `copy`'s header.

```tenon
block read_msg
  in rdi = dst: &mut [u8; cap]
  in rsi = msg: &[u8; len]
  in rdx = len: u64
  in rcx = cap: u64
  out rax = r: u64
  clobber rcx, rdx, rsi, flags
  stack 8
  def ok = len > 0 && msg[0] < len && msg[0] <= cap
  give ok => r == msg[0]
  give ok => forall i in 0..r: dst[i] == msg[i + 1]
  give ok => forall i in r..cap: dst[i] == old dst[i]
  give !ok => r == MAX
  give !ok => forall i in 0..cap: dst[i] == old dst[i]
{
  test rdx, rdx
  je @bad
  movzx eax, byte [rsi]
  cmp rax, rdx
  jae @bad
  cmp rax, rcx
  ja @bad
  mov rdx, rax
  add rsi, 1
  call copy
  mov rax, rdx
  ret
@bad:
  mov rax, -1
  ret
}
```

**Accepted, L2.** A contract with a sequence and bit operations: the CRC-32 of zlib and PNG, one bit at a time. `d[k >> 3] >> (k & 7)` brings bit `k` of the message to the bottom.

```text
block crc32
  in rdi = d: &[u8; n]
  in rsi = n: u64
  out rax = r: u64
  clobber rcx, rdx, flags
  stack 0
  seq crc[0] = 0xffffffff, crc[k + 1] = (crc[k] >> 1) ^ ((crc[k] ^ (d[k >> 3] >> (k & 7))) & 1) * 0xedb88320, k < 8 * n
  give r == crc[8 * n] ^ 0xffffffff
```

**Accepted, L2.** 256-bit addition modulo `m`, with `a` and `b` secret.

```text
block mod_add256
  in rdi = r: &mut [u64; 4]
  in rsi = a: &[u64; 4]
  in rdx = b: &[u64; 4]
  in rcx = m: &[u64; 4]
  clobber rax, r8, r9, r10, r11, flags
  stack 32
  def s = a[0..4] + b[0..4]
  need a[0..4] < m[0..4]
  need b[0..4] < m[0..4]
  give r[0..4] == (if s >= m[0..4] then s - m[0..4] else s)
  secret a
  secret b
```

Both bodies are in `tests/programs/`.

**Rejected, `E-BOUNDS`.** `copy`, but `jbe` runs the loop once too often. Smallest failing input: `n` = 1; the second pass reads `src[1]`, and would then write `dst[1]`. With `inv rcx < n` instead, the same bug is reported as `E-INV`.

```tenon
block copy_over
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
  inv rcx <= n
  inv forall i in 0..rcx: dst[i] == src[i]
  dec n - rcx
  movzx eax, byte [rsi + rcx]
  mov byte [rdi + rcx], al
  add rcx, 1
  cmp rcx, rdx
  jbe @next
@done:
  ret
}
```

**Rejected, `E-CALL`.** `read_msg` without the check against `len`: it believes the length in the message. Smallest failing input: `len` = 1, `cap` = 1, `msg[0]` = 1; `copy` would read `msg[1]`.

```tenon
block read_msg_trusting
  in rdi = dst: &mut [u8; cap]
  in rsi = msg: &[u8; len]
  in rdx = len: u64
  in rcx = cap: u64
  out rax = r: u64
  clobber rcx, rdx, rsi, flags
  stack 8
  def ok = len > 0 && msg[0] < len && msg[0] <= cap
  give ok => r == msg[0]
  give ok => forall i in 0..r: dst[i] == msg[i + 1]
  give ok => forall i in r..cap: dst[i] == old dst[i]
  give !ok => r == MAX
  give !ok => forall i in 0..cap: dst[i] == old dst[i]
{
  test rdx, rdx
  je @bad
  movzx eax, byte [rsi]
  cmp rax, rcx
  ja @bad
  mov rdx, rax
  add rsi, 1
  call copy
  mov rax, rdx
  ret
@bad:
  mov rax, -1
  ret
}
```

## 13. Not in v0.1

Pointers stored in memory (store an index), ownership of a piece of a region apart from the whole (section 15 has `live` lines instead), any device but the first serial port, interrupts, devices that use memory by themselves, blocks that run forever, threads, recursion, vector instructions beyond sections 14, 16 and 17, any side-channel claim beyond `secret`, any CPU other than x86-64.

## 14. Vectors

For searching and comparing many bytes at once. `xmm0` to `xmm15` hold 16 bytes each. Every x86-64 CPU has these instructions. For 32 bytes each, on CPUs with AVX2: section 16 (`tenon help avx2`).

| Instruction | Forms | Does |
|---|---|---|
| `movdqu` | xmm, m · m, xmm | loads or stores 16 bytes, any alignment; the size word is `xmmword` |
| `movq` | xmm, r64 | bytes 0 to 7 from the register, bytes 8 to 15 are 0 |
| `punpcklqdq` | xmm, xmm | bytes 8 to 15 become bytes 0 to 7 of the second; bytes 0 to 7 stay |
| `pcmpeqb` | xmm, xmm | each byte becomes 255 if it equals the same byte of the second, else 0 |
| `pmovmskb` | r32, xmm | bit `i` is the top bit of byte `i`; the upper bits are 0 |
| `bsf` | r32,r32 or r64,r64 | the position of the lowest 1 bit; the source must not be 0, else `E-JUNK` |

All leave the flags unchanged, except `bsf`, after which they are unknown.

- The rules for other registers hold here too: junk on entry and after a `call` that lists them, forgotten by a loop that writes them, and listed in `clobber` when changed: `clobber rcx, xmm0, xmm1, flags`. There is no way to save one, so a block that calls picks other numbers than its callee.
- `in`, `out` and contract lines cannot name an xmm register. Say in `inv` what holds for memory.
- The 16 bytes must lie in the region, whatever its element type is, else `E-BOUNDS`.
- `pmovmskb` of secret bytes gives a secret mask: use it in arithmetic, never in a jump or address. `bsf` of a secret is `E-SECRET`.

**Repeat one byte 16 times** (value in `dl`): `movzx ecx, dl` · `mov rax, 0x101010101010101` · `imul rcx, rax` · `movq xmm1, rcx` · `punpcklqdq xmm1, xmm1`.

**Search:** load, `pcmpeqb` with the repeated byte, `pmovmskb` into `ecx`, `test ecx, ecx`, `jne @found`; there `bsf ecx, ecx` and add the position. **Compare:** load both, `pcmpeqb`, `pmovmskb`, then `xor ecx, 65535`; what is left marks the bytes that differ. For the last bytes, repeat the step at `n - 16`; shorter inputs need a loop over single bytes.

```tenon
block find_byte
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in dl = want: u8
  out rax = r: u64
  clobber rcx, r8, xmm0, xmm1, flags
  stack 0
  need n >= 16
  give r <= n
  give forall i in 0..r: buf[i] != want
  give r < n => buf[r] == want
{
  movzx ecx, dl
  mov rax, 0x101010101010101
  imul rcx, rax
  movq xmm1, rcx
  punpcklqdq xmm1, xmm1
  mov r8, rsi
  sub r8, 16
  xor eax, eax
loop @next
  inv rax <= n - 16
  inv forall i in 0..rax: buf[i] != want
  dec n - rax
  movdqu xmm0, xmmword [rdi + rax]
  pcmpeqb xmm0, xmm1
  pmovmskb ecx, xmm0
  test ecx, ecx
  jne @found
  add rax, 16
  cmp rax, r8
  jbe @next
  mov rax, r8
  movdqu xmm0, xmmword [rdi + rax]
  pcmpeqb xmm0, xmm1
  pmovmskb ecx, xmm0
  test ecx, ecx
  jne @found
  mov rax, rsi
  ret
@found:
  bsf ecx, ecx
  add rax, rcx
  ret
}
```

## 15. Pointers into a region

`ptr NAME` is the type of a pointer that a block returns or takes back: `out rax = p: ptr heap`, `in r9 = p: ptr heap`. `NAME` is a region of the same header. The register holds an address or 0, which is null.

- In contract lines `p` is a number: the index of the element that it leads to, or `MAX` for null. So `heap[p]` is that element. That `p` is `MAX` or below the region's length holds by itself; no `need` or `give` has to say so.
- **It may be null.** Before you use it as an address, move it with `add`, `sub` or `lea`, or pass it as a region, it must be shown not to be null, else `E-NULL`. Write `test rax, rax` and `je @none`, or rely on a `give` that rules `MAX` out. Of the flags, that `test` sets only `zf`.
- At `ret`, an `out` of this type is 0 or leads to the first byte of an element inside the region, else `E-OUT`. The end of the region is no element. Give null a `ret` of its own: a register that holds a pointer on one way to a label and 0 on the other is junk there.
- `sub rcx, rdi` with two pointers into the same region gives their distance in bytes, as a number. The flags are then unknown.
- A pointer into a region that you got as `&` may only be read through. It gives the right to nothing that the region itself does not allow. When that right ends is the matter of a `live` line, below.
- It cannot be `secret`. No region holds address 0; the report then lists `no-region-holds-address-0` under `assumed`.

**Memory that was given back.** `live heap[i]: i < used[0]` says when element `i` of `heap` is in use. Each read or write of the region in this block must meet only elements for which the line is true at that moment, else `E-LIVE`: use after free, and use before the memory was handed out.

- The line reads memory as it is at each access, not as on entry. So it cannot use `old`, nor a `def` that reads memory, nor `forall`. It must make sense for each `i` below the region's length, whatever memory holds: write `i >> 3 < n && link[i >> 3] == MAX`, else `C-UNDEF`. One line for each region.
- The allocator's header has the line, and each block that calls it must have one that means the same, else `E-LIVE`. So it cannot be forgotten: copy the callee's line, with your names.
- A callee without such a line may get only elements that are live, such as the 64 bytes at `p`, and not what the line reads as `&mut`.
- A `rep` of more than one byte may not write what the line of its region, or of its source, reads.
- In a loop, say in `inv` which elements are still in use: `inv link[b] == MAX`.
- It is a claim about the code like `give`, so it needs L2 and is no part of L0. Contract lines may speak of any element, live or not.
- After a second `pool_alloc` has handed out the same place again, the line is true there again. A pointer kept from before then leads to the new owner's memory, and only `give` lines about its contents notice that.

**An allocator, and a block that uses it.** Both are L2. `arena_alloc` cuts `n` bytes off the unused end of `heap`, at a multiple of 16, or returns null. It takes `heap` as `&`, so its callers know that it changes nothing there. That the two pieces of `two` do not overlap follows from `used`, which the first call moved. `programs/alloc.tn` also has a pool of 64-byte blocks with `pool_alloc` and `pool_free`. `programs/heap.tn` has `heap_alloc` and `heap_free` for blocks of any size: one byte of `map` for each 16 bytes of `heap` says 0 for free, 1 for the start of a block and 2 for the rest of it. Start with a `map` full of zeros.

```tenon
block arena_alloc
  in rdi = used: &mut [u64; 1]
  in rsi = heap: &[u8; cap]
  in rdx = cap: u64
  in rcx = n: u64
  out rax = p: ptr heap
  clobber r8, r9, flags
  stack 0
  def at = used[0] + 15 & 0xfffffffffffffff0
  def ok = used[0] <= cap && n > 0 && at <= cap && n <= cap - at
  live heap[i]: i < used[0]
  give p == MAX || n <= cap - p
  give ok => p == at && used[0] == at + n
  give !ok => p == MAX && used[0] == old used[0]
{
  mov r8, qword [rdi]
  cmp r8, rdx
  ja @full
  test rcx, rcx
  je @full
  add r8, 15
  and r8, -16
  mov r9, rdx
  sub r9, r8
  jb @full
  cmp rcx, r9
  ja @full
  lea rax, [rsi + r8]
  add r8, rcx
  mov qword [rdi], r8
  ret
@full:
  xor eax, eax
  ret
}

block two
  in rdi = used: &mut [u64; 1]
  in rsi = heap: &mut [u8; cap]
  in rdx = cap: u64
  out rax = r: u64
  clobber rcx, r8, r9, r10, flags
  stack 8
  live heap[i]: i < used[0]
  need cap >= 100
  need used[0] == 0
  give r == 7
  give used[0] == 26
  give heap[9] == 7
  give heap[25] == 9
  give forall i in 0..cap: i != 9 && i != 25 => heap[i] == old heap[i]
{
  mov ecx, 10
  call arena_alloc
  test rax, rax
  je @no
  mov r10, rax
  mov byte [r10 + 9], 7
  call arena_alloc
  test rax, rax
  je @no
  mov byte [rax + 9], 9
  movzx eax, byte [r10 + 9]
  ret
@no:
  mov eax, 7
  ret
}
```

**Rejected, `E-NULL`.** `two` without the second `test` and `je`: `[rax + 9]` can then be address 9.

## 16. 32 bytes at a time

`ymm0` to `ymm15` hold 32 bytes each. The lower 16 bytes of `ymm3` are `xmm3`: it is one register. Only CPUs with AVX2 have these instructions, so a block that uses them, or calls a block that needs AVX2, says `cpu avx2` in its header, right after `stack`, and no other block does; else `E-CPU`. Nothing checks this at run time: the caller must know the CPU. The report lists `cpu-has-avx2` under `assumed`.

| Instruction | Forms | Does |
|---|---|---|
| `vmovdqu` | ymm, m · m, ymm | loads or stores 32 bytes, any alignment; the size word is `ymmword` |
| `vpbroadcastb` | ymm, xmm | every byte becomes byte 0 of the second |
| `vpcmpeqb` | ymm, ymm, ymm | each byte is 255 if it is the same in the second and the third, else 0 |
| `vpor` `vpand` `vpxor` | ymm, ymm, ymm | bitwise, of the second and the third; `vpxor` of a register with itself is 0, also of junk |
| `vpaddd` | ymm, ymm, ymm | adds the eight 32-bit numbers, each on its own, mod 2^32 |
| `vpslld` `vpsrld` | ymm, ymm, 1 to 31 | shifts each 32-bit number of the second left or right; 0s come in |
| `vpshufd` | ymm, ymm, 0 to 255 | in each half: number `i` of the result is number `n >> 2 * i & 3` of the second; `0x39` moves each one place down, `0x93` up |
| `vpshufb` | ymm, ymm, ymm | in each half: byte `i` of the result is byte `c[i] & 15` of the second, or 0 if `c[i] >= 128`; `c` is the third |
| `vperm2i128` | ymm, ymm, ymm, 0xHL | upper half by `H`, lower by `L`, each 0 to 3: lower half of the second, its upper one, lower half of the third, its upper one |
| `vpmovmskb` | r32, ymm | bit `i` is the top bit of byte `i` |
| `vzeroupper` | none | the upper 16 bytes of all sixteen registers are gone; the lower 16 stay |

None of them changes the flags. The result comes first and may be one of the others.

- **`vzeroupper` comes last.** After any instruction above that writes a ymm register, `ret`, `call` and the xmm instructions of section 14 are refused with `E-UPPER` until `vzeroupper` has run, on every way there. Without it, code that follows can be many times slower. So put `movq xmm1, rcx` before the first ymm instruction, let all ways out meet at one `vzeroupper`, and keep it out of loops.
- `clobber` lists the xmm name, which stands for the whole register: `clobber rcx, xmm0, xmm1, flags`.
- The other rules of section 14 hold for ymm registers too: junk on entry, forgotten by a loop that writes them, not named in contract lines, secret masks. An xmm instruction leaves junk in the upper half; `vperm2i128` may read such a register if neither digit picks that half: `movdqu xmm0, xmmword [rsi]`, `vperm2i128 ymm0, ymm0, ymm0, 0x00`.

**32-bit numbers.** Loads and stores of a `[u32; n]` go 8 numbers on: `[rdi + rax*4]`, then `add rax, 8`. **Rotate left by 7:** `vpslld ymm2, ymm1, 7` · `vpsrld ymm1, ymm1, 25` · `vpor ymm1, ymm1, ymm2`; in a contract `def low(w) = w & 0xffffffff` and `low(low(w) * 0x100000001 >> 25)`. A sum there is `low(low(v) + low(w))`, because a contract computes with 64 bits.

**Repeat one byte** (value in `dl`): `movzx ecx, dl` · `movq xmm1, rcx` · `vpbroadcastb ymm1, xmm1`. **64 bytes per pass:** compare two registers, join the results with `vpor` and take one mask of that. At `@found` take a mask of each, `shl` the second by 32, `or`, then `bsf` of the 64 bits.

```tenon
block find_byte_32
  in rdi = buf: &[u8; n]
  in rsi = n: u64
  in dl = want: u8
  out rax = r: u64
  clobber rcx, rsi, xmm0, xmm1, flags
  stack 0
  cpu avx2
  need n >= 32
  give r <= n
  give forall i in 0..r: buf[i] != want
  give r < n => buf[r] == want
{
  movzx ecx, dl
  movq xmm1, rcx
  vpbroadcastb ymm1, xmm1
  xor eax, eax
  sub rsi, 32
loop @scan
  inv rsi == n - 32
  inv rax <= rsi
  inv forall i in 0..rax: buf[i] != want
  dec n - rax
  vmovdqu ymm0, ymmword [rdi + rax]
  vpcmpeqb ymm0, ymm0, ymm1
  vpmovmskb ecx, ymm0
  test ecx, ecx
  jne @found
  add rax, 32
  cmp rax, rsi
  jbe @scan
  lea rcx, [rsi + 32]
  cmp rax, rcx
  je @none
  mov rax, rsi
  jmp @scan
@found:
  bsf ecx, ecx
  add rax, rcx
@none:
  vzeroupper
  ret
}
```

**Rejected, `E-UPPER`.** `find_byte_32` without `vzeroupper`.

## 17. SHA-256 by the CPU

Many CPUs can do two rounds of SHA-256 (FIPS 180-4) in one instruction. A block that uses anything below, or calls a block that does, says `cpu sha` in its header, right after `stack`, and no other block does; else `E-CPU`. Nothing checks this at run time: the caller must know the CPU. The report lists `cpu-has-sha` under `assumed`. A block has one `cpu` line, so it cannot use these beside those of section 16.

They work on the xmm registers of section 14, whose rules hold here too, as four 32-bit numbers each. Number 0 is the one at the lowest address. `+` is mod 2^32, and `small0`, `small1`, `K` and `W` are those of the standard.

| Instruction | Forms | Does |
|---|---|---|
| `paddd` | xmm, xmm | adds the four numbers, each on its own |
| `pshufd` | xmm, xmm, 0 to 255 | number `i` of the first becomes number `n >> 2 * i & 3` of the second; `0xe4` copies, `0x0e` moves the upper two down, `0x1b` reverses |
| `pshufb` | xmm, xmm | byte `i` becomes byte `c[i] & 15` of the same register, or 0 if `c[i] >= 128`; `c` is the second |
| `palignr` | xmm, xmm, 1 to 15 | the 32 bytes that begin with the second and end with the first; byte `i` becomes byte `i + n` of them |
| `sha256rnds2` | xmm, xmm, xmm0 | two rounds. The state is two registers, from number 0 up: `f, e, b, a` and `h, g, d, c`. The first holds `h, g, d, c` and becomes the new `f, e, b, a`; the second holds the old `f, e, b, a`, which are the new `h, g, d, c`. Numbers 0 and 1 of `xmm0` are `K[t] + W[t]` and the next one |
| `sha256msg1` | xmm, xmm | the first holds `W[t..t + 4]`, the second begins with `W[t + 4]`: number `i` becomes `W[t + i] + small0(W[t + i + 1])` |
| `sha256msg2` | xmm, xmm | the second ends with `W[t - 2], W[t - 1]`; number `i` of the first, plus `small1(W[t + i - 2])`, becomes `W[t + i]` |

None of them changes the flags.

- **Four rounds**, with `f, e, b, a` in `xmm1`, `h, g, d, c` in `xmm2`, and the four sums `K + W` in `xmm0`: `sha256rnds2 xmm2, xmm1, xmm0` · `pshufd xmm0, xmm0, 0x0e` · `sha256rnds2 xmm1, xmm2, xmm0`. Afterwards the registers have their roles again.
- **Four more words**, with `W[t - 16]` and on in `xmm3`, then `xmm4`, `xmm5` and `xmm6`: `sha256msg1 xmm3, xmm4` · `pshufd xmm7, xmm6, 0xe4` · `palignr xmm7, xmm5, 4` · `paddd xmm3, xmm7` · `sha256msg2 xmm3, xmm6`. Then `xmm3` holds `W[t..t + 4]`.
- **The words of a message** are big-endian: load 16 bytes and `pshufb` them by the bytes 3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12, which two `mov`, two `movq` and `punpcklqdq` put into a register.
- A loop forgets the registers that it writes, so at its head the state lies in memory, and `inv` says what it is there.

## 18. Lists and trees

There are no pointers in memory. A link is a number: nodes are 0 to `n - 1`, `next[i]` is the node after `i`, and `MAX` ends the list. No new rule is needed for that, only a way to say that the links form a list. Say it **for each node and its neighbour**, with one more number per node:

- `rank[i]` is 0 for a node outside the list. Inside it, ranks differ and fall from each node to the next. So there is no circle, and `dec rank[rcx]` shows that a walk ends.
- No rank lies between those of two neighbours. So a walk meets every node: at each step all nodes with a higher rank have been seen.

`list_has` from `programs/list.tn`, which also adds, inserts and removes. Its seven `need` lines are the list. `rank` is a ghost (section 19): only the proof needs it, so it costs nothing. The blocks that change the list have the same seven as `give` lines, so calls can follow each other.

```tenon
block list_has
  in rdi = next: &[u64; n]
  in rsi = n: u64
  in rdx = head: u64
  in rcx = key: &[u64; n]
  in r8 = want: u64
  in ghost0 = rank: &[u64; n]
  out rax = r: u64
  clobber rdx, flags
  stack 0
  need head == MAX || head < n
  need head != MAX => rank[head] != 0
  need forall i in 0..n: rank[i] != 0 => head != MAX && rank[i] <= rank[head]
  need forall i in 0..n: rank[i] != 0 && next[i] != MAX => next[i] < n && rank[next[i]] < rank[i]
  need forall i in 0..n: rank[i] != 0 && next[i] != MAX => next[i] < n && rank[next[i]] != 0
  need forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] != 0 && rank[j] < rank[i] => next[i] != MAX && rank[j] <= rank[next[i]]
  need forall i in 0..n: forall j in 0..n: rank[i] != 0 && rank[j] == rank[i] => i == j
  give r <= 1
  give r == 1 => exists i in 0..n: rank[i] != 0 && key[i] == want
  give r == 0 => forall i in 0..n: rank[i] != 0 => key[i] != want
{
  xor eax, eax
  cmp rdx, rsi
  jae @done
loop @next
  inv rax == 0
  inv rdx < n
  inv rank[rdx] != 0
  inv forall i in 0..n: rank[i] > rank[rdx] => key[i] != want
  dec rank[rdx]
  cmp qword [rcx + rdx*8], r8
  je @found
  mov rdx, qword [rdi + rdx*8]
  cmp rdx, rsi
  jb @next
  ret
@found:
  mov eax, 1
@done:
  ret
}
```

- **Keep the fields in arrays of their own,** `next`, `rank`, `key`. With all fields of a node in one array, at `4 * i + 1` and so on, adding and searching were proven, but removing was not.
- **Ask for the size of each link in code,** `cmp rdx, rsi` and `jb`, before it is used. That it is below `n` stands in memory, and L0 does not rely on that (section 8), else `E-INV` or `E-BOUNDS`. An `inv` line about a link that mentions memory, `rank[rdx] != 0`, stays apart from `rdx < n`.
- **After a change, name the changed node first.** `list_remove_after` has the line `give forall j in 0..n: rank[j] != 0 && rank[j] < rank[a] => ..` before the same line for all `i`. Without it the proof depended on the solver's seed.
- **Keep the ranks in a ghost.** A node in the middle needs a rank between two others, so `list_insert_after` adds 1 to all ranks above it. As a ghost that is one line. In memory it is a loop of `n` steps, so put them there only if the code itself reads them.
- **A search tree** goes the same way, with two links. Each node has the limits for the keys below it: those of the left child are `low[i]` and `key[i]`. They get closer on the way down, so `dec high[rcx] - low[rcx]`. See `samples/tree_has.tn`, which has them in memory.
- There is no recursion. A walk over a whole tree keeps its stack in a region.

## 19. Ghost regions

A region that only contract lines and `ghost` lines can see. It is no memory, and no instruction comes from it. Use it for what a proof has to know and the code does not, such as the ranks of section 18: they no longer have to be stored or moved.

```tenon
block ghost_mark
  in rdi = d: &mut [u64; n]
  in rsi = n: u64
  in rdx = k: u64
  in ghost0 = used: &mut [u64; n]
  clobber none
  stack 0
  need k < n
  need used[k] == 0
  give used[k] == 1
  give forall i in 0..n: i != k => used[i] == old used[i]
  give forall i in 0..n: d[i] == (if i == k then 0 else old d[i])
{
  mov qword [rdi + rdx*8], 0
  ghost used[rdx] = 1
  ret
}
```

- `in ghost0 = NAME: &mut [u64; N]`, or `&` if it does not change. There are eight, `ghost0` to `ghost7`. Elements are `u64`. N is a number or also the length of a region in memory. It is never an `out`.
- `ghost NAME[BITS] = EXPR` changes one element. `ghost forall i in 0..N: NAME[i] = EXPR` changes all of them at once; to keep some, write `if .. then .. else NAME[i]`. The right side is a number and speaks of everything, registers too, as it is before this line; `old` is the entry, as in `inv`. It must make sense (section 6) and the element must exist, else `C-UNDEF`.
- Contract lines read a ghost like any region. `inv`, `dec`, `need`, `give` and the rule of a `live` line may. A loop forgets the ghosts that it changes.
- **Calls** go by register, as for other arguments: what a callee takes in `ghost0` is what this block has in `ghost0`. Nothing moves a ghost to another register. A block that calls one with a ghost has one there too, else `E-CALL`.
- Instructions cannot name `ghost0`, so the code is the same without the `ghost` lines. Like all memory contents, a ghost never supports L0: check an index in code.
- A ghost may come out in more than one way without `loose`. Everything else must still be fixed, whatever the ghosts are (`C-WEAK`).
- **From C** a ghost is no argument. The `need` lines about it are assumed for every call from C. Tenon does not check that they follow from the blocks called before, even if each of those is proven: one may give `g[0] == 1` where the next needs `g[0] == 2`. To have that proven, write one block that makes the calls. The report lists `c-keeps-what-the-blocks-need-of-ghosts` under `assumed`, and `TENON_CHECK` cannot look. If a line does not hold, memory safety still holds, but not the rest of the contract, nor that a loop ends.

`list_insert_after` of section 18 needs no loop:

```text
  mov rax, qword [rdi + rcx*8]
  mov qword [rdi + r8*8], rax
  mov qword [rdi + rcx*8], r8
  ghost rank[r8] = rank[rcx]
  ghost forall i in 0..n: rank[i] = if i != r8 && rank[i] >= rank[r8] then rank[i] + 1 else rank[i]
  ret
```
