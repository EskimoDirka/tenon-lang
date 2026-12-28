# Tenon language reference, v0.1 draft

Status: DRAFT. No Tenon tool exists yet. This file is the source of truth: when code and SPEC.md disagree, that is a bug in one of them.
Example verdicts below are **tested** with a throwaway checker, not proven. The syntax is provisional until the format experiment (DECISIONS D2).

Tenon is assembly for x86-64 with contracts. You write real instructions. The tool checks them and never adds, removes, reorders or replaces one.

## 1. A block

A program is a list of blocks. A block is the unit of checking, editing and calling.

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

Header lines come in this order. `in`, `out`, `def`, `need`, `give`, `loose` may repeat or be absent; `clobber`, `stack` and at least one `give` are required.

| Line | Meaning |
|---|---|
| `in REG = name: TYPE` | `name` is the value of REG **on entry**. It never changes, even if REG does. Any order; a type may use a name declared on a later `in` line. |
| `out REG = name: TYPE` | `name` is the value of REG at `ret`. |
| `clobber REGS, flags` | Exactly the registers whose final value may differ from entry and which are not `out`. Comma-separated, 64-bit names even if only `eax` or `al` is written: `clobber rax, rcx, flags`. `clobber none` if empty. Order: rax, rcx, rdx, rbx, rbp, rsi, rdi, r8 to r15, flags. |
| `stack N` | Exactly the most bytes used below the entry `rsp`, including return addresses of calls. |
| `def name = EXPR` | Shorthand usable in contract lines. Memory inside a `def` means memory on entry. |
| `need EXPR` | Must be true on entry. The caller proves it. |
| `give EXPR` | True at every `ret`. This block proves it. |
| `loose NAME` or `loose NAME[a..b]` | This output is deliberately not fixed by the contract (section 7). |

The body holds one instruction or label per line. The last instruction is `ret` or `jmp`. Unreachable code and unused labels are errors.

## 2. Registers and values

- Body code uses machine register names: `rax`/`eax`/`ax`/`al`, and so on. The name gives the width. `ah bh ch dh` do not exist here.
- Value types: `u8 u16 u32 u64`, on a register of the same width. `in dl = want: u8` says nothing about the rest of `rdx`; reading `rdx` is then `E-JUNK`.
- A register not listed in `in` holds junk. Reading junk is an error. `xor eax, eax` (any register with itself) is allowed and gives 0.
- Writing a 32-bit register zeroes the upper 32 bits. Writing 8 or 16 bits leaves the rest as it was.
- `rsp` changes only through `push`, `pop`, `call`, `ret`. It equals its entry value at `ret`.
- Everything not listed in `clobber` or `out` keeps its entry value.

## 3. Memory

A **region** is a range of bytes this block may touch. Regions come only from pointer inputs:

| Type | Permission |
|---|---|
| `&[T; len]` | read only, shared; may overlap other `&` regions |
| `&mut [T; len]` | read and write; overlaps no other region, no code, no stack |

`T` is `u8 u16 u32 u64` (little-endian; any alignment). `len` is an entry name or a number, counted in elements.

- A pointer register is (region, byte offset). `add`, `sub` and `lea` with an integer move the offset and keep the region.
- Address forms: `[base]`, `[base + d]`, `[base + index]`, `[base + index*s + d]`, with `s` 2, 4 or 8. `base` is a pointer, `index` a 64-bit integer.
- Always write the size: `byte`, `word`, `dword`, `qword`.
- **Bounds rule.** An access of `s` bytes at offset `off` in a region of `B` bytes is legal only if `s <= B` and `off <= B - s`. This is proved for every input. There is no hidden run-time check.
- A pointer cannot be compared, stored to memory, returned, or made from an integer. A `u64` loaded from memory is an integer, not a pointer.
- An empty region (`len` 0) allows no access; its pointer may hold any value.

Callers guarantee that a region is mapped, does not wrap around the address space, and is not changed by anyone else during the call.

## 4. Instructions

Only these exist. Anything else is `E-INSTR`. Destination first. At most one memory operand. `r` register, `m` memory, `i` constant. Two-operand forms use equal widths, except where noted.

| Instruction | Forms | Flags afterwards |
|---|---|---|
| `mov` | r,r · r,m · m,r · r,i · m,i | unchanged |
| `movzx` | r32, r8/m8/r16/m16 | unchanged |
| `lea` | r64, address | unchanged |
| `bswap` | r32 or r64 | unchanged |
| `push` `pop` | r64 | unchanged |
| `add` `sub` `cmp` | r,r · r,m · m,r · r,i · m,i | cf zf sf of |
| `adc` `sbb` | r,r · r,m · r,i | read cf; set cf zf sf of |
| `neg` | r | cf zf sf of |
| `and` `or` `xor` `test` | r,r · r,m · m,r · r,i · m,i (`test`: no r,m) | zf sf; cf = of = 0 |
| `not` | r | unchanged |
| `imul` | r64,r64 · r64,m64 | cf of; zf sf unknown |
| `mul` | r64 (result in rdx:rax) | cf of; zf sf unknown |
| `shl` `shr` `sar` | r, constant 1..width-1 | cf zf sf; of unknown |
| `rol` `ror` | r, constant 1..width-1 | cf; zf sf unchanged; of unknown |
| `cmove` `cmovne` `cmovb` `cmovae` | r64,r64 | unchanged |
| `jmp` `je` `jne` `jb` `jae` `jbe` `ja` `jl` `jge` `jle` `jg` | label | unchanged |
| `call` | block name | unknown |
| `ret` | none | unchanged |

