# Zero in short: checked x86-64 machine code

You write machine code as hex bytes. `verify-leaf` decodes them and proves three things: every memory access stays inside its declared region, every loop ends, and the stack and callee-saved registers are restored. It does not check the result; the examples and tests do. `helper help TOPIC` prints Zero's own documents: `guide`, `targets`, `errors`, `proofs`, `isa` or `contracts`.

## The file

One instruction per line, `offset: bytes ; comment`. Offset and comment are optional, so you need not count offsets, but jumps need right displacements: `target - end of the jump`.

```text
0000: 31 c0          ; xor eax, eax
0002: 48 85 f6       ; test rsi, rsi
0005: 74 11          ; jz done
0007: 31 d2          ; xor edx, edx
0009: 0f b6 0c 17    ; loop: movzx ecx, byte [rdi+rdx]
000d: 48 01 c8       ; add rax, rcx
0010: 48 ff c2       ; inc rdx
0013: 48 39 f2       ; cmp rdx, rsi
0016: 72 f1          ; jb loop
0018: c3             ; done: ret
```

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
- A contract may measure two regions by two different lengths. Zero then bounds only the regions of the first length; the others are usable only on a path where the two lengths were compared equal.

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

## Refusals

| `code` | Usual fix |
|---|---|
| `illegal-memory-access` | compare that index with that region's length right before the access |
| `non-monotone-back-edge` | one constant step on every pass, and a bound for the counter |
| `opcode-not-allowed` | use other instructions |
| `stack-imbalance` | same stack use on every path; restore saved registers |
| `entry-into-interior` `edge-out-of-range` `branch-target-mismatch` | recount the jump displacement |
| `unreachable-instruction` | remove it |

`source` in the answer names the line and shows its neighbours.
