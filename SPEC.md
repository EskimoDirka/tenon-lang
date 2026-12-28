# Tenon language reference, v0.1 draft

Status: DRAFT. This file is the source of truth: when code and SPEC.md disagree, that is a bug in one of them. The syntax is provisional until the format experiment (DECISIONS D2).

**This build** (milestone 2) has ten instructions: `mov movzx xor test add cmp je jb jbe ret`. Not in this build yet: the other instructions, calls, stack use, and `build` with a second solver. Sections marked *later* describe them.

Tenon is assembly for x86-64 with contracts. You write real instructions. The tool checks them and never adds, removes, reorders or replaces one.

```text
tenon check FILE [--seed N] [--stats]   check every block, print one JSON report
tenon run FILE BLOCK NAME=VALUE...      run a checked block on this CPU: n=5 src=text:hello or src=0x68656c6c6f
tenon list FILE BLOCK                   show the exact bytes of each instruction
tenon read FILE [BLOCK [--header]]      text and fingerprints, without checking
tenon edit FILE BLOCK WHO --base REV|new [--why TEXT]     new block text on standard input
tenon remove FILE BLOCK WHO --base REV --why TEXT
tenon review FILE                       open proposals and challenges
tenon approve|reject|dismiss FILE N --id KEYFILE --why TEXT
tenon challenge FILE BLOCK WHO --why TEXT NAME=VALUE... [--result NAME=VALUE... | --code FILE]
tenon key new KEYFILE                   make a key, print its public part
tenon key issue ISSUERFILE NAME PUBLIC  issuer only: certify that NAME has this key
tenon key accept KEYFILE NAME CERT ISSUER
```

`WHO` is `--id KEYFILE`, or `--as NAME` where there is no `tenon.trust` file (section 9). Section 9 covers `read` to `dismiss` and `key`, section 7 covers `challenge`. In `NAME=VALUE`, `NAME` is one of the block's own names. A region is given whole, lowest address first; `0x` is an empty one.

Exit status: 0 accepted, 1 rejected or failed, 2 bad usage. In `run`, a `&mut` region you do not give starts as zeros; `model_agrees` compares the CPU with Tenon's own model and is `null` when the regions total over 2048 bytes.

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

Header lines come in this order. `in`, `out`, `def`, `need`, `give`, `loose` may repeat or be absent; `clobber`, `stack` and at least one `give` are required.

| Line | Meaning |
|---|---|
| `in REG = name: TYPE` | `name` is the value of REG **on entry**. It never changes, even if REG does. Any order; a type may use a name declared on a later `in` line. |
| `out REG = name: TYPE` | `name` is the value of REG at `ret`. |
| `clobber REGS, flags` | Exactly the registers whose final value may differ from entry and which are not `out`. Comma-separated, 64-bit names even if only `eax` or `al` is written: `clobber rax, rcx, flags`. An input register you leave unchanged is not listed. `clobber none` if empty. Order: rax, rcx, rdx, rbx, rbp, rsi, rdi, r8 to r15, flags. |
| `stack N` | Exactly the most bytes used below the entry `rsp`, including return addresses of calls. |
| `def name = EXPR` | Shorthand usable in contract lines. Memory inside a `def` means memory on entry. It may use `in` names and earlier `def` names. |
| `need EXPR` | Must be true on entry. The caller proves it. |
| `give EXPR` | True at every `ret`. This block proves it. |
| `loose NAME` or `loose NAME[a..b]` | This output is deliberately not fixed by the contract: an `out`, a `&mut` region, or its elements `a` to `b - 1`. The range may use entry and `out` names and `def`s, not `REGION[...]`. Needs approval (section 9). |

The body holds one instruction or label per line. The last instruction is `ret` or `jmp`. Unreachable code and unused labels are errors.

## 2. Registers and values

- Body code uses machine register names: `rax`/`eax`/`ax`/`al`, and so on. The name gives the width. `ah bh ch dh` do not exist here.
- Value types: `u8 u16 u32 u64`, on a register of the same width. `in dl = want: u8` says nothing about the rest of `rdx`; reading `rdx` is then `E-JUNK`.
- A register not listed in `in` holds junk. Reading junk is an error. `xor eax, eax` (any register with itself) is allowed and gives 0.
- Where paths meet at a label, a register is known only if it is known on every way in.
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

- A pointer register is (region, byte offset). `add`, `sub` and `lea` with an integer move the offset and keep the region; the pointer is the first operand. The flags are unknown afterwards. An offset may leave the region as long as no access happens there.
- Address forms: `[base]`, `[base + d]`, `[base + index]`, `[base + index*s + d]`, with `s` 2, 4 or 8. `base` is a pointer and comes first, `index` a 64-bit integer, `d` a number from 1 to 2^31 - 1.
- Always write the size: `byte`, `word`, `dword`, `qword`.
- **Bounds rule.** An access of `s` bytes at offset `off` in a region of `B` bytes is legal only if `s <= B` and `off <= B - s`. This is proved for every input. There is no hidden run-time check.
- A pointer cannot be named in a contract line, compared, stored to memory, returned, or made from an integer. A `u64` loaded from memory is an integer, not a pointer.
- An empty region (`len` 0) allows no access; its pointer may hold any value.