- `jb jae jbe ja` compare unsigned; `jl jge jle jg` signed. Reading an unknown flag is `E-FLAG`.
- Constants are sign-extended from 32 bits, except `mov r64, i`, which takes any 64-bit value.
- Each line encodes to exactly one instruction with one fixed encoding: the shortest form in the encoder table. Jump sizes are chosen shortest-first by a fixed rule and shown in the listing.
- There is no `div`, no string instruction, no float or vector instruction, no macro.

Milestone 1 implements only: `mov movzx xor test add cmp je jb jbe ret`.

## 5. Control flow

- `@name:` is a label. Jumps to it go **forward** only.
- `loop @name` starts a loop. It emits nothing. Its last jump back to `@name` ends the loop's range. Only code inside that range may jump back to it, and nothing may jump into the middle of a loop from outside.
- After `loop` come `inv EXPR` lines (one or more) and exactly one `dec EXPR`.
  - `inv` must be true each time control reaches the loop head, including the first. Each `inv` may rely on the ones above it.
  - `dec` must get strictly smaller (unsigned) on every jump back. That proves the loop ends.
- In `inv` and `dec`, a register name means its current value.
- At the loop head the checker forgets registers and regions that the loop writes, and remembers the rest. Do not restate unchanged facts such as `rdi`. Do state everything you need about what the loop changes.
- `inv` holds at the head, so for a loop entered only when `n > 0`, write `rcx < n`, not `rcx <= n`.

## 6. Contract expressions

```text
EXPR  = forall x in A..B: EXPR | OR [=> EXPR]        forall covers A <= x < B and runs to the end of the line
OR    = AND {|| AND}      AND = CMP {&& CMP}      CMP = ! CMP | SUM [== != < <= > >= SUM]
SUM   = MUL {+ - MUL}     MUL = ATOM {* ATOM}     ATOM = number | MAX | name | register | REGION[SUM] | old REGION[SUM] | ( EXPR )
```

- All values are unsigned 64-bit. Smaller values are zero-extended. `MAX` is 2^64 - 1.
- `dst[i]` is element `i` now (at `ret` in a `give`). `old dst[i]` is element `i` on entry. `old` on a read-only region is an error; it cannot change.
- **Contracts may not overflow.** `+`, `-`, `*` must not wrap, and an index must be in range, for every input. Otherwise `C-UNDEF`. The right side of `=>` and `&&` is judged assuming the left side; the right side of `||` assuming the left is false; a `forall` body assuming its range. So `n > 0 && buf[n - 1] == 0` is fine and `buf[n - 1] == 0` alone is not.
- Register names are allowed only in `inv` and `dec`.

## 7. What gets checked

Every block gets a level. A level is granted only when every obligation below it is proved.

| Level | Granted when |
|---|---|
| none | Something in L0 failed. The block cannot be built. |
| L0 safe | Types, bounds, permissions, clobbers, flags, stack and callee requirements all check. |
| L1 tested | L0, and the contract held on generated inputs. The report gives the seed and the count. |
| L2 proven | L0, and every `inv`, `dec`, `give` and callee `need` is proved by the solver, and the contract passes the strength check. |
| L3 | Reserved. L2 plus the encoded bytes checked against the instruction model. |

- L0 does not promise that the block ends or gives the right answer.
- **L0 uses only facts that do not mention memory contents.** If safety depends on a value read from memory, compare it in code. A `need`, `inv` or callee `give` that mentions `REGION[...]` is ignored for L0.
- The solver has a fixed step budget, not a time limit. Running out is `E-UNKNOWN`, never a pass.
- `check` uses one solver. `build` grants L2 only if a second solver agrees on every obligation; a disagreement is `E-UNKNOWN`.

**Contract checks**, run on every block before L2:

1. **Possible.** Some input satisfies all `need` lines, else `C-VACUOUS` and the block is rejected.
2. **Defined.** No contract line can overflow or index out of range, else `C-UNDEF`.
3. **Strong.** If two different results satisfy the contract for the same input, it is too weak: `C-WEAK`, with both results shown. "Result" means every `out` and every byte of every `&mut` region. Deliberate freedom is declared with `loose`.
4. **Mutation.** The tool breaks the code in small ways and runs the results. A broken version that behaves differently and still satisfies the contract is reported as `C-MUTANT`.
5. **Challenge.** Another agent, given only the task text and the header, submits wrong code. If wrong code reaches L2, the contract is sent back.

