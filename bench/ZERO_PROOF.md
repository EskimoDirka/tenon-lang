# Zero with a proof: checked x86-64 machine code and what it computes

You write machine code as hex bytes, state what it must do, and give a loop invariant and a falling measure for every loop. `prove` first checks memory bounds, loops, stack and saved registers, then asks SMT solvers whether every path meets your `ensures` lines. `helper help TOPIC` prints Zero's own documents: `prove-short`, `prove`, `guide`, `targets`, `errors`, `proofs`, `isa` or `contracts`.

## The file

```text
ensures result.r == n && frame_outside(buf, 0_u64, n)
ensures (forall i in [0_u64, n): u8_post(buf, i) == 0_u8)
inv 0x07: reg(rdi:u64) == buf && reg(rsi:u64) == n && reg(rax:u64) < n
inv 0x07: frame_outside(buf, 0_u64, reg(rax:u64))
inv 0x07: (forall i in [0_u64, reg(rax:u64)): u8_post(buf, i) == 0_u8)
rank 0x07: n - reg(rax:u64)
code:
0000: 31 c0          ; xor eax, eax
0002: 48 85 f6       ; test rsi, rsi
0005: 74 0c          ; jz done
0007: c6 04 07 00    ; loop: mov byte [rdi+rax], 0
000b: 48 ff c0       ; inc rax
000e: 48 39 f0       ; cmp rax, rsi
0011: 72 f4          ; jb loop
0013: c3             ; done: ret
```

- One instruction per line after `code:`, `offset: bytes ; comment`. Offset and comment are optional, but jumps need right displacements: `target - end of the jump`.
- `inv OFFSET:` and `rank OFFSET:` name the first instruction of the loop, the target of its backward jump. Several `inv` lines for one loop are joined. A line that starts with a space continues the one before.

## Expressions

- Every number needs its type: `0_u64`, `13_u8`, `0xffffffffffffffff_u64`. Types never mix: `zext_u64(x)` and `trunc_u8(x)` convert. Arithmetic wraps. `+ - * / % & | ^ << >>`, `== != < <= > >=` (unsigned), `&& || !`.
- `(if c then x else y)`, `(forall i in [lo, hi): e)` and `(exists i in [lo, hi): e)` need their outer parentheses.
- Parameters by name (a pointer is its address), `result.r` for the return value in `ensures`, `reg(rax:u64)` or `reg(al:u8)` for the register now, in `inv` and `rank` only.
- `u8_pre(p, off)` and `u64_pre(p, off)` read memory at entry, `u8_post(p, off)` and `u64_post(p, off)` read it now: at the return in `ensures`, at the loop head in `inv`. `p` is a pointer parameter and **`off` counts bytes**, so word i is `u64_pre(p, 8_u64 * i)`.
- Folds: `fold sum(buf, n): 0_u64; acc + zext_u64(elem)` defines `fold.sum(i)`, the value after the first i elements. In `inv` say `reg(rax:u64) == fold.sum(reg(rdx:u64))`.

## Stating memory

- `mem_unchanged_all()`: no byte of memory changed, except the private stack. For routines that only read, in `ensures` and in every `inv`.
- `frame_outside(p, off, len)`: nothing changed outside these bytes. For routines that write one region.
- With more than one region written, neither is true. Say what every element of each region is. An `inv` must then also say that the return address is intact, `u64_post(p, entry(rsp:u64) - p) == u64_pre(p, entry(rsp:u64) - p)`, and that what the rest of the loop reads is unchanged.
- An `inv` keeps only what it says. State every register that later code uses, also those that never change, and for a region that is changed in place, what the part not reached yet holds.

## The contract

It is given and fixed. For each pointer it says the register, read or readwrite, and `span_bytes`: the length of the region, as a constant or a parameter register, sometimes times an element size. Integer parameters that are lengths are at most 4096; others may be any value. The body may overwrite `rax rcx rdx rsi rdi r8` to `r11` and flags; `rbx rbp r12` to `r15` must be saved with `push` and restored.

## Instructions