Callers guarantee that a region is mapped, does not wrap around the address space, and is not changed by anyone else during the call.

## 4. Instructions

This build has only `mov movzx xor test add cmp je jb jbe ret`; the rest of the table is *later*. So there is no `jmp` or `jae` yet: skip forward with `je`, `jb` or `jbe`, and swap the operands of `cmp` for the opposite test. Anything else is `E-INSTR`. Destination first. At most one memory operand. `r` register, `m` memory, `i` constant. Two-operand forms use equal widths, except where noted.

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
- Constants are sign-extended from 32 bits, except `mov r64, i`, which takes any 64-bit value. Write a constant as an unsigned number of the operand's width; in 32- and 64-bit forms, write the last 32768 values as -32768 to -1.
- Each line encodes to exactly one instruction with one fixed encoding: the shortest form in the encoder table. Jump sizes are chosen shortest-first by a fixed rule and shown in the listing.
- There is no `div`, no string instruction, no float or vector instruction, no macro.


## 5. Control flow

- `@name:` is a label. Jumps to it go **forward** only.
- `loop @name` starts a loop. It emits nothing. Its last jump back to `@name` ends the loop's range. Only code inside that range may jump back to it, and nothing may jump into the middle of a loop from outside.
- After `loop` come `inv EXPR` lines (one or more) and exactly one `dec EXPR`.
  - `inv` must be true each time control reaches the loop head, including the first. Each `inv` may rely on the ones above it.
  - `dec` must get strictly smaller (unsigned) on every jump back. That proves the loop ends.
- In `inv` and `dec`, a register name means its current value.
- At the loop head the checker forgets registers and regions that the loop writes, and remembers the rest. Do not restate unchanged facts such as `rdi`. Do state everything you need about what the loop changes, including the part of a region already written. `old` values are never forgotten.
- The flags are unknown at a loop head.
- A pointer register cannot be named in `inv`, so walk memory with an index: keep `rdi` fixed and use `[rdi + rcx]`. If a loop moves a pointer, its offset is forgotten.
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
- Each `need`, `give` and `inv` line may rely on the lines of its kind above it, and `give` on `need`. Put `give r <= n` before `give forall i in 0..r: ...`.
- `forall` may only start a line, or follow `=>` or another `forall ..:`. It cannot sit under `!`, `&&`, `||` or in a `def`.
- `old` is allowed only in `give`, `inv` and `dec`.
- Register names are allowed only in `inv` and `dec`, and only when the register holds a known integer.

## 7. What gets checked

Every block gets a level. A level is granted only when every obligation below it is proved.

| Level | Granted when |
|---|---|
| none (`null`) | Something in L0 failed. The block cannot be built or run. |
| L0 safe | Types, bounds, permissions, clobbers, flags, stack and callee requirements all check. |
| L1 tested | L0, and every `give` held on small and generated inputs, including the numbers written in the header and their neighbours, run on the instruction model. The report gives the seed and the count, which must be at least 10 unless the block has no inputs. A run that does not end within the step limit is `unfinished` and also prevents L1. |
| L2 proven | L0, and every `inv`, `dec`, `give` and callee `need` is proved by the solver, the contract passes checks 1 to 3 below, and its header is approved and not under challenge. |
| L3 | Reserved. L2 plus the encoded bytes checked against the instruction model. |

- L0 does not promise that the block ends or gives the right answer.
- **L0 uses only facts that do not mention memory contents.** If safety depends on a value read from memory, compare it in code. A `need`, `inv` or callee `give` that mentions `REGION[...]` is ignored for L0. An `inv` without `REGION[...]` is itself part of L0.
- The solver has a fixed step budget, not a time limit. Running out is `E-UNKNOWN`, never a pass.
- `check` uses one solver. *Later:* `build` grants L2 only if a second solver agrees on every obligation; a disagreement is `E-UNKNOWN`.

**Contract checks**, run on every block before L2:

1. **Possible.** Some input satisfies all `need` lines, else `C-VACUOUS` and the block is rejected.
2. **Defined.** No contract line can overflow or index out of range, else `C-UNDEF`.
3. **Strong.** If two different results satisfy the contract for the same input, it is too weak: `C-WEAK`, with both results shown. "Result" means every `out` and every byte of every `&mut` region. Deliberate freedom is declared with `loose`. An element is free only if both results put it in a `loose` range.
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

Checks 1 to 4 cannot tell that a strong contract asks for the wrong thing. Only check 5 and task examples address that.

## 8. Calls (*later*)

`call name` uses registers as they stand. The callee's `in` registers must hold values of the right kind, and:

- each region passed must fit: offset + length stays inside the caller's region (`E-CALL`);
- a `&mut` region passed must come from a `&mut` region and must not overlap any other region passed;
- the callee's `need` lines must hold;
- the caller's `stack` covers 8 bytes plus the callee's `stack`.

Afterwards the callee's `out` and `give` are known, its `clobber` registers are junk, and memory it was not given is unchanged. Only the callee's header is used, never its body. Recursion is not allowed.

