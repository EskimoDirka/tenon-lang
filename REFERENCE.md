# Tenon in short

x86-64 assembly with contracts. The tool checks every instruction and adds none. SPEC.md has every rule: `tenon help 7` prints its section 7, `tenon help E-INV` explains a code.

```text
tenon fmt FILE                          fix the spelling, before check
tenon check FILE                        done when it prints "ok":true, with every block at L2
tenon serve                             run it once: proofs are remembered, so checks after an edit are faster
tenon build FILE OUT                    once it is ok: prove it with two solvers, write OUT.s and OUT.h for C
tenon run FILE BLOCK --trace n=2 buf=0x0102   step through a block
tenon known FILE LINE                   what is known before a line
```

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

## Header, in this order

| Line | Meaning |
|---|---|
| `in REG = name: TYPE` | `name` is the value **on entry**, for good. Types: `u8 u16 u32 u64` in a register of that width, `&[T; len]` read only, `&mut [T; len]` read and write. `len` is an entry name or a number, in elements |
| `out REG = name: TYPE` | the value at `ret` |
| `clobber REGS, flags` | exactly what may differ from entry and is not `out`, by 64-bit name; order rax, rcx, rdx, rbx, rbp, rsi, rdi, r8 to r15, flags; or `none` |
| `stack N` | bytes used: 8 for each `push`, and 8 plus the callee's `stack` for a `call` |
| `def x = EXPR`, `def f(c) = EXPR` | shorthand in contracts: `def low(c) = c < 32`, then `!low(b[r])`. It reads memory as on entry |
| `need EXPR` | true on entry; the caller proves it |
| `seq s[0] = FIRST, s[k + 1] = STEP, k < END` | a sequence for `inv` and `give`: what a loop computes. STEP may use `k`, `s[k]` or earlier ones, memory on entry; it is defined whatever they are |
| `give EXPR` | true at every `ret`; you prove it. At least one |
| `secret NAME` | last: this input may not decide a jump or an address, else `E-SECRET`. Two lines can follow it, `reveal` and `wipe`: `tenon help 7` |

**The contract must fix one result for each input:** every `out` and all elements of `&mut` regions, in every case. State also what stays the same: `give forall i in n..cap: d[i] == old d[i]`. Else `C-WEAK`.

## Expressions

- `forall x in A..B: EXPR` covers `A <= x < B`. It starts a line or follows `=>` or a `forall ..:`, never `&&`, `||` or `!`. `exists x in A..B: EXPR`, for some element, may not follow `forall`.
- Operators `=> || && ! == != < <= > >= & | ^ >> + - * / %` (brackets between different bit operators) and `(if C then A else B)`, constant `MAX` = 2^64 - 1, element `d[i]` now, `old d[i]` on entry. `old` is for `&mut` regions.
- All values are unsigned 64-bit. **Nothing may wrap or index outside a region, for any input,** else `C-UNDEF`. The left side of `=>` and `&&` protects the right side, and each line may rely on those above it. So `n > 0 && d[n - 1] == 0`, and `give r <= n` before `forall i in 0..r: ...`.
- A region has at most 2^56 bytes: its length plus 1 never wraps, an index is never `MAX`.
- `a[0..4]` on `u64`, or `b[i..i + 32]` on `u8`, is one 256-bit number, first element lowest. It takes `+ - * &`, comparisons, `if`, and `% P`, P written out: 2^k or just below.
- Example: `seq x[0] = 0, x[k + 1] = x[k] ^ d[k], k < n`, then `inv rax == x[rcx]` and `give r == x[n]`.
- Only `inv` and `dec` may name registers that hold a number.

## Body