Checks 1 to 4 cannot tell that a strong contract asks for the wrong thing. Only check 5 and task examples address that.

## 8. Calls

`call name` uses registers as they stand. The callee's `in` registers must hold values of the right kind, and:

- each region passed must fit: offset + length stays inside the caller's region (`E-CALL`);
- a `&mut` region passed must come from a `&mut` region and must not overlap any other region passed;
- the callee's `need` lines must hold;
- the caller's `stack` covers 8 bytes plus the callee's `stack`.

Afterwards the callee's `out` and `give` are known, its `clobber` registers are junk, and memory it was not given is unchanged. Only the callee's header is used, never its body. Recursion is not allowed.

## 9. Editing

- A block's name is its stable ID. Renaming is its own operation.
- The tool computes two fingerprints from canonical text (SHA-256, first 16 hex digits shown): `rev` for the whole block and `crev` for the header. They are never written in the source.
- An edit replaces one block and must name the `rev` it was based on. If the block has changed, the edit fails with `E-STALE` and returns the current text. If a callee's `crev` changed since it was read, the edit fails with `E-STALE-DEP`.
- Body, `inv` and `dec` can be edited freely. **Any header change, any `loose` line and any trusted block needs a separate approval** by an agent other than the implementer. It is written to an append-only log with old `crev`, new `crev`, both agents and the reason. Until then the block stays at its old header.
- There is one canonical form: two-space indent, single spaces, sorted clobbers, numbers in decimal below 65536 and lowercase hex from there. The tool rejects other spellings and returns the canonical text.

## 10. Trusted blocks

`trusted block name` will allow hardware access and unchecked operations, with a `why "..."` line. Not in v0.1: any use is `E-TRUSTED`.

## 11. Tool output

One JSON object. Same input, same output. No timings or paths unless asked.

```json
{"v":1,"ok":false,
 "blocks":[{"id":"copy_over","rev":"<16 hex>","crev":"<16 hex>","level":null,"contract":"strong",
   "errors":[{"code":"E-BOUNDS","line":16,"text":"movzx eax, byte [rsi + rcx]",
     "region":"src","offset":1,"size":1,"bytes":1,
     "example":{"kind":"run","in":{"n":1},"at":{"rcx":1}},
     "repairs":[{"line":20,"from":"jbe @next","to":"jb @next","checked":true}]}]}],
 "trusted":[],
 "assumed":["instruction-model","encoder","checker","solver","caller-regions-valid","no-concurrent-writes","stack-available"]}
```

- `example.kind` is `run` when executing the block on that input really fails, or `step` when the solver only found a loop state that your `inv` lines allow. A `step` usually means a missing `inv`. The tool looks for the smallest `run` first.
- A repair marked `checked` was re-checked and removes the error. It never edits a header.

| Code | Meaning | Usual fix |
|---|---|---|
| `E-PARSE` `E-CANON` | not valid, or not canonical | use the returned text |
| `E-INSTR` | instruction or form not in section 4 | rewrite with listed ones |
| `E-JUNK` `E-FLAG` | reads an unknown register or flag | set it first |
| `E-PTR` | pointer used in a way section 3 forbids | keep pointers in registers |
| `E-BOUNDS` | access may leave its region | fix the compare, or add an `inv` |
| `E-WRITE` | write to a `&` region | write elsewhere |
| `E-CLOBBER` `E-STACK` `E-OUT` | header does not match what the body does | save the register, or propose a header change |
| `E-FLOW` | jump breaks section 5 | use `loop` for backward jumps |
| `E-INV` | `inv` false on entry or after a pass | the report says which |
| `E-DEC` | measure does not shrink | fix the step or the measure |
| `E-CALL` | callee requirement not met | check sizes before the call |
| `E-GIVE` | contract not met at a `ret` | fix code, or strengthen `inv` |
| `E-UNKNOWN` | solver budget ran out | simplify, or add an `inv` |
| `E-STALE` `E-STALE-DEP` | changed since you read it | re-read, redo |
| `E-TRUSTED` | trusted block without approval | request review |
| `C-VACUOUS` `C-UNDEF` `C-WEAK` `C-MUTANT` | contract checks, section 7 | propose a header change |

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

**Accepted, L2.** A parser for a message whose first byte is the payload length. It checks the length against both buffers, then calls `copy`, relying only on `copy`'s header.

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

Pointers stored in memory, linked structures, allocation and ownership transfer (so no allocators yet), trusted blocks, hardware access, bit operations in contracts, blocks that run forever, threads, recursion, vector instructions, any timing or side-channel claim, any CPU other than x86-64.