## 9. Editing

- A block's name is its stable ID. Renaming is its own operation.
- The tool computes two fingerprints from canonical text (SHA-256, first 16 hex digits shown): `rev` for the whole block and `crev` for the header. They are never written in the source.
- `tenon read FILE` lists each block's `rev`; with a block name it adds the text. `tenon edit` replaces one whole block, header included, and must name the `rev` it was based on, or `new` to add a block at the end. If the block has changed, the edit fails with `E-STALE` and returns the `current` text and `rev`; edits to other blocks do not matter. *Later:* if a callee's `crev` changed since it was read, the edit fails with `E-STALE-DEP`.
- An edit under an unchanged header is stored at once (`"applied":true`), even if the block then fails its checks. The answer includes the block's report in `block`; its line numbers count from the block's own first line. No other block is checked, so run `tenon check FILE` before relying on the whole file. *Later:* `tenon check FILE BLOCK...` checks only the named blocks, and an approved header change also checks the direct callers.
- **Any header change, any `loose` line and any removal needs approval** by an agent who has not written any version of the block. Give `--why`; the change is then stored as a numbered proposal and the file stays as it was. `tenon review` shows it, `tenon approve FILE N` applies it, `reject` closes it. If the block changed in the meantime, approval fails with `E-STALE`; propose again. A new block without `loose` needs no approval, unless a block of that name was removed before.
- To rename, add the new block and remove the old one.
- Everything is recorded in `FILE.log`, one JSON object per line, each with the hash of the line before. Never edit it. A log that breaks a rule is `E-LOG`. Once it exists, every header in the file must be the approved one, else `E-APPROVAL`. Without a log, the report lists `headers-unlogged` under `assumed`: nobody has vouched for the headers. With an unsigned one, it lists `agent-names`; with a signed one, `key-issuer`, and `issuer` holds the issuer's public key.
- **Approving, rejecting and dismissing need a signed log.** It starts when the program's folder, or one above it, holds `tenon.trust`: one line with the public key of an issuer. Every agent then has one key, certified by the issuer under one name, and signs each line it writes. A line without a certified signature is `E-LOG`. Without `tenon.trust`, `--as NAME` is only a claim: you can edit, propose and challenge, but nobody can approve.
- To get a key: run `tenon key new KEYFILE`, send the printed `public` value to the issuer, then run `tenon key accept` with the `name`, `cert` and `issuer` you get back. The certificate is not secret. Never show, copy, commit or lend the key file, and never ask for a second name.
- There is one canonical form: two-space indent, single spaces, sorted clobbers, numbers in decimal below 65536 and lowercase hex from there. The tool rejects other spellings and returns the canonical text.

## 10. Trusted blocks

`trusted block name` will allow hardware access and unchecked operations, with a `why "..."` line. Not in v0.1: any use is `E-TRUSTED`.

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
 "assumed":["instruction-model","encoder","checker","solver","caller-regions-valid","no-concurrent-writes","stack-available","headers-unlogged"]}
```

- `ok` is true only when every block is L2 with no errors and the text is canonical. `level` is `null`, `"L0"`, `"L1"` or `"L2"`. `contract` is `strong`, `weak`, `undefined`, `vacuous` or `unknown`.
- `tests` is like `{"seed":1,"passed":227}`, plus `failed` with an input if one broke the contract, and `unfinished` if some runs hit the step limit. `mutants` holds the counts of check 4. Both are `null` if the block did not get that far.
- Problems with the file itself are in a top-level `errors` list. With `E-CANON`, the field `canonical` holds the text to use instead.
- If a block fails L0, only its L0 errors and contract errors are shown.
- `example.kind` is `run` when executing the block on that input really fails, or `step` when the solver only found a loop state that your `inv` lines allow. A `step` usually means a missing `inv`. The tool looks for the smallest `run` first.
- A repair is one or two edits. After all of its edits the whole block passes; this was checked. It never edits a header. No `repairs` field means none was found, not that none exists.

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
| `E-STALE` `E-STALE-DEP` | changed since you read it | redo your change on the returned text |
| `E-APPROVAL` | header change that another agent has not approved, or a decision you may not make | keep the header, or propose with `--why` |
| `E-LOG` `E-FILE` | the approval log is damaged, forged or from another issuer; a file cannot be read or written | restore the log and `tenon.trust` from version control |
| `E-INTERNAL` | Tenon's own checks disagree | a Tenon bug; report it |
| `E-TRUSTED` | trusted block without approval | request review |
| `C-VACUOUS` `C-UNDEF` `C-WEAK` `C-MUTANT` `C-CHALLENGED` | contract checks, section 7 | propose a header change |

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

**Accepted, L2** (*later*: needs `call`). A parser for a message whose first byte is the payload length. It checks the length against both buffers, then calls `copy`, relying only on `copy`'s header.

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

**Rejected, `E-CALL`** (*later*). `read_msg` without the check against `len`: it believes the length in the message. Smallest failing input: `len` = 1, `cap` = 1, `msg[0]` = 1; `copy` would read `msg[1]`.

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