Allowed: `mov movzx movsx movsxd lea add sub and or xor inc dec neg not imul mul div cmp test`, `shl shr sar rol ror`, `setcc cmovcc`, `jmp jcc` (short and near), `push pop ret nop`, `cqo xchg`. Refused with `opcode-not-allowed`: `adc sbb bswap bt bsf popcnt leave`, string instructions, `syscall`, indirect jumps, SSE. So make a carry with `cmp` and `setb`, and reverse bytes with shifts.

## Bounds: compare the index with that region's own length

- Before each access, compare the index register with **the register that holds the length of that region**, and leave if it is not below: `cmp r8, rsi` / `jae out` / `mov byte [rdi+r8], 0`.
- **If the index does not start at 0 or at a small number, do the same compare once before the loop too,** for example `cmp rdx, rsi` / `jae out` before `mov r8, rdx`. Without it the compare inside the loop is not enough.
- The checker does not combine facts. With `len <= cap` checked first and only `r8 < len` in the loop, an access to a region of `cap` bytes is refused. Compare with `cap` as well, even if it can never fail. This is the most common refusal, `illegal-memory-access` with "is not proven to cover".
- For a constant length, compare with the constant: `cmp r10, 255`. A byte loaded with `movzx` is known to be at most 255.
- For index `a + b`, form the sum with `mov r11, r9` and `add r11, r10`, then `cmp r11, r8`. A sum made by `lea r11, [r9+r10]` is not tracked. `lea` with a constant, such as `lea r9, [r8+1]`, is.
- For 8 bytes at `rcx`: `lea r8, [rcx+8]` / `cmp r8, rdx` / `ja out`.
- For records of 3 bytes (length `3 * n`), do not compute an index such as `3 * i`: move the pointer by a constant beside the counter, once per pass. `cmp r10, r8` / `jae out`, read `[rcx]`, `[rcx+1]`, `[rcx+2]`, then `add rcx, 3` / `inc r10` / `jmp top`, with `r8` = n.
- Do not move a pointer by a value read from memory or a register. A copy of a length in another register works as well.
- When the task says `--smt-only`, there is no contract and none of these patterns is needed: the solvers check that every access stays in its region, from your path conditions and `inv` lines.

## Loops

- One counter register, written **once** in the body by `inc`, `dec`, `add` or `sub` with a constant, on every pass. Not once in each of two branches: let the branches meet first.
- The counter needs a bound where it is updated: compare it with a length on every pass. Counting down, also leave at zero before the `dec`, and compare the start value with a length before the loop:

```text
cmp rdx, rsi / ja out / mov r8, rdx
top: test r8, r8 / je out / dec r8
cmp r8, rsi / jae out / mov byte [rdi+r8], 0 / jmp top
```

- After `sub` of two registers the result has no bound: put `cmp r8, rsi` / `ja out` first in the loop, with `rsi` a length.
- Other registers that change in the loop, such as a second index, need their own compare before each use.
- Loops may be nested.

## Stack

Where paths meet, the stack must have the same depth and must have been used to the same extent: do not jump from before a `push` to after its `pop`; give that path its own `ret`. Locals use `sub rsp, N` with a multiple of 8, and constant offsets only, no index register.

## Answers

`REFUTED`: a condition is false. `open` names it: `vc_entry_*_inv` is the invariant on entry, `vc_loop_*_inv` after a pass, `*_ret` the `ensures` at a return. `counterexample` gives registers at entry (`s0_rdi`) and at the loop head (`sl_...`); it may be a state that only your `inv` allows, and then `inv` must say more. `UNKNOWN`: no answer in 60 seconds. Simpler or fewer quantifiers help. `VERIFY_FAILED`: the first check refused the code, with `verify_code`:

| `code` | Usual fix |
|---|---|
| `illegal-memory-access` | compare that index with that region's length right before the access |
| `non-monotone-back-edge` | one constant step on every pass, and a bound for the counter |
| `opcode-not-allowed` | use other instructions |
| `stack-imbalance` | same stack use on every path; restore saved registers |
| `entry-into-interior` `edge-out-of-range` `branch-target-mismatch` | recount the jump displacement |
| `unreachable-instruction` | remove it |

`source` in the answer names the line and shows its neighbours.