- One instruction or label per line, no comments. The last is `ret` or `jmp`. One empty line between blocks.
- `@name:` is a label, reached only by jumps **forward**. `loop @name` starts a loop, and only code in the loop jumps back to it. Then come one or more `inv` lines and one `dec`.
- `inv` is true each time the head is reached, also the first. Under an entry test `n > 0`, write `rax < n`, not `<=`. `dec` gets smaller on every pass.
- **At a loop head the checker forgets every register and region that the loop writes.** Say all you need about them in `inv`: the part written and the part untouched.
- Pointers stay in registers: do not compare, store or name them in contracts. Walk memory with an index: `[rdi + rax]`.
- Memory: `[base]`, `[base + d]`, `[base + index*s + d]`, pointer first, `s` 1 (not written), 2, 4 or 8, `d` positive, always with `byte`, `word`, `dword` or `qword`. At most one memory operand.
- **Bounds are proved from numbers, never from memory contents.** Compare a length that you read from memory in code before you use it. Write number facts as `need` and `inv` lines of their own, without `REGION[...]`.
- Registers not listed in `in`, the upper part of a narrow `in`, and the flags on entry, at a loop head and after a `call` are junk. Reading junk is an error. A 32-bit write zeroes the upper half; an 8- or 16-bit write keeps the rest.
- `rsp` cannot be named. `push` and `pop` pair up on every path.

## The 44 everyday instructions

| | Forms (r register, m memory, i constant) | Flags afterwards |
|---|---|---|
| `mov` | r,r r,m m,r r,i m,i | kept |
| `movzx` | r32, from r8 m8 r16 m16 | kept |
| `lea` | r64, address; also with numbers | kept |
| `add` `sub` `cmp` | r,r r,m m,r r,i m,i | all set |
| `and` `or` `xor` `test` | the same; `test` has no r,m | zf sf set, cf = of = 0 |
| `adc` `sbb` | r,r r,m r,i | all set |
| `neg` `not` | r | `neg` sets all, `not` keeps |
| `imul` | r64,r64 r64,m64 | cf of |
| `mul` | r64: rdx:rax = rax * r | cf of |
| `div` | r64: rax / r in rax, rest in rdx; first `xor edx, edx` | junk |
| `shl` `shr` `sar` | r, constant 1..width-1 | cf zf sf |
| `rol` `ror` | r, constant 1..width-1 | cf set, zf sf kept |
| `bswap` | r32 r64 | kept |
| `push` `pop` | r64 | kept |
| `cmove` `cmovne` `cmovb` `cmovae` | r64,r64 | kept |
| `rep movsb` `rep stosb` | copy `rcx` bytes from `[rsi]` to `[rdi]`; fill them with `al`. Pointers end behind the bytes, `rcx` = 0 | kept |
| `jmp` `je` `jne` `jb` `jae` `jbe` `ja` `jl` `jge` `jle` `jg` | label | kept |
| `call` `ret` | block name; none | junk after `call` |

`jb jae jbe ja` are unsigned. Constants are sign-extended from 32 bits, except in `mov r64, i`; write -1 for all ones. Numbers from 65536 on are hex: `0x10000`. No floats. Vectors: `tenon help vectors`. Returned pointers, `live` lines: `tenon help pointers`.

## Calls

`call name` runs a block of the same file. Its `in` registers must hold what they ask for, its `need` lines must hold, and a region must fit inside yours; a `&mut` one overlaps no other. Afterwards you know its `out` registers and `give` lines. Its `clobber` registers and the flags are junk, and they belong in your `clobber` unless you save them with `push` and `pop`. No recursion.

## When check says no

`example` is an input that breaks the rule: kind `run` really fails, kind `step` is a loop state that your `inv` lines allow, so one is missing. `repairs` are edits that were checked to work; `tenon help 9` tells how to apply one by number.

| Code | Usual fix |
|---|---|
| `E-CANON` | run `tenon fmt FILE` |
| `E-BOUNDS` | fix the compare, or add an `inv` about numbers |
| `E-INV` `E-GIVE` | fix the code, or say more in `inv` |
| `E-JUNK` `E-FLAG` | set it first, or save it before the `call` |
| `E-CLOBBER` `E-STACK` | make the header match the body |
| `E-CALL` | check sizes before the call |
| `E-UNKNOWN` | the solver ran out: simplify, or add an `inv` |
| `E-SECRET` | compute both results and choose with `cmov` |
| `C-WEAK` | see the two results it shows; add the missing `give`. If it found none, state the rule with entry values, `old d[i]` |
| `C-UNDEF` | put the condition before `=>` or `&&` |

Changing blocks in a shared file, approvals and challenges: `tenon help 9`.
