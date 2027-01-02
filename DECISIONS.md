# Tenon decisions

Status: v0.1 in progress, 2026-12-28. Milestones 1 (D17 to D23), 2 (D24 to D30) and 3 (D35 to D40) are built, and milestone 4 (D41 to D47) is measured. Tenon goes on (D48). Speed against Rust is measured and planned (D60 to D72). Known gaps are in GAPS.md. D31 and D32 plan what comes next, and what they list for milestone 3 is done. Newest decisions go at the end; a reversed decision stays, marked "replaced by".

Evidence labels: **proven** (machine-checked proof), **tested** (we ran it), **sourced** (someone else's published claim, linked), **assumed** (our judgement).

"Throwaway check" means a Python script that turned the sample programs into solver questions. It is not the compiler, has not been reviewed, and is kept only so the results can be repeated (`evidence/`). It ran on one Intel Xeon 2.1 GHz cloud machine.

## D1. Build Tenon, with an early stop point against Zero

- **Options:** (a) stop and use Zero; (b) build only contract checks on top of Zero; (c) build Tenon through milestone 4, then compare with Zero and decide.
- **Choice:** (c). Decided by Ron on 2026-12-28.
- **Why:** On 2026-12-28 Zero 0.20.0 already checks agent-written x86-64 bytes for memory bounds and proves functional contracts with a solver. Tested: it proved its own `memcpy` in about 2.4 s. Also tested: it still said `PROVED` after we deleted the line of the specification that says the bytes are copied. So the contract-strength gap is real in the closest tool; the "typed, verified assembly for agents" gap is mostly not.
- **Cost of being wrong:** milestones 1 to 4 of work.
- **Stop rule:** if at milestone 4 agents do no better in Tenon than in Zero on success or tokens, move the contract checks to Zero and stop the language.
- **Status:** the stop point was reached at milestone 4, and Ron chose to continue on 2026-12-28 (D48).

## D2. Agents write plain text; edits are addressed by block

- **Options:** (a) plain text; (b) JSON or another structured tree; (c) edit operations on a stored program graph.
- **Choice:** (a) for content, with structured addressing: replace block X, based on version Y.
- **Why:** Sourced: models scored lower when returning code inside JSON ([aider, 2024](https://aider.chat/2024/08/14/code-in-json.html)); editing by named program unit instead of by matching text helped most models ([CodeStruct, 2026](https://arxiv.org/pdf/2604.05407)). Both studies use mostly Python, and the first uses 2024 models.
- **Against:** text needs a parser and a canonical-form check. A graph cannot be malformed.
- **Status:** tested at milestone 4 (D47): text stays. The rule was to switch only if another form gains 10 points of success, or matches success with 25% fewer tokens, and the 95% interval excludes zero. Neither did.

## D3. Registers: physical names in code, names for entry values in contracts

- **Options:** (a) physical registers only; (b) virtual names with a register allocator; (c) physical registers in the body, plus names bound to entry values in the header.
- **Choice:** (c).
- **Why:** (b) hides which register is used and can insert spills, against priority 2. (a) makes contracts awkward once a register changes. With (c) a name always means one fixed value.
- **Against:** agents must track register pressure themselves. Revisit if benchmark failures cluster there.

## D4. Memory: regions from pointer inputs, writable regions never overlap

- **Options:** (a) one flat byte array and explicit "these don't overlap" facts, as Zero does; (b) Rust-like shared and exclusive regions; (c) full separation logic.
- **Choice:** (b). Each region is its own array for the solver.
- **Why:** Non-overlap comes from the type, so the solver never reasons about aliasing. Out-of-region writes are impossible once bounds check, so "nothing else changed" needs no contract line. Models already know the `&` / `&mut` notation (assumed to help).
- **Cost:** overlapping copies (`memmove`) and linked structures cannot be written in v0.1. **Allocators, one of the stated first uses, wait for D13.**

## D5. Contract arithmetic is 64-bit and may not overflow

- **Options:** (a) wrap silently like the machine; (b) unbounded integers; (c) 64-bit, and an overflow in a contract is an error.
- **Choice:** (c).
- **Why:** (a) lets `n - 1` quietly become 2^64 - 1 when `n` is 0. (b) mixes two number systems, which is slow for solvers. (c) stays in one fast theory. Tested: the throwaway check rejects `forall i in 0..n + 1` with `C-UNDEF`.

## D6. Loops state only what they change

- **Options:** (a) full machine state at every label, as in classic typed assembly; (b) infer invariants; (c) written invariants, with unchanged registers and regions carried over automatically.
- **Choice:** (c).
- **Why:** (b) can fail for reasons an agent cannot see. (a) costs tokens: Zero's memcpy proof hints restate the unchanged registers in each loop.
- **Watch:** "unchanged" is only sound if every way into the loop agrees. Our first throwaway check missed this. The compiler needs a rejection test for it.

## D7. L0 uses the solver, but never memory contents

- **Options:** (a) syntactic checks plus run-time bounds checks; (b) solver over everything; (c) solver over register arithmetic only.
- **Choice:** (c).
- **Why:** (a) inserts hidden instructions. (b) lets a failed functional proof undermine safety. With (c), L0 has no `forall` and no arrays, so it is decidable.
- **Consequence:** the solver is in the trusted base even for L0. Safety that depends on a value in memory needs a compare in the code.

## D8. Instructions: 41 scalar integer instructions, 10 of them in milestone 1

- **Options:** (a) about 40 scalar; (b) add SSE2/AVX2; (c) start with 10 and grow on demand.
- **Choice:** (a) as the v0.1 list, delivered as (c).
- **Why:** 41 covers loops, multi-word arithmetic and calls. No `div`: it can fault and its timing depends on data. No vectors yet: each lane form multiplies the instruction model we must trust.
- **Cost:** no competitive bulk copy or modern crypto speed in v0.1.

## D9. Encoder: our own small table, checked against others

- **Options:** (a) our own table for 41 instructions; (b) the `iced-x86` Rust crate; (c) call an external assembler.
- **Choice:** (a), with `iced-x86` and `objdump` as independent decoders in tests.
- **Why:** the encoder is trusted, so small wins. `iced-x86` supports the whole instruction set and says it is tested against several assemblers and disassemblers ([docs](https://docs.rs/iced-x86/latest/)); that makes it a good referee and a large thing to trust. Our forms are few enough to test every one.

## D10. Solver: Z3 for the edit loop, Bitwuzla must agree at build

- **Options:** (a) Z3; (b) Bitwuzla; (c) cvc5, which can also emit proofs.
- **Choice:** (a) with a step budget for `check`; `build` also requires Bitwuzla to agree before reporting L2.
- **Why Z3 first:** its `rlimit` counts steps, so results repeat. The [Bitwuzla manual](https://manpages.debian.org/testing/bitwuzla/bitwuzla.1.en.html) lists limits in time and memory, and step limits only for its local-search engine, so its borderline results could vary.
- **Why Bitwuzla second:** it solved the most problems in this category at [SMT-COMP 2025](https://smt-comp.github.io/2025/results/qf_abv-single-query). Tested on our samples: roughly 2 to 4 times faster than Z3, and no disagreement on the 167 questions we could load into it. Another 27 failed to load through our script and are untested.
- **Speed:** tested, the five samples took 0.01 to 0.25 s each with Z3 in the throwaway check. That is byte loops of up to 14 instructions, so it does not show we meet 1 second on real code.
- **Later:** cvc5 [counts steps too](https://cvc5.github.io/docs/latest/resource-limits.html) and is the route to checkable proofs. Reconsider at milestone 7.

## D11. Contract strength is a proof, not only a mutation score

- **Options:** (a) mutation testing; (b) prove that the contract allows only one result per input; (c) both plus a challenger agent.
- **Choice:** (c). The one-result proof is a new hard gate. Mutation testing still runs on every block, as the project rules require.
- **Why:** this adds to the original plan. Tested: for a copy whose contract forgets the rest of the buffer, all 25 mutants were either caught or equivalent, so mutation testing said the contract was fine. The one-result check found the hole at once. Mutation still matters in two places: where `loose` allows freedom, and as a cross-check, because a surviving mutant of a one-result contract would mean our own checker is wrong.
- **Credit:** [Quod](https://github.com/quod-lang/quodlang) and [DafnyCert](https://arxiv.org/pdf/2611.15548) already do this for high-level code. We did not invent it.
- **Limit:** a contract can be strong and wrong. Tested: "fill `dst` with zeros" passes every automatic check. Only the challenger and task examples can catch that.

## D12. Who may change what

- **Options:** (a) one agent writes everything; (b) header changes need a second agent; (c) separate agents for contract, code and challenge.
- **Choice:** (c), enforced by header fingerprints and an append-only approval log.
- **Limit:** a local tool can check that two approvals carry different agent identities. It cannot check that the agents think independently. D33 adds the proof of identity. That reviews help is assumed; first measured at milestone 2.
- **Trusted base:** a change to the instruction model, encoder or checker cannot be in the same commit as Tenon programs that depend on it. CI enforces this (D30).

## D13. No ownership transfer in v0.1

- **Options:** (a) borrow for the length of a call only; (b) owned regions that can be passed, split and returned; (c) pointers stored in memory with full tracking.
- **Choice:** (a) now, (b) at milestone 6 with a bump allocator as its test, (c) not planned.
- **Why:** (a) is enough for parsers, crypto and hot loops, and is the smallest thing to get right.

## D14. The instruction model is tested on hardware from milestone 1

- **Options:** (a) trust the manual; (b) compare with an existing formal model; (c) run each form on a real CPU with random and edge-case inputs and compare all registers and flags.
- **Choice:** (c) as a gate for every instruction form; (b) for a second opinion before milestone 7.
- **Limit:** testing shows agreement on tried inputs, on the CPUs we have. It is not a proof.
- **CPUs** (tested, 2026-12-29): the online tests run on whatever CPU GitHub gives, and each log names it. So far AMD EPYC 7763, 9V74 and 9V45, and Intel Xeon 8370C, 8573C, 6973P-C and 6975P-C. On AMD, `tests/hardware.rs` ran 30 times, `tests/rep.rs` 27 times and `tests/vectors.rs` 22 times, on Intel 12, 8 and 7 times. No run found a difference from the model. For commit 2963fc1 all three ran on AMD (run 52524449453). The runs span several versions of the model.

## D15. Counterexamples must be real

- **Options:** (a) show the solver's answer; (b) re-run it first.
- **Choice:** (b). A failure is labelled `run` only if executing the block fails on that input; otherwise `step`.
- **Why:** tested: the solver's first answer for the broken copy was `n` = 13211731719356416, and its smallest was a loop state no real run reaches. Trying small inputs first gives `n` = 1.

## D16. Tests of agents use a reference without the answer

- **Options:** (a) give agents SPEC.md as shipped; (b) give them a copy with every example close to the task removed.
- **Choice:** (b), for milestone 1 and the benchmark.
- **Why:** SPEC.md shows the memory copy in full, so milestone 1 would otherwise only test copying text.
- **Milestone 0 result (tested, 2026-12-28):** 5 fresh Claude agents got SPEC.md with all copy programs removed, leaving `find_byte` as the only program. All 5 wrote a correct copy at the first attempt. All passed the throwaway check, including the one-result check, and ran correctly in 360 native calls.
- **What it does not show:** `find_byte` has the same loop shape as a copy, all 5 agents were the same model, and their answers were nearly identical. No agent ever had to use an error report. The benchmark needs tasks further from the examples.
- **Fixed as a result:** all 5 had to guess how `clobber` lists are separated. SPEC.md now says so, along with three smaller points.

## D17. Z3 runs as a separate program and reads text

- **Options:** (a) link Z3 through a Rust crate; (b) start the pinned Z3 binary and send SMT-LIB text; (c) write a small solver.
- **Choice:** (b), version 5.5.0, fetched by `tools/get-z3.sh` with a fixed checksum. Tenon refuses any other version.
- **Why:** no foreign code inside the checker, a crash cannot corrupt it, and the same text can go to Bitwuzla later. Only the exact answer `unsat` counts as proof; an error line, a timeout or a crash is `E-UNKNOWN`.
- **Cost:** a user needs a second binary. There is a 60 s backstop for a hung solver. It can only turn an answer into "unknown", but it is the one place where time matters.

## D18. One instruction model, used three ways

- **Options:** (a) separate models for the solver, the interpreter and the tests; (b) one function over terms that folds constants.
- **Choice:** (b). The checker calls it with symbolic values, the interpreter with constants.
- **Why:** the hardware test then exercises the same code the proofs rely on.
- **Gap this leaves:** the hardware test covers the constant case only. `tests/terms.rs` compares the symbolic form with Z3's own evaluation on random terms to cover the rest. Tested, not proven.

## D19. Each way into a loop is followed on its own

- **Options:** (a) merge the states at the loop head; (b) check the loop once per way in.
- **Choice:** (b).
- **Why:** it removes the flaw noted in D6 by construction, because there is nothing to merge. `tests/programs.rs` has two rejection tests for it.
- **Cost:** work grows with the number of paths. A block that needs more than 20,000 steps to walk is `E-UNKNOWN`. Revisit when real blocks hit this.

## D20. What a register holds is decided before the solver runs

- **Options:** (a) let the symbolic walk find junk and pointer misuse; (b) a separate pass that computes, for every line, what is known whichever way it was reached.
- **Choice:** (b).
- **Why:** junk, pointer and flag errors come back without a solver call, and do not depend on which path was tried first.
- **Cost:** a register known on only one path into a label counts as junk even if that path is the only possible one.

## D21. Accepted blocks are also run on small inputs

- **Options:** (a) trust the solver's yes; (b) interpret every accepted block on small inputs with all contract lines checked.
- **Choice:** (b). A disagreement is `E-INTERNAL` and the block gets no level.
- **Why:** it is cheap and catches bugs in our own checker. It is not L1: the inputs are few, and the report does not claim it.

## D22. Repairs must fix the whole block

- **Options:** (a) suggest the edit that removes the reported error; (b) suggest only edits after which the block reaches L2.
- **Choice:** (b), with one or two edits from a short list: another jump condition, or `<` for `<=` in an `inv`.
- **Why:** building it showed that the example in the first SPEC.md was wrong. For `copy_over`, changing `jbe` to `jb` alone leaves the block unsafe to accept, because `inv rcx <= n` is still too weak. Both edits are needed.

## D23. Contract checks 1 to 3 moved from milestone 2 to milestone 1

- **Why:** SPEC.md defines L2 as including them, so without them milestone 1 could not honestly report L2. Mutation testing and the challenger stay in milestone 2.

## Milestone 1 result (tested, 2026-12-28)

- **Agents:** 3 of 3 fresh Claude agents, given only `evidence/milestone1/REFERENCE.md`, wrote a memory copy that reached L2 at the first submission. Changing the last jump in each so that it runs one byte too far was rejected (`E-INV`, or `E-BOUNDS` when the invariant is loosened too), and that version really crashed beside an unmapped page.
- **What it does not show:** all three said that `find_byte` has almost the same shape as a copy, and nobody had to read an error report. They were told not to look outside their folder; nothing enforced it. Milestone 4 needs tasks further from the examples.
- **Would the tests notice a bug in Tenon?** We broke the trusted code in 12 ways, one at a time (`evidence/milestone1/sabotage.py`). The first round caught 9. The 3 misses led to new tests, which catch them, and to one real bug fix in reading the solver's answers (it turned a rejection into "unknown", never into an acceptance).
- **Speed:** 0.03 to 0.43 s per sample. A loop of 60 instructions took about 0.1 s with a trivial contract, so it says little about harder proofs. One machine, solver start included.
- **Not checked by a second solver** (D10); that comes with `build`.
- **CPU coverage:** one Intel Xeon at 2.1 GHz.
- **Not done then:** the D12 rule that trusted code and Tenon programs change in separate commits had no tool. It has one since milestone 2 (D30).

## D24. Mutation breaks results as well as code

- **Options:** (a) break instructions only; (b) also change single bits of a correct final result; (c) let an agent write the mutants.
- **Choice:** (b).
- **Why:** tested: on the weak copy contract, all 30 broken programs were caught or behaved the same, as in the design stage. Changing bits of correct results found the hole at once: 300 of 1,172 passed the contract.
- **How the two strength checks relate:** if the solver says a contract allows one result and a mutant shows two, one of them is wrong, so that is `E-INTERNAL`. If the solver cannot decide, a missed mutant is `C-MUTANT`.
- **Limit:** mutants run on small inputs and on up to 50 generated ones of at most 48 bytes. `same` means "no difference seen", not "equivalent".

## D25. L1 runs on the instruction model, not on the CPU

- **Options:** (a) native runs; (b) the interpreter that shares the instruction model with the prover.
- **Choice:** (b).
- **Why:** `check` then gives the same answer on every machine and never executes agent code. The hardware tests connect the model to the CPU.
- **Rules:** default seed 1, up to 200 generated inputs plus the small list. At least 10 distinct inputs, unless the block has none. A run that hits the step limit is not a pass and prevents L1, but does not contradict an L2 proof. Inputs include the numbers written in the header and their neighbours; without them, `x < 57` was never tried near 57.
- **Meaning:** L1 is reported for a block with a weak contract too. It says the contract held, not that it is a good one; `contract` says that.

## D26. `loose` needs both results to agree that a place is free

- **Options:** (a) a place is free if either result calls it loose; (b) only if both do.
- **Choice:** (b), the stricter one. It matters when the range depends on an output.
- **Also:** a range cannot read memory, must stay inside the region, and is part of the header, so it always needs approval. The mutation counts show the reviewer an example of what the freedom lets through.
- **Not checked:** whether a `loose` line frees more than the code needs. The reviewer has to judge that.

## D27. Approvals live in an append-only log beside the program

- **Options:** (a) git history and review rules; (b) signed approvals; (c) a hash-linked text log that is replayed and checked on every read.
- **Choice:** (c).
- **Why:** (a) ties the rule to one hosting service. (b) needs keys that agents would hold in the same place as their code, so it would look stronger than it is.
- **Rules, enforced on replay and not only on writing:** the approver is not the proposer and has never written the block. A block that was removed and added again needs approval unless nothing about it was ever logged. The log stores whole headers, not short fingerprints, because two texts with the same 64-bit fingerprint can be found with ordinary effort.
- **Limits:** agent names were claims, so one agent using two names got through; D33 closes this. Deleting the log, or cutting off its end together with the matching file, cannot be seen by the tool; `tools/check-commits.py` catches it in version control. A file that never had a log is `headers-unlogged`.

## D28. Edits lock the file, and failing code may be stored

- **Options:** (a) refuse edits that do not pass; (b) store them and report.
- **Choice:** (b) for bodies, under one lock per file, with the new file swapped in whole.
- **Why:** a block that does not pass affects no other block, and the report comes back in the same answer. Checking runs after the lock is released, so agents do not wait for each other's proofs.
- **Order:** log first, then file. A crash in between leaves a mismatch that `check` refuses.

## D29. A challenge is one confirmed input, and its meaning is a claim

- **Options:** (a) accept only wrong code that reaches L2; (b) also accept a wrong result that the contract allows, or a valid input that `need` refuses.
- **Choice:** (b).
- **Why:** a contract can be wrong by refusing valid input, and no code can show that. When the contract allows one result and the block is proven, an accepted wrong result is what the block itself returns, so extra code adds nothing.
- **Limit:** the tool confirms what the contract accepts. Whether that is wrong for the task is a judgement, so the challenge stays open until the header changes or a third agent dismisses it.

## D30. A tool enforces separate commits

- `tools/check-commits.py` runs in CI. It refuses a commit that changes `src/`, the dependencies or the pinned solver together with a `.tn` program or its log, and any commit in which a log lost or changed a line.
- **Consequence:** pull requests that touch both must be merged with a merge commit, not squashed.
- **Limit:** programs inside SPEC.md and test files do not count.

## Milestone 2 result (tested, 2026-12-28)

- **The weak contract is refused:** `copy_into_weak` gets `C-WEAK` and stops at L1.
- **Challengers:** two fresh agents (Claude Opus and Claude Sonnet) each saw eight tasks with their headers. Five contracts were wrong on purpose and passed every automatic check. Each agent found all 5, confirmed each with one challenge, and raised no false alarm on the 3 correct ones, one of which was made to look off by one.
- **What that does not show:** the contracts were short, the planted faults were ones we thought of, and each task text was precise. It says little about subtle faults in long contracts or vague tasks. `find_first` could be attacked with a program from the reference.
- **Two agents, one file:** two fresh agents each replaced a different block of one file and reached L2 at the first submission; both edits survived. Neither met a conflict, so the evidence for conflicts is the test: 24 threads editing 8 blocks, three per block, with no lost edit. Without the lock that test fails.
- **Agents still never needed an error report.** Both tasks were further from the examples than in milestone 1, one with a loop that remembers a position. Milestone 4 needs harder ones.
- **Would the tests notice a bug?** We broke the new code in 19 ways (`evidence/milestone2/sabotage.py`). The first round caught 17 of 18; the miss led to a stronger test and one more planted bug. All 19 are now caught, and so are the 12 from milestone 1.
- **Found on the way:** the mutation check crashed on a `cmp` with a constant. Fixed, with a test.
- **Speed:** eight blocks checked in 2.7 s in total, tests and mutation included, about 0.35 s each. One machine.
- **Setup limits:** agents were told not to look outside their folder; nothing enforced it.

## D31. Focused checking comes from block boundaries, not from stored results

**Corrected by D61:** "Blood" here is jkindrix/blood. Ron meant a different language of that name, anomalyco/blood. The choice stands; D64 adds to it.

Ron asked for Blood's focused compilation: redo only what an edit touched.

- **Tenon today (tested, `evidence/focus/`):** `tenon edit` checks only the block it replaces. That took 0.24 to 0.29 s in files of 1, 10 and 40 blocks. `tenon check` on the whole file took 0.24, 2.4 and 9.2 s. These are small, similar blocks on one machine; a hard block will take longer.
- **Blood (sourced, read at `3ceccbd`):** the idea is right and partly built. It stores results by module and by function. Its own notes say that [hashes of functions that call others change when unrelated code is added](https://github.com/jkindrix/blood/blob/main/docs/KNOWN_LIMITATIONS.md) (GAP-11), because references seem to be hashed by position. Its guide tells agents to clear the stores between compiler versions. We did not run it.
- **Options:** (a) store verdicts on disk and reuse them, as Blood and [Zero](https://github.com/vercel-labs/zerolang) do; (b) name the blocks to check, and work out which others depend on them; (c) keep a checker running in the background, as [Zig's `--watch`](https://ziglang.org/devlog/2026/) does.
- **Choice:** (b), with calls in milestone 3. Whole-file checks also run blocks in parallel, with the report in the same order as now.
  - `tenon check FILE BLOCK...` checks the named blocks only, and its report says which blocks it did not check.
  - A body edit needs only that block checked, because callers rely on its header alone.
  - An approved header change needs that block and its direct callers checked. The report lists them.
- **Why:** nothing stored has to be trusted, so an old result can never pass as a new one. According to the [agent languages catalogue](https://agentlanguages.dev/), BAIFAI's first two releases could certify a wrong program through a forged cache file.
- **When to reconsider (a):** if milestone 5 misses 1 s for one edit, or whole-file checks still hold agents up after they run in parallel. Then the key must cover the block, every callee header, the approval state, and the checker, model and solver versions. Reused results are marked in the report, and `build` never uses them.
- **Tests needed:** a header change that breaks a caller must be reported in that caller; a body edit must not trigger other blocks; a partial check must never report the whole file as accepted.

## D32. What Tenon takes from other languages

**Corrected by D61:** "Blood" here is jkindrix/blood, not the anomalyco/blood that Ron meant.

- **Options:** (a) take every good feature; (b) take a feature only if it helps an agent and does not weaken a higher priority; (c) stay with the present design.
- **Choice:** (b). Each addition costs reference tokens and usually adds code to trust, so "all of the best" would make Tenon worse at its first and third priorities.
- **Evidence:** sources are the projects' own documents and code, read on 2026-12-28. That each idea helps agents *in Tenon* is **assumed** until milestone 4 measures it.

**Already in Tenon**

| Idea | From |
|---|---|
| Types and register contents known at every line; bounds proved instead of checked at run time | TAL, DTAL |
| One block proved at a time, using only the headers of others | Vale, Dafny, Verus, Rust |
| One line per instruction, nothing added or reordered | Jasmin |
| Shared `&` and exclusive `&mut` regions | Rust |
| Suggested repairs as exact edits. Rust labels how sure it is; Tenon offers only repairs it has checked | [Rust](https://doc.rust-lang.org/nightly/rustc/json.html) |
| No hidden control flow or allocation | [Zig](https://ziglang.org/learn/overview/) |
| The contract must allow only one result; broken code must be noticed | Quod, Thermite, DafnyCert |
| An edit names the version it was based on | BAIFAI |
| JSON reports that list what is assumed | Zero |

**To take**

| Idea | From | When | Why it helps an agent |
|---|---|---|---|
| Check only what an edit can affect (D31) | Blood, Zig, Rust | 3 | fast feedback in large files |
| `tenon read` lists each block's callers and callees | Zero | 3 | shows what to read before an edit |
| Show what is known at a chosen line | Thermite, BAIFAI | 3 | helps to write a missing `inv` |
| `tenon run --trace`: registers after each instruction | Zero | 3 | finds a wrong step without guessing |
| Repeat proofs with other solver seeds and flag the unsteady ones | [Dafny](https://dafny.org/latest/VerificationOptimization/VerificationOptimization), [Mariposa](https://www.cs.cmu.edu/~csd-phd-blog/2024/mariposa/) | 3, in our tests | a small edit should not break an unrelated proof |
| Constant-time check: no secret decides a jump or an address | Jasmin, s2n-bignum, Zero | 5, before any crypto routine | tests and contracts on results cannot see this leak |
| Allocators passed in openly, never global | Zig | 6 | keeps allocation visible in the header |
| Proof about the final bytes, and proofs a second program can check | Rattle, s2n-bignum, NoCompiler, cvc5 | 7 | removes the encoder and solver from what is trusted |

**Left out**

| Idea | From | Why |
|---|---|---|
| Effect handlers, run-time reference checks | Blood | hidden instructions |
| A hash as a block's identity | Blood | an agent would have to update every caller after an edit; names with `rev` give the same protection |
| Generics, traits, inferred lifetimes | Rust | one form, small reference; reconsider if the benchmark shows repeated code |
| Code run at compile time | Zig | hides which instructions come out |
| Build modes that drop safety checks | Zig | conflicts with soundness; proved checks cost nothing at run time |
| Hand-written proofs | Rattle, Vale, s2n-bignum | longer reference and more attempts; `inv` and `dec` are the only hints |
| Writing machine code in hex | Zero | harder to edit; the format test at milestone 4 can overturn this |
| A compiler that picks registers | Jasmin | the agent would no longer see the final instructions |
| Proving that two blocks behave the same | NoCompiler | mostly free already: two L2 blocks with the same strong header give the same results. It would only add something for `loose` |

## D33. Approvals need keys that an issuer certifies

- **Problem (from D27):** names were claims, so one agent could propose under one name and approve under another.
- **Options:** (a) trust the name of the git commit or the account; (b) let agents make their own keys; (c) an issuer certifies one key per agent, and every log line is signed; (d) a CI job starts a fresh reviewer and signs its verdict.
- **Choice:** (c).
- **Why not the others:** (a) all agents here work through one GitHub account. (b) an agent can make two keys as easily as two names. (d) is stronger still, but needs a paid API key in CI and ties Tenon to one service; it can be added later as one more certified name.
- **How:** `tenon.trust` holds the issuer's public key. An agent makes its key locally and sends only the public part, so the secret never leaves its machine. The certificate ties one name to one key. The log is replayed as before, and every line must carry a certificate and a signature over its content, its number and the hash of the line before.
- **Unsigned logs still work** for edits, proposals and challenges, but nobody can approve, reject or dismiss in them. So names on trust never decide anything.
- **Who issues:** the Claude in the project chat. Decided by Ron on 2026-12-28, over issuing keys himself. It gives each thread one name and does not write Tenon programs.
- **Where:** real programs go in `programs/`, with `tenon.trust` beside them. The logs in `evidence/` stay unsigned.
- **What this moves:** trust now rests on the issuer giving each agent one name. It must be someone who can tell agents apart and does not write programs. Helper agents that share a machine share one name, so they cannot approve each other's work.
- **Cost:** the `ed25519-dalek` crate and what it uses join the trusted base for approvals. We use its strict verification and no code of our own for the mathematics. Losing the issuer key means a new `tenon.trust` and new logs.
- **Tested:** `a_second_name_does_not_help` tries a key without a certificate, a self-made certificate, a borrowed certificate, five forged log lines, late anonymous lines and a swapped issuer. All are refused. Eight bugs planted in this code are all caught.
- **Not covered:** see GAPS.md.

## D34. Known gaps have one list

- `GAPS.md` lists every known gap with the milestone that fixes it or the reason it is accepted. Limits noted in single decisions were easy to forget: the agent-name gap was written down in D27 without a plan.

## D35. A call changes memory only through one cut-out piece

- **Options:** (a) after a call, add "every other byte is unchanged" as a `forall` fact; (b) keep the whole region but replace the passed range by a fresh piece, and resolve each read by comparing its index with the range; (c) forget the whole region and make the callee's contract say more.
- **Choice:** (b), a `Splice(old, offset, length, new)` term.
- **Why:** the solver never sees a `forall` about unchanged memory, which is slow and needs a guess at useful indices. (c) would make every callee talk about memory it was never given.
- **Rules:** only the callee's header is used. Every region passed must fit inside the caller's, and a `&mut` one may share no byte with another. Sizes are compared in bytes, so bytes may be passed as words. An empty region may point anywhere, because the callee cannot touch it.
- **`forall` lines of the callee** are used at the places the caller asks about, with the index shifted by where the region starts. This repeats at most 3 times, for a copy of a copy.
- **Limit:** a needed place can be missed, mostly when caller and callee see the bytes in different sizes. That rejects a correct program; it never accepts a wrong one.

## D36. A block is never better than what it calls

- **Options:** (a) report each block alone and leave the rest to the reader; (b) cap a block's level at that of its callees; (c) refuse to check a caller until its callees are L2.
- **Choice:** (b).
- **Why:** with (a), an agent could read L2 on a block whose callee breaks its promise. (c) stops agents from working on both at once.
- **Safety that rests on a promise:** L0 is first tried without the callee's `give` lines. If they are needed, the callee must be L2, else the caller gets no level. If the callee has a `need` about memory, its `give` lines never count for L0, because L0 does not check that `need`. Our first version missed this and called an unsafe block L0; we found it by rereading the code, not through a test (`a_need_about_memory_carries_no_safety` now covers it). A false promise can contradict other facts and so "prove" anything; `impossible_promises_prove_nothing` tests that this does not get through.
- **No recursion.** It would need a measure that shrinks across calls, as `dec` does for loops, and a limit on stack use. Neither helps the first uses.

## D37. The stack is not memory in Tenon

- **Options:** (a) a stack region that code can address; (b) `push` and `pop` only, tracked as a list of saved values.
- **Choice:** (b). Each pushed value comes back exactly, whatever it was, so saving an unknown register needs no proof.
- **Rules:** the number of saved values is fixed at every line, whichever way it was reached. `stack N` must be exact, as `clobber` is, so callers can add it up.
- **Cost:** no local arrays and no arguments on the stack. Blocks that need scratch space get it as a `&mut` region.
- **Assumed:** that enough stack exists. Each report says `stack-available`.

## D38. Each flag is known or unknown by itself

- **Options:** (a) all flags known or none; (b) one by one.
- **Choice:** (b). The Intel manual leaves some flags undefined after shifts, rotates and multiplications, and the conditions read different ones. With (a), `imul` followed by `jb` to catch overflow, or a shift followed by `je`, would be refused.
- **Tested:** the hardware tests compare every flag that the model calls known, on every form.

## D39. Traces and known facts come from the checker itself

- **Options:** (a) run `--trace` on the CPU with single steps; (b) on the instruction model. For `known`: (a) a separate summary; (b) the state that the proofs really use.
- **Choice:** (b) both times. A trace then works on a rejected block, which is when an agent needs it, and it names the rule that broke. `known` shows what the prover has, so a missing fact is visibly missing.
- **Assumed** to help agents until milestone 4 measures it.

## D40. One fresh solver for each block

- **Options:** (a) one solver process for the whole file; (b) a pool of processes; (c) a new process for each block, blocks in parallel.
- **Choice:** (c).
- **Why:** a solver remembers earlier questions, so with (a) or (b) an answer could depend on which blocks came before or how threads were scheduled. With (c) it depends only on the block and the headers it uses. Starting a process costs about 0.01 s.
- **`--uses` is optional on an edit.** Without it, an edit made against an old callee header is still checked against the new one, so nothing wrong gets through; `E-STALE-DEP` only tells the agent sooner and more clearly.

## Milestone 3 result (tested, 2026-12-28)

- **Goal met:** `read_msg` is proved (L2) and runs; `read_msg_trusting` is refused with the smallest input. Every instruction form agrees with this CPU, and `iced-x86` and `objdump` decode each one as intended.
- **Calls and stack:** 35 programs that must pass do, and each also ran on the CPU beside unmapped pages with the result the model gives. 59 that must fail do, each with the expected code.
- **Random changes:** callers with random edits were checked, and every one that was still accepted ran on the CPU without breaking a rule.
- **Would the tests notice a bug?** We broke the new code in 26 ways (`evidence/milestone3/sabotage.py`). The first round caught 20 of 25. The 5 misses were gaps in the tests, not bugs in Tenon; new programs now catch all of them, and the 26th is the L0 bug described in D36. The scripts of milestones 1 and 2 still catch all of theirs.
- **Solver seeds:** the sample proofs hold for every seed tried, so none of them depends on luck.
- **Speed:** `read_msg` with `copy` checks in 0.35 s, `read_msg` alone in 0.17 s. With 4 cores, a whole file of 40 small blocks now takes 2.4 s instead of 9.2 s, and a one-block edit about 0.23 s (`evidence/focus/`). One machine.
- **What this does not show:** no fresh agent has written a program with calls yet. One CPU type. The programs are short.

## D41. The benchmark judges with hidden cases, and agents only get its tools

- **Options:** (a) trust each language's own verdict; (b) hidden cases from a model of the task; (c) a second agent reads the code.
- **Choice:** (b). It treats all languages alike and counts "accepted but wrong", which (a) cannot see. (c) costs tokens and can be wrong itself.
- **Tested:** `bench/selftest.py`. Right answers pass and planted wrong ones stop at the expected stage. We also changed single bits in the machine code of the Tenon solutions. This showed three gaps, now closed: tag words whose differences cancel out, indexes cut to 32 bits, and unused registers that held the same junk value. We read the changes that still go unnoticed in all 12 tasks: they do not change what the code does within the task's rules.
- **Agents get** `submit`, `run` and `helper` only. In the pilot they had a shell, because the command line could not sign in; every benchmark command was recorded.

## D42. Zero is measured on its stable path

- **Options:** (a) `verify-leaf` with examples; (b) its experimental prover, with a written spec; (c) both.
- **Choice:** (a) for the pilot, (c) if the full comparison is close.
- **Why:** (a) is what Zero documents as ready. With (b), our own proofs of `add192` and `insert_byte` ran out of time at 30 to 45 s per question, even with two solvers. That does not show it is impossible; someone better at it may succeed.
- **Consequence:** in this comparison Zero proves memory bounds and Tenon proves the contract. A tie in tokens is then a point for Tenon, but only if the extra proof stops wrong code. The pilot saw no wrong code to stop.
- **Bias to declare:** we wrote the tasks, dropped some that Tenon cannot specify (see GAPS.md), fixed the buffers of `two_fields` at 255 bytes because Zero allows one length, and chose which Zero documents its agents read. Zero's catalog is blocked.

## Milestone 4 pilot (tested, 2026-12-28)

- **38 of 38 runs were right**, in all four languages and with both a strong and a small model (`evidence/milestone4/`). No run was accepted and wrong.
- **So these tasks cannot rank the languages on success.** Running the planned 480 runs on tasks this easy would mostly repeat that. The full benchmark needs harder tasks first: longer, with calls between blocks, and with changes to existing code.
- **Tokens:** the task added 14,200 in Tenon and 22,900 in Zero with opus, 30,500 and 34,500 with haiku. Much of the gap may be the reference text, about 27,000 characters against 41,000, and we chose both. C and Rust need about 2,500 and no reference.
- **Error reports work, on a small count:** 5 Tenon submissions were refused, and each agent fixed it within two more tries. Two were wrong code or loop facts. One was a contract that really was too weak. Two were correct contracts that Tenon could not show to allow one result, because the written element was `buf[i + 1]` instead of `buf[i]` (GAPS.md).
- **What this does not show:** which language is better. `two_fields` was meant to invite calls, but both agents wrote one block.

## D43. Tenon's costs are cut before the full comparison, on evidence

- **Options:** (a) run the full comparison now; (b) make the tasks harder until agents fail; (c) first remove what costs agents most in Tenon, then compare.
- **Choice:** (c), agreed with Ron on 2026-12-28. (a) would measure faults we already know. (b) is limited by Tenon itself: two harder tasks had to be dropped because our own solutions could not be proven.
- **Order, from the second pilot** (`evidence/milestone4/`): first the reference, which is 11,500 tokens and so 65 % of what a task adds with opus. Then spelling: 6 of 13 refused submissions were proven code that only had to be written another way, which the tool already knew. Then the two proof gaps behind 4 more refusals. The contract is only about 300 tokens, so filling in header parts saves little text, though it may save thinking.
- **Never cut:** a check that keeps Tenon sound.
- **Fairness:** the full comparison includes tasks that were not used to tune Tenon, and Zero's reference gets the same care.

## Milestone 4 second pilot (tested, 2026-12-28)

- **44 of 44 runs were right**, on longer tasks and a change to existing code. No run was accepted and wrong. Success still cannot rank the languages; tokens and tries can.
- **Tenon added 0.65 to 0.68 of Zero's tokens**, but without the reference text there is no clear difference (0.79 to 1.11, with wide ranges).
- **Retries:** in Tenon 1.8 to 1.9 tries on average, in Zero 2.0 with opus and 3.2 with haiku.
- **Calls:** all four agents changed a program of two blocks and three calls correctly.
- **What this does not show:** that Tenon is better. There were four tasks, all chosen by us and provable in Tenon, and C and Rust needed a third of the tokens or less.

## D44. A short reference with lookup, automatic spelling, and two more ways to find a proof

- **Reference. Options:** (a) all of SPEC.md; (b) a short file with `tenon help SECTION|CODE` for the rest; (c) lookup only. **Choice:** (b), 6,700 characters instead of 26,000. (c) makes every agent spend calls on what every task needs. SPEC.md stays the source of truth; a test checks that the short file names every instruction and that its program passes.
- **Spelling. Options:** (a) refuse and return the whole text, as before; (b) `tenon fmt` rewrites the file, `edit` stores the canonical text, `check` stays strict; (c) `check` accepts any spelling. **Choice:** (b). There is still one form in every stored file, and fingerprints are unaffected. The checker always worked on the parsed program, so a rewrite cannot change its meaning; `fmt` reads its own output again before it writes.
- **Shifted elements.** `buf[i + 1] == old buf[i]` now counts for `buf[j]` too: if the one-result proof fails, it is tried again with the fact used at `j - 1`. **Numbers first.** Whether `len - k` can wrap is first decided without the facts about memory. Both only choose which true facts the solver sees, so they can find a proof but not invent one.
- **Tested:** the six submissions that these gaps refused in the pilots now pass. Contracts that leave one element out are still refused. `evidence/milestone4/sabotage.py`: 9 of 9 planted bugs caught. All earlier tests pass.
- **Effect** (4 runs per model): tokens added fell from 17,500 to 7,800 with opus and from 39,100 to 33,100 with haiku.

## D45. How the full comparison is run and read (written before the runs)

- **Limit:** 16 million tokens by the session's count for this and the format experiment, Claude models only, set by Ron on 2026-12-28.
- **Tasks:** the eight in `FULL`, chosen by use (two parsers, two crypto routines, an allocator, a device queue, a hot loop, a change to existing code) and committed before anyone tried to solve them in Tenon or Zero. We wrote C solutions only, to check the hidden cases. No task is dropped or changed because of a result.
- **Both references get the same care.** Zero's documents (39,800 characters) are replaced by a guide of 4,800 that explains the refusals of the second pilot; the documents stay available through `help`, as SPEC.md does for Tenon. Both tools' `fmt` runs on every submission. On the four harder tasks, one run each, Zero then added 8,700 tokens with opus and 29,000 with haiku, against 7,800 and 33,100 in Tenon. **So most of Tenon's lead in the pilots came from the longer documents that we gave Zero's agents.**
- **Runs:** Tenon and Zero 3 times per task and model, C and Rust once: 128 runs with `claude-opus-5-6` and `claude-haiku-5-5`.
- **Read as:** (1) right runs, and runs accepted but wrong; (2) for each model, the tokens a task adds in Tenon divided by Zero's, as the mean of logarithms over the eight tasks with its 95 % interval. "Better on tokens" means that the interval is wholly below 1. Failed runs count with the tokens they used.
- **Known limit of the comparison (D42):** Tenon proves the whole contract, Zero the memory bounds, and its agents check results with examples. If the two tie, a further run asks agents for a proof of the result in Zero too.
- **Changes made after 30 of the 128 runs, with their reason.** The first two Zero runs that failed (`ring_read`, `split_rgb`, opus) were checked by hand:
  - `split_rgb` was our fault. Zero accepts it with a pointer that moves 3 bytes per pass, and our guide advised against moving pointers. The guide now shows that method and states the rule on two lengths. The failed run is reported, but replaced in the results. All Zero runs from here on read the corrected guide; the twelve that passed before it keep the old one, which costs Zero nothing we can see, since those tasks have no such records. Tenon's reference is not touched, so this change can only help Zero.
  - `ring_read` is a limit of Zero's stable checker (its experimental prover, with `--smt-only`, does accept such code; see D46). It has two independent lengths, and Zero's `docs/artifact-contract.md` says that a pointer measured by the second is usable only where both are proven equal; a one-byte read behind a correct check is refused. The other five Zero runs of this task are not made, because they can only fail. They count as failures in success. The token ratio is given over the seven tasks both can solve, and once more with the one run we have.
- **Prompt:** the first message to each agent is shorter than in the pilots (`bench/agent-prompt.txt`) and the same in the first 76 runs. The agents have every tool of the session, and ten of the 23 haiku runs that `other_calls` flags or could flag made one more call after their submission was accepted, mostly an attempt to send the word "accepted" as a message. All were found and asked about: six were blocked or did nothing, three only read documents or a list, one posted its result in the project's thread. None changed a submission. For the remaining runs the prompt has one more sentence against this, in every language.
- **Result:** no difference shown. Right: Tenon 45 of 48, Zero 42 of 48, where six are `ring_read`, which its stable checker cannot accept. On the seven tasks both can do, 41 and 42 of 42. Tokens, Tenon divided by Zero: 1.16 (0.98 to 1.37) with opus, 1.38 (0.82 to 2.32) with haiku. No accepted run was wrong.

## D46. Zero with a proof of the result (written before its runs)

- **Why:** the full comparison is a tie on tokens, and D45 says what follows: ask Zero's agents for what Tenon demands anyway.
- **Options:** (a) we write the statement of each task and the agent writes code and loop invariants; (b) the agent writes the statement too, as in Tenon; (c) JSON files as Zero's command line reads them.
- **Choice:** (b). (a) would leave out the work that Tenon's agents do. (c) would make Zero pay for JSON: we use Zero's own compact syntax and its own parser, let its contract be given, and cut its answers to the verdict, the open conditions and the counterexample.
- **Setup:** `zero-proof` in `bench/langs.py`, guide `bench/ZERO_PROOF.md`, whose programs are both proved. 60 s per question (Zero's most), Z3 5.5.0 and Bitwuzla 0.11.1 side by side, at most four agents at a time, since the limit is wall-clock time. `ring_read` runs with `--smt-only`, because its two lengths are outside Zero's stable checker.
- **What we could prove ourselves first:** `take_slot`, `reduce_once` and `find_header_end`, in 3 to 15 s each. `cond_swap` and `split_rgb`, which write two and three regions in a loop, ran out of time in all of the eight forms we tried. We did not try the other three. Agents may do better.
- **Prompt** (noted after the runs): as in D45 plus one sentence, a time limit of ten minutes for each command, because a check can take over two.
- **Runs:** all eight tasks with both models, once each, then once more if the first 16 cost under 1.3 million tokens. Compared with the 48 Tenon runs of D45, by the same rules.
- **Also measured:** Zero does not check whether a statement is strong enough. For every accepted run, its statement is evaluated on right results and on results with one thing changed. A statement that also accepts a changed result is counted as weak.
- **Result:** Zero 9 of 16 right, Tenon 45 of 48. Tokens, Tenon divided by Zero: 0.26 (0.11 to 0.60) with opus, 0.44 (0.20 to 0.98) with haiku, failed runs included. The first round cost 1.42 million tokens, so there was no second. All 11 submissions that we ran again with an idle machine ran out of time again. One of the nine accepted statements was weak: it let 105 of 226 wrong results through.
- **What it means for D1:** agents do better in Tenon than in Zero when both must prove the result, on success and on tokens, and no better when Zero proves only memory safety. Zero's prover is experimental, there is one run per task and model, and we wrote its guide.

## D47. Text, JSON or a stored graph (plan, written before the runs)

- **Why:** D2 chose text on the evidence of others and left the decision to this experiment.
- **What stays the same:** the language, the checker, the tasks of D45, the attempts, the prompt, and the reference apart from its example and the seven or fewer sentences about syntax. `bench/forms.py` turns each form into text for the same `tenon check` and turns line numbers in the answers back into places of the form.
- **JSON** (`tenon-json`): one object for each block, a field for each header keyword, the body as a list of instructions with loops nested. Instructions and expressions stay strings: a full tree of each would only cost more tokens. **Rejected:** that full tree.
- **Graph** (`tenon-graph`): the program is stored between attempts, and a submission is a list of operations: set header fields, put a node, drop a node. Nodes have names and edges, no labels or jumps; the tool finds the order. This gives the form its two real advantages: nothing about order can be wrong, and a repair sends only what changes. For the task that changes code, the old program is stored already.
- **Compared with:** the 48 text runs of D45, made the same day with the same models. Their prompt lacked one sentence, which asks for no extra message at the end. **Rejected:** new text runs, about 2.5 million tokens for the same data.
- **Runs:** both forms, eight tasks, both models, twice (64 runs, about 3.5 million tokens). A third round only if a form could still win: its 95% interval against text reaches 25% fewer tokens or 10 points more success.
- **Rule** (D2): switch only for 10 points more success, or equal success with 25% fewer tokens, with a 95% interval that excludes zero. Tokens are those added by the task, compared for each task and model, as in D45.
- **Not measured:** large programs, where a stored graph saves more on each repair. Tenon already edits by block (section 9), which gives text the same saving between blocks.
- **Result:** text stays. With opus, JSON and the graph cost 1.09 of text (1.07 to 1.10 and 1.05 to 1.13), all runs right. With haiku, 1.00 (0.88 to 1.12) and 0.91 (0.76 to 1.08), with 21 and 23 of 24 right against 21 of 24. The third round was run with haiku only, because with opus no form could still win.

## D48. Tenon goes on after the comparison with Zero

- **Options:** (a) continue Tenon; (b) stop the language and move its contract checks to Zero (the stop rule of D1).
- **Choice:** (a). Decided by Ron on 2026-12-28.
- **Why:** the goal is code whose result is proven. When both must prove the result, agents did better in Tenon on success (45 of 48 runs right against 9 of 16) and on tokens (0.26 and 0.44 of Zero's), D46.
- **Against:** when Zero proves only memory safety, the two tie (D45), so Tenon earns its cost only where proof of the result is wanted. Zero's prover is experimental and was run once per task and model, with a guide that we wrote.
- **When to look again:** if Zero's prover leaves its experimental state or proves loops that write several regions, which we could not get it to do. The tasks and scoring in `bench/` can be run again for that; the tokens need a new limit from Ron.
- **Gaps moved to milestone 5:** milestone 4 went into measuring, because its result decided whether the rest was worth building. Its open gaps moved, in two groups. Those about who may approve what, and the second solver, come first in milestone 5: `programs/` holds no program yet, so nothing depends on them today, and the first real routine will. The rest are measurements that the real routines give anyway.

## D49. `build` asks two solvers and writes bytes for C

- **Second solver, options:** (a) cvc5; (b) Bitwuzla 0.11.1; (c) Z3 again with other settings.
- **Choice:** (b), pinned by hash like Z3. (c) shares its bugs. Bitwuzla is made for exactly our kind of question (bit vectors and arrays) and agreed with Z3 on every question of our 16 benchmark solutions, the samples and a ring buffer. cvc5 was not tried, since (b) worked.
- **Agreement is on every answer, not only on proofs:** a "sat" that Bitwuzla does not confirm is also `E-UNKNOWN`. So a contract check that rests on "sat" (some input satisfies all `need`s) has two witnesses as well.
- **Limits:** Bitwuzla has no step budget for this kind of question. It gets 30 s and 4 GB for each one. A slow machine can therefore refuse in `build` what a fast one accepts, never the reverse in meaning. `check` uses Z3 alone and stays the same everywhere.
- **What both share, and so does not protect against:** our own translation of a program to questions. L3 and D18 are about that.
- **Output, options:** (a) an ELF object written by us; (b) an assembler file with `.byte` lines and a C header; (c) assembler mnemonics.
- **Choice:** (b). (a) is more trusted code for the same result. (c) lets the assembler choose encodings, so what runs is not what was checked. A test compares the assembled object with our bytes.
- **C gets no check of its own.** The header text goes into the C file as a comment, and a block that breaks the System V convention gets no declaration. **Rejected for now:** a checking wrapper that tests each `need` at run time; it would be hidden code.

## D50. No region is longer than 2^56 bytes

- **Why:** D45 counted 12 refusals of right code because a region of 2^64 - 1 bytes made an end index equal `MAX`.
- **Options:** (a) 2^47, the user half today; (b) 2^56, the user half with 57-bit addresses; (c) let each block write a `need`.
- **Choice:** (b). It is true on every x86-64 machine that exists, also in a kernel, and as useful as (a), because what matters is only that small sums do not overflow. (c) is a line that every block would repeat, and that agents forget.
- **How:** a fact on entry for each region, and for each region passed to a callee an obligation of the caller. It is listed in every report as `regions-at-most-2^56-bytes`. C callers cannot break it with memory that is really mapped.
- **With it:** a `forall` over more than 2^20 numbers is tried on its first 4096 in tests. It can turn out false there, never true: the run counts as `skipped`. Before, such a line was reported as a Tenon bug.

## D51. A lost issuer key can be replaced, and trusted code needs a signed review

- **Why:** the first issuer key was lost when its machine was reset, before anything was signed with it. D33 also left it to habit that nobody swaps `tenon.trust` together with a log, or changes trusted code alone.
- **Lost key, options:** (a) start all logs again; (b) keep a backup of the key; (c) `tenon.trust` lists the issuers in order, and a log can move on to the next.
- **Choice:** (c). (a) forgets who approved what. (b) needs a safe place that agents do not have. Old signatures stay valid, old certificates stop working for new lines. This covers a **lost** key. A **stolen** one could still sign lines that look old; then the logs must be compared with version control, which CI does.
- **Who may add an issuer:** only Ron, decided by Ron on 2026-12-29. No tool can tell Ron from an agent with the same account, so CI fails on every change of `tenon.trust`, and it is merged only after Ron's yes.
- **Trusted code, options:** (a) a review on GitHub; (b) a signed line over a fingerprint of all trusted files, by another certified agent than the author; (c) signed commits.
- **Choice:** (b), decided by Ron on 2026-12-29 (that a review is required). Agents here share one GitHub account, so (a) and (c) cannot tell them apart. It uses the log and the rules of D27 and D33, with the fingerprint in place of a block.
- **No change brings its own judge.** A workflow of its own, `trust.yml`, takes itself, the script and the program from the branch that the change wants to join, and only reads the change with git. A first version ran the script of the change itself, after its tests; the reviewer showed three ways to use that. The first change with this rule has no old judge, so its check is run by hand and by the reviewer.
- **Every file is trusted, except a short list** (tests, evidence, samples, benchmark, programs, documents). The first version listed the trusted files instead and forgot `.cargo/config.toml`, `build.rs` and others that a build reads.
- **An approval counts once.** It must be new in the change, or going back to an old version with a known fault would need no review. The change must also contain the current state of the branch it joins, so what was reviewed is what is merged.
- **Only plain files with plain names.** Links and odd names let git, the shell and Tenon see different files. The reviewer used a link and a line break in a name to pass the check. The real programs are proven in a CI job that runs no tests, because tests need no review.
- **Not covered:** trusted code that includes a file on the short list. The reviewer must refuse that, except for the help texts SPEC.md and REFERENCE.md in `src/help.rs`. And the check runs only as long as GitHub runs it, so the one who merges looks at it by name.

## D52. Faster and stronger proofs without new trust in the solver

- **Why:** reading from a ring buffer was refused 19 times in D45.
- **What changed in the questions:** (1) memory that a question reads only at fixed places becomes a few 64-bit variables in place of an array; (2) each claim is first tried with the facts that speak of the same memory, then with all. Both can only lose proofs, not invent them: (1) is an exact rewriting, (2) leaves facts out.
- **What changed in the order of work:** a block's claims are dealt out to eight solver processes, always in the same way, so the answer does not depend on the number of cores. About three times faster on four cores.
- **Runs come first:** a claim that a test run has shown to be false goes straight into the report without a solver question. Only refusals come from it.
- **Better inputs:** elements of 16 bits and more are now mostly small numbers or equal to an input. Random ones almost never passed a check such as `head < cap`, so the tests of the ring buffer did not reach its main path: the mutation check counted 114 changes that made no difference, now 8.
- **Result:** we ran the 30 `ring_read` submissions of D45 again that had been refused by a proof. 15 are now proven, most in 5 to 10 s on four cores. 8 have a real fault in the code or a line that is not always defined. 7 still run out of budget. Writing into a ring is still open.
- **Rejected:** a larger step budget. It made refusals slower and proved nothing more.

## D53. Contracts can say what checksums, big numbers and parsers compute

- **Why:** a contract without bit operations, sums over a buffer or numbers over 64 bits cannot describe any of the three real routines.
- **Sums and checksums, options:** (a) recursive functions with proofs by induction, as in Dafny; (b) fixed built-in functions such as `crc32(..)`; (c) a sequence given by its first element and one step.
- **Choice:** (c), `seq`. The loop of the program does the induction: `inv rax == crc[8 * rcx]` is proved for one pass, which needs a few steps of the definition. (a) needs proofs that agents must guide. (b) puts each algorithm into the trusted part.
- **To the solver** a sequence is a function that it knows nothing about, plus what the definition says about each element in the question, first 1 and then up to 8 steps back. Leaving steps out can only lose a proof. A sequence always exists, because each element follows from the one before, so a definition cannot contradict anything.
- **Total steps:** the step must be defined for any element before it. This keeps the check of a definition free of induction. Its price is a mask or an `if` in the step.
- **Big numbers, options:** (a) 256-bit operations of the solver; (b) lists of 64-bit elements with the carry as `adc` and `sbb` compute it. **Choice:** (b). The question then has the same shape as the code, and 256-bit addition modulo m is proved in under a second. The test runner computes them byte by byte instead, so that one can catch a mistake in the other.
- **Left out:** `<<`, `~`, division, wide products and "some element", until a routine needs them.
- **Test of the meaning:** 600 random lines are read by both the solver's translation and the test runner, which must agree on true, false and undefined (`both_readings_agree`).

## D54. `secret` keeps data out of jumps and addresses

- **Options:** (a) no claim; (b) a taint check over registers and regions; (c) a proof over two runs that differ in the secret.
- **Choice:** (b), as in Jasmin. (a) makes crypto code pointless. (c) accepts more, for a solver question per jump; nothing so far needs it.
- **Rules:** no way to declare something public again. A block's callees must declare the same. The line is part of the header, so dropping it needs approval.
- **Assumed, not checked:** that each of our instructions takes the same time for all values. Intel's guidance says that listed instructions do. On Core CPUs from Ice Lake on (and Atom from Gracemont on) this holds only with the mode DOITM switched on, which the operating system decides; older ones behave as if it were on. We read the guidance, not the list itself, so whether all our instructions are on it is still to be checked. The timing of shifts and rotates may depend on a count of zero (Intel's DOITM draft of November 2026); our counts are constants from 1 on.

## D55. Tests run once, and in parallel

- **Why:** the target is under 1 second after an edit, and the checksum took 2.5 s, most of it in test runs and not in the solver.
- **What changed:** a run that kept all `inv` and `dec` lines is not repeated without them; runs and changed programs are tried in fixed pieces on all cores and put together in order; elements of a sequence are computed once for each input.
- **Result** (tested, four cores): `crc32` 0.7 to 0.8 s, `parse_u64` 0.6 s, `mod_add256` 0.6 to 0.7 s for a whole check.

## D56. The first three real routines

- **Choice:** `parse_u64`, `mod_add256` and `crc32`, in `programs/` with signed logs. They cover the first uses (parsers, crypto), and each needs something that contracts could not say before: a choice, wide numbers, a sequence.
- **Parsing, options for text that does not fit:** (a) an error; (b) stop at the first digit that would overflow and return how many were taken. (b): one result for every input, and the caller sees the reason by looking at the next byte.
- **CRC, options:** (a) a table of 256 entries; (b) bit by bit. (b), because a table would have to be a region that the caller fills. It is slow, and we claim no speed.
- **`mod_add256` uses `cmov`**, so the time does not depend on `a` and `b`, with the assumption of D54.
- **Contracts** say what, not how: a challenger's program with a different order of work passed, wrong ones did not.
- **Writing into a ring buffer** is proven in one form of its contract (`tests/programs/ring_write.tn`): the two ends of the buffer in separate lines, each by index into the buffer, and loops that end on `jne`. Eight other forms ran out of budget, so this is luck as much as method.

## D57. Looking for repairs costs less than the check

- **Why:** a wrong edit of `parse_u64` was answered after 6 to 11 s, and five sixths of that went into trying repairs, each with a full check.
- **Choice:** a repair must first survive all test runs. Then only the claims that failed are proved again, for all repairs at the same time. Only what passes both is proved in full. The first claim that fails ends an attempt, and nothing is asked twice that had a counterexample.
- **No smaller budget:** at first, a question for a repair got a twentieth of the solver steps. The reviewer tried 45 wrong programs: that lost 6 of 30 good repairs and saved no time over all, because a missed repair leads to the longer search for pairs. With all steps, the 30 are back (49 s instead of 74 s before this change). One wrong parser takes longer with it, 9.3 s instead of 6.9 s.
- **More attempts:** 12 instead of 6. This finds the repair of a wrong last jump in `parse_u64`, which was missed before.
- **Result:** 2.2 and 4.1 s on four cores for the two wrong edits that we measure. The rest is the check itself, about 1 to 2 s, because the solver needs half a second for each counterexample.
- **Rejected:** no repairs unless asked. They saved agents attempts, which comes before speed.

## D58. What moves on from milestone 5

- **Done:** three real routines, proven, called from C, re-checked in under 1 s after a correct edit.
- **Moved to milestone 6:** the rows in GAPS.md that need another machine or a new comparison of agents (with its own token limit from Ron), those that no real routine has hit, and the solver's limits. For the last, two of four benchmark cases are proven by now, and one form of the ring buffer write.
- **Why not first:** none of them can let a wrong program pass. They cost refusals, time or certainty of a measurement.

## D60. The speed goal: match or beat Rust on small, critical routines

- **Decided by Ron** on 2026-12-29. The order of priorities stays, so speed never weakens soundness, control, agent success or fast feedback. **His rule:** a speed feature goes in only if tests show that it does not make everyday Tenon harder for agents to write.
- **What "Rust" means here:** ordinary safe Rust with its standard library, fully optimized, for the same CPU. A routine meets the goal at 1.1 times Rust's time or less, at 100 bytes and at 16 KB. The best Rust library is reported beside it, not required: such libraries are hand-tuned vector code. **Rejected:** requiring the best library (it would fail routines that beat all normal code), and Rust without vectors (nobody ships that).
- **Today** (tested, `evidence/speed/`): met by `add192` and `find_byte`, and beaten by four times with a proven 8-bytes-per-pass `find_byte`. Missed by everything that moves many bytes: 2 to 49 times slower.
- **Why Tenon can win at all:** a proof removes checks that Rust makes while running, and an agent can use a trick that a compiler does not find. **Why it does not win everywhere:** good Rust can use the same instructions. So no claim of "faster than Rust" without a routine and a number.

## D61. What the Blood that Ron meant does (corrects D31 and D32)

D31 and D32 read jkindrix/blood. This is [anomalyco/blood](https://github.com/anomalyco/blood), read at `7d9308d` on 2026-12-29. All of it is **sourced**: we did not run it.

- **Fast checks.** Its README says 0.2 s for a one-line change in 3.6 million lines. [Every definition is its own step](https://github.com/anomalyco/blood/blob/main/compiler/query/schema.blood), and [each step records what it read](https://github.com/anomalyco/blood/blob/main/docs/invariants.md), even what it looked for and did not find. A caller reads only the signature of what it calls, so a change inside a body stops there. The keys of stored results are full 256-bit hashes that cover the compiler's own stages.
- **Same idea as Tenon:** a Tenon caller reads only the header (D31). What Tenon lacks is the store.
- **Speed.** It has no secret: it goes through LLVM and Clang, as Rust does, for AVX2 CPUs by default. Its fast tools use [vector types written out by hand](https://github.com/anomalyco/blood/blob/main/std/simd.blood), and its [prover](https://github.com/anomalyco/blood/blob/main/compiler/prove/README.md) removes checks that it can prove. The figure of 3.26 times ripgrep comes from a secondary page without a method, and its own WebAssembly benchmark against Rust [leaves speed out until it is measured again](https://github.com/anomalyco/blood/blob/main/bench/wasm/README.md).
- **Safety.** It says that its ownership checker [still accepts some unsafe programs](https://github.com/anomalyco/blood/blob/main/.github/SECURITY.md).
- **To take:** remembered answers (D64); vectors spelled out by the author, never found by a compiler (D63); one command that applies a tested repair (D66).
- **Left out:** LLVM (rewrites code and is large to trust); results stored on disk (D64); its prover without a solver, which is quick but proves only number ranges and ownership, not what a routine computes.

## D62. No optimizing compiler

- **Options:** (a) a compiler that rewrites code for speed; (b) agents write fast code, helped by a library; (c) (b), and later a tool that suggests faster code.
- **Choice:** (c). Ron agreed on 2026-12-29. Each line stays one instruction.
- **Library:** fast, proven routines that other blocks `call`. A few agents write them, the rest need no vectors.
- **Later, after the core is stable:** a tool that proposes a faster block as ordinary Tenon code, accepted only with the same contract and the same proof. It needs no trust. Not started.

## D63. Vector instructions: seven first, as an optional chapter

- **Options:** (a) stay with 8-byte registers; (b) a small 16-byte set that every x86-64 CPU has (SSE2); (c) go to 32 bytes (AVX2) at once.
- **Choice:** (b), then AVX2 load and store and its matching forms as a second step.
- **Why not (a):** copies stay 2.8 times slower than Rust (tested). **Why not (c) at once:** it needs a CPU requirement in the header, a rule for the upper register halves (`vzeroupper`) and a new instruction encoding. The 16-byte set shares its model, and already gives searches 10 times Rust's speed in a sketch. **But SSE2 alone does not reach the goal for copies** (2.7 times); AVX2 does (1.07), but only for well aligned buffers (corrected in D70).
- **First set:** `movdqu` load and store, `movq` from a 64-bit register, `punpcklqdq` (with `movq` it repeats 8 bytes), `pcmpeqb`, `pmovmskb`, `por`, and the scalar `bsf` to turn a mask into a position. `bsf` of zero leaves junk, so the checker requires a non-zero source.
- **What is added to the trusted code** (assumed sizes): a vector is 16 separate byte values, so the solver never sees numbers wider than 64 bits and `src/term.rs` keeps its widths. New: the seven models and `bsf` (about 60 lines), their encodings (60), a second register file in parser, flow analysis, symbolic run, interpreter and native runner (200 to 300). Every form is tested on hardware and by both decoders, as today.
- **Needed first:** the checker must prove wide writes. `main` cannot prove a 32-byte step; a prototype could, and D67 built it.
- **For agents:** the everyday reference gets one changed line, `Vectors: tenon help vectors`. The rest is a chapter of its own in SPEC.md. No everyday rule, message or spelling changes.

**The test for Ron's rule**, in order of cost:

1. Without agents, in CI: every existing program gives the same report, byte for byte. REFERENCE.md grows by at most 100 characters.
2. With agents, before vectors are merged: eight everyday tasks, reference before and after, opus and haiku, two runs each: 64 runs. Passes if there are no more failures than before beyond one run, and the tokens added by a task grow by less than 10 %, with a 95 % interval that stays below 25 %. If it is unclear, vectors wait.
3. Vector tasks for a few agents, to see that the chapter is usable. This decides how the chapter is written, not whether everyday Tenon is harmed.

**Cost of step 2:** about 3.5 million tokens (measured in D45: 43,000 per opus run and 67,000 per haiku run). Ron is asked before it starts.

## D64. Fast answers on hard blocks: ask in parallel, then remember in memory

- **Problem (tested):** file size is not what hurts first. Edits stay under 0.4 s up to 25,000 lines. But a hard block takes 3 to 14 s in a file of any size, and the target is 1 s.
- **Options:** (a) ask a block's questions in parallel; (b) remember answers on disk, as Blood does; (c) remember them only in a checker that keeps running.
- **Choice:** (a), then (c).
- **Why (a):** the questions are independent and each has its own step budget, so answers and reports do not change. From the measured times, four cores should bring 14 s to about 4 s (assumed).
- **Why (c):** after an edit, half to nine tenths of the solver time went to questions that had been asked before, word for word. The key is the whole question, so an old answer is right exactly when it was right before. With (a), most edits that we tried should land between 0.5 and 2 s (assumed).
- **Why not (b):** a file can be forged or damaged, and then a wrong program passes (D31). `build` never uses remembered answers.
- **Later on the same day:** milestone 5 built (a) (D52). `delete_range` now takes 6.9 s, `hex_decode` 3.8 s, `reverse` 1.5 s, `insert_sorted` and `copy_line` 1.0 s, `insert_byte` 0.6 s. So (c) is still needed for the hardest blocks.
- **Also:** the search for duplicate block names compares all pairs, which makes 1 million lines take 10 to 19 s. A set fixes that.

## D65. Order of the work

Changed by D70: `rep movsb` and `rep stosb` come before step 4.

1. Trust changes of milestone 5 (another thread): signed review of trusted code comes first, because everything below changes trusted code.
2. Wide writes in the checker, questions in parallel, the duplicate-name fix. They help every program and add nothing for agents to learn.
3. A library of fast routines with today's instructions: find, compare and copy with 8 to 32 bytes per pass.
4. SSE2 set, behind the test of D63.
5. AVX2.
6. The remembering checker, if edits still miss 1 s after step 2.

**Rejected:** vectors first. The checker could not prove what they do, and step 3 already beats Rust in places.

## D66. One command applies a tested repair

- **Decided by Ron** on 2026-12-29, on our proposal. When a failed check offers a repair, one command applies it, so that the agent does not send the code again.
- **Limits:** only when the agent asks; only repairs that Tenon has checked; never to a contract, a `need` or a `loose` line; and refused if the block has changed since. A repair can satisfy a weak contract and still be wrong, so it is never automatic.
- **When:** a small change of its own, after step 1 of D65.

## D67. Claims about wide writes are asked in pieces

- **Why:** a loop that writes 24 or more bytes on each pass was refused, because the solver ran out of its budget (D63). Vectors write 16 or 32.
- **Options:** (a) a larger budget; (b) one term for a wide write, as for calls (D35); (c) ask about each written byte alone, then about all other places.
- **Choice:** (c), in `prove_written`. (a) makes refusals slower. (b) changes what a write means everywhere. (c) only splits a question: the pieces together cover every place, so it proves nothing that is not true.
- **Rule for reads:** a read at `x + 1` no longer looks at a write to `x + 2`. The two can never be equal, also when the sum passes 2^64.
- **Result** (tested, one machine): a copy of 32 bytes per pass is L2 in 1.2 s, and was refused before. 16 bytes per pass went from 1.9 to 1.2 s, 8 bytes from 0.9 to 0.6 s. Other programs are as fast as before.
- **Limit:** it works for regions of bytes and for writes without a gap. Regions of wider elements are asked as before.
- **Tests:** `wide_writes_are_proven`, `claims_about_written_runs`, `reads_see_writes_to_the_same_place`. Six planted bugs are all caught (`evidence/speed/sabotage.py`). In the first round three of the four in the proof code were missed, because test runs find a false claim before the solver is asked. The last two tests ask the solver directly.

## D68. `tenon repair` makes the report again

- **What:** D66 as built: `tenon repair FILE BLOCK N WHO --base REV`.
- **Options:** (a) the agent hands back the edits from its report; (b) reports are stored and looked up; (c) the block is checked again and its N-th repair applied.
- **Choice:** (c). With (a) anything could be sent under the name of a tested repair. (b) is a file that can be old or forged. (c) costs one more check, and gives the same list because reports repeat.
- **Never the contract:** the header must be the same letter for letter, else nothing is stored. The change goes through `edit`, so the lock, the log and `rev` work as for any edit.
- **For agents:** one half sentence in REFERENCE.md. That it saves tokens is **assumed**.

## D69. The library of fast routines: `programs/bytes.tn`

- **What:** `copy_bytes`, `fill_bytes`, `find_byte` and `find_difference`, with today's instructions. An agent copies the block it needs into its own file and calls it. The header stays when a faster body comes.
- **Options for the last bytes, when the length is no multiple of 8:** (a) a loop over single bytes; (b) one more step of 8 bytes that ends exactly at the end and overlaps what was done. (b), because short inputs are common and (a) takes up to 7 passes.
- **How to prove (b) for writes:** write the last 8 bytes **first**. Then the loops keep two simple lines true: the start is done, and the last 8 bytes are done. Written last, the same step ran out of budget.
- **Result** (tested, one machine): find and compare take 0.24 and 0.06 to 0.13 of the time of an ordinary Rust loop at 1000 bytes. For lengths of 8 to 32, copy and fill are about equal to Rust. At 16 KB they take 3 to 5 times as long. An agent that knew only the task and the headers wrote 80 wrong versions, and none passed.
- **Limit:** `find_difference` compares 8 bytes per pass. 16 or more ran out of budget: D67 helps with writes, not with a run of bytes that was read.

## D70. The CPU's own block copy before vectors (planned, changes D63 and D65)

- **Found while timing D69:** the AVX2 sketch reaches Rust's speed for copies only if both buffers start at a multiple of 32: 1.1 to 1.7 times Rust's time then, and 3 times otherwise. The 1.07 in D63 was such a case. A Tenon block cannot see how a pointer is aligned.
- **`rep movsb` and `rep stosb` copy and fill `rcx` bytes in one instruction.** At 16 KB they take the same time as Rust within 5 %, for three alignments we tried (tested, one Intel CPU with `erms` and `fsrm`). At 1000 bytes they take 1.5 to 2.6 times as long as Rust, and up to 100 bytes about the same.
- **Options:** (a) vectors for copies, as planned; (b) `rep movsb` and `rep stosb` first, and vectors for searches only.
- **Choice:** (b). Two instructions instead of eight, and no new registers. The checker already has a term for "this range was replaced" (D35). The proof of a copy needs no loop at all.
- **Cost:** they use fixed registers and need the direction flag clear on entry. The C ABI promises that, so it becomes a listed assumption. Older CPUs run them slowly, but correctly.
- **Before they go in:** Ron's rule for speed features (D60), so the agent test of D63 covers them too, and Ron is asked for its tokens first.

## D71. How `rep movsb` and `rep stosb` are checked

- **Options:** (a) a `Kind` of its own, like `push` and `call`; (b) an `Ins` with operands that must be written out. (a): the registers are fixed, so operands would only be a second way to be wrong.
- **What must hold:** both ranges of `rcx` bytes lie in their regions, the target is writable, and within one region the ranges share no byte. An empty range may point anywhere, as for a `call`. The first two are what the CPU needs. The third keeps the meaning simple: with overlap the CPU copies bytes that it has just written.
- **What is known afterwards:** the range holds the bytes of the other range, or `al` (terms `Moved` and `Fill` inside `Splice`). Nothing about this is asked of the solver, so a copy of any length is proven in about 0.1 s.
- **Secrets:** the number of bytes and both places may not depend on one. The bytes may.
- **New assumption:** the direction flag is clear. No Tenon instruction can set it, and the C ABI promises it on entry. Reports list `direction-flag-clear` only for programs that use `rep`.
- **For agents:** one row in REFERENCE.md. All 65 programs in the repository give the same report as before, byte for byte (tested).
- **Tests:** 4000 random cases of each against this CPU, two regions and one; 22 programs that must be refused. 16 planted bugs are all caught, after a first round found 13.

## D72. The agent test for `rep movsb` and `rep stosb` (written before its runs)

- **Why:** Ron's rule for speed features (D60). Ron set 1.8 million tokens for it on 2026-12-29, and chose this size over the 64 runs of D63.
- **Runs:** the eight tasks of `FULL`, with the reference and checker of `main` after pull request 18 and with those of D71, once each with `claude-opus-5-6` and `claude-haiku-5-5`: 32 runs, by `bench/desk.py`. No task asks for a block copy or fill, so this measures harm and not use.
- **Passes if** the new version has no more failed runs than the old one, no accepted run is wrong, and for neither model the 95 % interval of the token ratio (`ratio.py`) lies wholly above 1. **If it has more failures** the instructions wait, and Ron hears why.
- **What so few runs cannot show:** a small rise in tokens. A run is repeated only if the session broke it, and then that is written here.
- **Result, 2026-12-29 (tested): passed.** All 32 runs right, no accepted run wrong, none repeated. Tokens new/old: 1.01 (0.998 to 1.02) opus, 1.07 (0.96 to 1.20) haiku. 1,764,489 tokens used.
- **Counts against it:** haiku got 8 of 8 at the first attempt with the old reference and 4 of 8 with the new one. The rule did not cover this. We read it as chance: haiku got 12 of 24 at the first attempt on the same tasks in D45, no run used `rep`, and none of the errors was about it. Sixteen haiku runs cannot settle it, so look at it again in the next agent test.

## D73. The library uses `rep` from 512 bytes on

- **Options:** (a) `rep` for every length; (b) the loops below a limit and `rep` from there; (c) two more blocks for long copies. (b): (a) makes 200 bytes slower, and (c) leaves the choice to the agent that calls.
- **The limit** is 512 (tested, one Intel CPU, three alignments): the loop is faster at 200 bytes, both are equal at 512, `rep` is faster from 700.
- **The headers stay.** The blocks put `rdi` and `rsi` back, so no caller changes and no approval was needed. The new path needs no `inv`.
- **Result** (tested, same machine): 16 KB takes 0.87 to 1.0 of Rust's time, before 3.4 to 5.5. 1000 bytes still take 1.6 to 2.4 times as long as Rust, and 100 bytes 1.0 to 1.9 times.

## D74. Facts are also used at the place that moved bytes came from

- **Problem:** a loop that doubles a pattern with `rep movsb` was refused, although it is right. After the copy, byte `i` is what byte `i - k` was, but the checker used the loop's `inv` only for byte `i`.
- **Options:** (a) let the solver choose the places; (b) also use each fact at every byte that the claim reads. (b): (a) makes answers depend on the solver's search.
- **Sound:** a `forall` fact holds at every place, so using it at more places never proves anything false.
- **Limit:** regions of bytes, and 32 places for each question.

## D75. Six vector instructions, and how they are checked

- **What:** `movdqu`, `movq`, `punpcklqdq`, `pcmpeqb`, `pmovmskb` on `xmm0` to `xmm15`, and `bsf`. This is the set of D63 without `por`: two 16-bit masks are joined with `shl` and `or` in general registers, and `bsf` then gives the position in 32 bytes directly.
- **Registers. Options:** (a) a register file and rules of their own; (b) numbers 16 to 31 in the tables that exist. (b): junk, loops, calls and `clobber` then follow the rules that agents already know, and that code is already tested.
- **`clobber` lists each one.** Naming all of them with one word is shorter, but would make a caller lose all sixteen.
- **Contract lines cannot name them.** There is no 16-byte number in the expression language, and loops need only facts about memory.
- **A vector is 16 byte terms**, so the solver never sees wide numbers.
- **`bsf` of 0** leaves an unknown value, so the source must be proven non-zero (`E-JUNK`). Its result is a new number with one small fact for each thing known: below the width, that bit is 1, each lower bit is 0.
- **Proofs. Options:** (a) a larger solver budget; (b) split the claim ourselves. (b): after a wide read, a `forall` is asked for each byte read, then for all other places; a claim about the result of `bsf` is asked once for each value. Together the pieces cover every case, so nothing false is proven. Before this, 32 bytes per pass ran out of budget; now it is L2 in about 7 s (a limit: D64 c).
- **Speed** (tested, one Intel CPU), 32 bytes per pass as a part of an ordinary Rust loop's time at 1000 bytes and 16 KB: search 0.08 (today's library 0.24), compare 0.08 and 0.04. `memchr` and `==` of Rust use 32-byte registers and are still 2.5 to 3 times faster at 16 KB; at 100 bytes all are about equal.
- **For agents:** REFERENCE.md grows by 31 characters. The rest is section 14 of SPEC.md (`tenon help vectors`). All 68 programs in the repository give the same report as before, byte for byte (tested).
- **Tests:** `tests/vectors.rs`: every form against this CPU and two decoders, programs to accept and to refuse. 29 planted bugs are all caught, after a first round found 23: test runs hid the other six, so new tests ask the solver directly.

## D76. The agent test for vector instructions (written before its runs)

- **Why:** Ron's rule for speed features (D60). Ron set 3.5 million tokens for it on 2026-12-29.
- **Runs:** the eight tasks of `FULL`, with the reference and checker of `main` after pull request 20 and with those of D75, twice each with `claude-opus-5-6` and `claude-haiku-5-5`: 64 runs, by `bench/desk.py`. No task asks for a vector, so this measures harm and not use.
- **Passes if** the new version has at most one failed run more than the old one, no accepted run is wrong, and for both models the tokens grow by less than 10 % with a 95 % interval that stays below 25 % (`ratio.py`). **Otherwise** vectors wait, and Ron hears why.
- **Order:** the first run of every task, model and version, then the second. The runs stop before 3.5 million tokens, and then what is missing is written here. A run is repeated only if the session broke it.
- **Also looked at,** because of D72: how often haiku is right at the first attempt. It is reported, and has no limit.
- **Result, 2026-12-29 (tested): passed.** 62 runs, 3,487,297 tokens. The last two, haiku on `find_header_end`, were left out to stay below the limit. New version: 31 of 31 right. Old version: 30 of 31, haiku failed `ring_read` once. No accepted run was wrong, and none was repeated.
- **Tokens new/old:** 0.99 (0.97 to 1.01) opus, 0.92 (0.70 to 1.20) haiku. The haiku number hangs on `ring_read`, where the old version needed many attempts both times. Without it: 1.02 (0.92 to 1.13). So there is no sign of harm, and none of help.
- **First attempts:** haiku 12 of 15 with the new version, 11 of 15 with the old. The weak first attempts of D72 did not come back.
- **Not clean:** 7 haiku runs, 2 old and 5 new, made one tool call that was not a benchmark command. We could not read what it was. Nothing was posted in the project by them.

## D77. Slow refusals of wrong vector code (measured, nothing changed)

- **Found by the reviewer:** some wrong edits of a 16-byte comparison take over 30 s to refuse; the right one takes 8 s.
- **Cause** (tested on the slowest one): the search for repairs. The right block asks the solver 230 questions, the wrong one 1337. Up to 12 repairs are tried, and each asks again about the same bytes.
- **Tried:** stopping at the first case that is not proven. 33 s became 32 s, or 28 s when a case that ran out of budget also stopped the attempt. Not worth a change in trusted code.
- **Next:** remembered answers (D64 c), or fewer repairs for blocks whose check is slow. Measure on wrong programs first, as in D57. Done in part: D79.

## D78. The library searches and compares 32 bytes per pass

- **What:** `find_byte` and `find_difference` use the vectors of D75 from 32 bytes on. Shorter inputs take the old path of 8 bytes per pass.
- **Options for short inputs:** (a) vectors and then single bytes, as in the test programs; (b) keep the old path below 32. (b): at 8 bytes (a) is about as slow as an ordinary Rust loop, and (b) takes 0.35 to 0.64 of its time.
- **The headers change:** `clobber` now lists the xmm registers and, for `find_difference`, `r9`. So another agent had to approve them, and a caller that keeps something in those registers is refused until it saves or moves it. The `give` lines are the same.
- **Result** (tested, one Intel CPU, three alignments, two Rust builds), time divided by that of the best Rust function, `memchr` or `==`: at most 1.06 up to 100 bytes, 1.9 to 2.3 at 1000 bytes, 2.5 to 3.1 at 16 KB. Against an ordinary Rust loop: 0.13 or less from 100 bytes on.
- **Goal of D60 for these two:** reached up to 100 bytes. Longer inputs need 32-byte registers.
- **Cost:** a check of one of them takes about 8 s, before 2 to 5 s.

## Trusted base

| Part | Where |
|---|---|
| Parser, control-flow, register, stack and call-graph checks | `src/syntax.rs`, `src/flow.rs`, `src/calls.rs` |
| Contract meaning and obligations | `src/contract.rs`, `src/symex.rs` |
| Secrets | `src/secret.rs` |
| What a device does: the `assume` lines of trusted blocks, and who approved them | each program and its log (D162) |
| Verdicts | `src/check.rs` (levels and contract checks) |
| Approvals, for who may change a header | `src/log.rs`, `src/edit.rs`, `src/keys.rs`, the `ed25519-dalek` crate, the issuer named in `tenon.trust` |
| Interpreter and input generator, for L1 | `src/interp.rs` |
| Instruction model and term rewriting | `src/model.rs`, `src/term.rs` |
| Long numbers and equal remainders | `src/long.rs`, `src/algebra.rs` |
| Sums of bits | `src/bits.rs` |
| Encoder, and the C convention in what `build` writes | `src/encode.rs`, `src/cabi.rs` |
| Remembered answers, for `check`, `edit`, `repair` and `approve` | `src/serve.rs` |
| Solver link, Z3 5.5.0, and for `build` Bitwuzla 0.11.1, which must agree | `src/solve.rs`, `tools/get-z3.sh`, `tools/get-bitwuzla.sh` |
| What CI enforces | `tools/check-commits.py`, `tools/check-trust.py`, `.github/workflows/` |
| Native runner, when its results are used as evidence | `src/native.rs` |

Also trusted: the Rust compiler, the `sha2` and `libc` crates, the operating system and the CPU. For what `build` writes, so are the assembler and linker. Callers outside Tenon are trusted to pass valid regions and to keep every `need`.

## D79. One check never asks the solver the same question twice

- **Measured first** (tested): in the slow refusal taken apart in D77, 836 of 1340 questions were word for word repeats within that one check, and took 55 of 77 s of solver time. The check asks, then each tried repair asks again, then the full proof of a repair.
- **Options:** (a) pass all answers on inside one check, not only the refuted questions of D57; (b) try fewer repairs; (c) remembered answers in a checker that keeps running (D64 c).
- **Choice:** (a). It loses no repair, needs no new program, and (c) can build on it. (b) loses repairs, which save agents attempts.
- **Why it is sound:** the key is the whole text that the solver reads and the values asked for, never a hash. Only `Proved` counts as proved; refuted and unknown both count as not proved. The answers live in memory, belong to one block's check and end with it. `build` passes on only answers on which both solvers agreed, because all solvers of one check are of the same kind.
- **Same report on every machine:** answers are handed over only when all parts of a step are done. If a failed claim stopped the other parts halfway, their answers are dropped.
- **Result** (tested, four cores): the refusal of D77 36 s to 13 s, another one 11.4 s to 7.5 s. 39 ordinary programs with one wrong line took 141 s in all and now 131 s; the best one went from 13.0 to 9.0 s. All 51 programs that we compared give the same report as before.
- **What is left:** the check itself, 1 to 8 s for most hard blocks. Two wrong vector programs that the reviewer found take 37 s, as before: they ask only 167 and 127 questions, nearly all answered with a proof, and no repairs are tried. The parts of those checks are badly balanced, since 40 s of solver time took 37 s on four cores. In general, 16 or 32 parts instead of 8 gave at most a fifth and sometimes nothing, so it stays at 8. After an edit most questions are the ones of the last check (D64), so (c) is next.

## D80. Safety first, in all parts of a check

- **Problem** (found by the reviewer of D79): two wrong vector programs took 37 s to refuse. Their only mistake was `bsf` of a number that can be 0.
- **Cause** (tested): the claims of a block are shared out over 8 parts. A part stopped before the claims about results only if it had found unsafe code itself. The other seven went on, for 38 s, and their findings were then thrown away: code that is not safe has no level.
- **Options:** (a) two rounds, first safety, then the rest; (b) safety parts and result parts in one queue, and a failed safety claim ends the result parts, also in the middle of a question.
- **Choice:** (b). (a) refuses as fast, but one correct program (`delete_range`) then took 8.1 s instead of 6.6 s, because the second round waits for the slowest safety claim.
- **Why it is sound:** the word to stop can only turn an answer into "unknown", like a time limit. It is given only when a safety claim has failed, and then the block is refused in any case. Safety parts are never stopped. Claims may be missing from the count only in that case.
- **Same report on every machine:** all safety parts always finish. What the stopped parts found or answered is dropped, because it depends on their speed.
- **Result** (tested, four cores): 37 to 40 s became 0.3 to 0.4 s for the two programs. Correct programs take as long as before (`delete_range` 5.7 s instead of 6.6 s). 78 programs, right and wrong, give the same report as before.
- **More cores:** with 17 parts at a time, forced on the same CPU, the same refusal takes 0.3 s, and 42 s if running parts are not told to stop. So telling them is needed, although four cores do not show it.
- **What is left:** wrong results of safe code, 1 to 14 s for hard blocks, and the check of right ones. That is for D64 c.

## D81. `tenon serve`: remembered answers between checks

- **Why:** D64 found that after an edit most questions to the solver are the ones of the check before. This is its option (c).
- **Options:** (a) a server that runs whole checks; (b) `check --watch`, which checks a file again whenever it changes; (c) a server for single questions, which every command asks by itself.
- **Choice:** (c). Agents keep their commands and get each answer from the command that they ran. With (b) they would have to wait for output of another process. (c) also speeds up `edit` and `repair`, and nothing about files, logs or keys moves into the server.
- **It is started by hand,** once. A `check` that leaves a process behind without a word would be hidden machinery.
- **What may be wrong with it, and what stops that:**
  - A client cannot store an answer. The server asks its own solver, and sends back what that said.
  - Each question that is not remembered gets a solver process of its own. The reviewer broke the first version here: commands inside one question left an `unsat` behind for the next one, and a wrong `parse_u64` passed. This costs time in the first check of a block, 0.1 to 0.4 s for most and 1.9 s for `three_fields`, which asks 264 questions. Letting plain questions share a process would need a trusted check of their text, so not now.
  - The key is the whole text of the question and the values asked for, never a hash.
  - The place where it listens is named after the hash of the running program, and after the path, size and times of the Z3 file, so a new build of Tenon or another Z3 starts with nothing. If the Z3 file changes, the server ends before it gives another new answer.
  - The directory must belong to the user and be closed to all others. A program of the same user can still pretend to be the server, as it can also replace `tenon`. That is why the report names `tenon-serve` under `assumed`, as the answer of `edit`, `repair` and `approve` does, and why `build` never asks it. Neither do `run`, which executes the code here, and `challenge`, whose claim goes into the log.
  - Each command first asks an easy question and leaves the server alone if there is no answer in 2 s. Later, an answer that is unclear, cut off or late makes that part of the check go on with a solver of its own.
  - Only the holder of a lock file is the server, so two that start at once do not both run (found by the automatic review).
  - "Unknown" is remembered only if the steps ran out, which would happen again.
- **Result** (tested, four cores): the same block again, 0.05 to 0.5 s instead of 0.6 to 9 s. 19 edits, each changing one line of an ordinary block that the server had seen: 14 answered in under 1 s, without a server 3. `delete_range` with a wrong bound took 0.5 s instead of 10 s. The slowest edit still took 5.1 s. Edits of vector code gain little.
- **Same reports** (tested): 55 checks with and without a server, and 79 more by the reviewer.
- **Cost:** when safety fails, a question that is under way in the server runs to its end, a few seconds at most, although nobody waits for it. Its answer is remembered. The memory is emptied at 1 GB.

## D82. The library finds line ends

- **What:** `find_crlf` in `programs/bytes.tn` finds the first CR LF with 16 bytes per pass, from 17 bytes on. Shorter inputs take a loop over single bytes. It needs no change in the language or the checker.
- **How:** it compares 16 bytes with CR and the 16 bytes one place further with LF, and joins the two masks with `and`.
- **"Not found" is `MAX`,** as in the task of milestone 4, although `find_byte` gives `n`. With `n` the proof ran out of solver steps in four wordings of the contract, and with `MAX` both solvers prove it.
- **Options for the short loop:** (a) as in milestone 4; (b) with the rare case, a CR, moved out of the loop. (b): 5.0 ns instead of 7.0 ns at 8 bytes, which is Rust's time.
- **Result** (tested, one Intel CPU, three alignments, two Rust builds), time divided by that of a plain Rust loop: 0.97 to 1.1 at 8 bytes, 0.25 to 0.28 at 32, 0.13 at 16 KB. Against `memmem`, the best common Rust library: 0.14 to 0.88 up to 100 bytes, 1.0 to 1.4 at 1000 bytes, 1.6 to 1.9 at 16 KB.
- **Goal of D60 for this routine:** reached up to 100 bytes and nearly at 1000.
- **The last bytes** go through the loop once more, at the last place where 17 bytes fit. Options: (a) a copy of the loop's body after the loop, as first written; (b) this. With (a) one question took 88 % of Z3's step budget, and the online tests once ran out of it. Why that machine differed is not known. With 8 other solver seeds, the three hardest questions of (a) failed 10 of 24 times. With (b) the hardest takes 17 %, none of 24 failed, and Bitwuzla's slowest answer takes 0.1 s instead of 9.6 s. The price is about 0.4 ns per call at 32 bytes.
- **Cost:** a first check takes about 3 s with Z3 alone.

## D83. What was written is asked about before what was read

- **Why:** a copy with vector registers, 64 bytes per pass, took 34 s to check (tested, four cores). The solver cannot split a claim about all elements by itself, so the checker does it: by the bytes just read (D75), or by the bytes just written (D67). After a copy both fit. The first asks about both ends of the copy, 128 bytes, and four of its questions ran out of steps.
- **Options:** (a) the split by written bytes first; (b) fewer facts in the questions of the split by read bytes; (c) leave it, and copy 32 bytes per pass. (a): it only swaps two calls. (b) needs new reasoning in trusted code, and (c) gives up speed.
- **Why it is sound:** each split proves the whole claim by itself, and nothing in either changed. If one fails, the other is still tried.
- **Result** (tested): that copy takes 4 s, and its hardest question 10 % of Z3's steps instead of 45 %. A shorter one in `tests/vectors.rs` takes 4 s instead of 69 s. The five library routines and their times stay as they were.
- **Still refused:** the same copy with `inv rcx <= n - 64` and `jbe`, before and after this change (`GAPS.md`).
- **Also:** a solver found by its bare name now counts as the file that `PATH` leads to, given in full, so `tenon serve` works with it and is not tied to a file of that name in the current directory.

## D84. The library copies and fills with 16-byte registers

- **What:** `copy_bytes` and `fill_bytes` write the last 64 bytes first and then 64 bytes per pass from the start, up to the place where those begin. Lengths from 16 to 63 do the same with 16 bytes, 8 to 15 with two writes of 8. From 1024 bytes on they use `rep`, before from 512 on. No change in the language.
- **Options:** (a) 64 bytes per pass; (b) 32; (c) as before, 32 bytes per pass through four ordinary registers. (a) is faster than (b) at 100, 300 and 500 bytes and about equal at the other lengths tried, and faster than (c) at every length up to 1000 bytes on average.
- **One loop, no rest:** the last bytes are written twice instead of having a loop of their own. That is less code to prove, and faster.
- **The limit** is 1024 (tested, one Intel CPU, three alignments): the loop is clearly faster at 700, about equal at 1000, and `rep` is better on average from 1500 on. It fits an AMD Ryzen 5 7600X too: the loop is faster at 700, `rep` equal or slightly faster at 1000 (`evidence/speed/README.md`).
- **Headers:** only `clobber` changed. Both now list xmm registers, and the copy no longer `r10` and `r11`. Another agent approves that (D27).
- **Result** (tested, three alignments, two Rust builds), time divided by Rust's: the copy 0.60 to 0.83 up to 32 bytes, 1.0 to 1.3 at 100 instead of 1.4 to 2.0, 1.4 to 2.0 at 700 instead of 2.5 to 2.8. The fill 0.88 to 1.3 at 100 and 1.1 to 1.8 at 700. At 1000 bytes there is little gain.
- **Goal of D60:** reached up to 64 bytes and from 16 KB on. Between, Rust's `memcpy` uses 32-byte registers and lines up its writes, and a Tenon block cannot do either.
- **Proof:** both solvers. The hardest question takes 10 % of Z3's steps for the copy and 9 % for the fill, and also holds with six other seeds. Needs D83 to be checked in 4 s instead of 34 s.

## D85. One wrong byte settles a claim

- **Why:** a wrong copy with 64 bytes per pass took up to 206 s to refuse. The search for repairs tries 12 changes, and for each the checker split the claim by the bytes written, met a byte that it could not prove, and then split it again by the bytes read. That second split took 85 % of the solver's time (tested), and it has to cover the failed byte too.
- **Choice:** after a written byte has failed, the bytes read are not asked about. The split by the values of `bsf` still is, because one byte may need it. The whole claim is still asked last, since it can give an example of what is wrong.
- **Why it is sound:** it only leaves out attempts to prove. A claim that was refused stays refused.
- **What it could cost:** a right block that passed before might now be refused. The second split first asks about all other places with fewer facts, so a byte that ran out of steps could be proved there (found by the reviewer, by reading). None was found: 279 random changes to seven blocks that copy or fill, 23 of them with repairs, and 100 older programs give the same reports as before (tested by the reviewer).
- **Tried and dropped:** also leaving out the whole claim when the byte ran out of steps. 43 s instead of 51 s in that one case, no gain in another, and it could hide an example.
- **Result** (tested, four cores): 206 s became 46 s. Two other wrong versions still take 48 and 14 s. 20 randomly changed programs whose check takes over 1.5 s give the same report as before, 5 of them with repairs.
- **Also:** a bare solver name now leads to the first file in `PATH` that this user may run, and a name that leads to none is refused, also when `PATH` is not set (found by the reviews of D83).

## D86. A public repository with a cleaned history

- **What:** Tenon goes public under the MIT and Apache 2.0 licenses, in a new repository, `tenon-lang`. Decided by Ron on 2026-12-29.
- **Options:** (a) make this repository public; (b) rewrite its history first; (c) copy `main` with a cleaned history into a new one. (c), chosen by Ron: 28 merge commits carried a private email address, and GitHub keeps old pull requests as they were, so (b) would not remove it everywhere.
- **What differs:** the author address of those merges, and links to private conversations in commit messages. All files are the same in every commit. So signatures and fingerprints, which cover files, stay valid, but commits have other names. Pull request numbers from before the move belong to the old repository.
- **`tools/check-commits.py` named its first commit by a short name,** which does not exist in the copy. Options: a tag with that name, or both full names in the script. The second: a tag with the short name on the newest commit made the old script check 0 commits instead of 155 (tested), so whoever can push a tag could switch the rule off. Git never takes a full name for a tag. Where neither commit exists, every commit is checked. Test: `tests/check-commits.sh`.
- **The `trust` job needs a setting of the repository.** Since 2026-12-02 GitHub blocks `pull_request_target` in public repositories unless a policy allows it (Settings, Actions, Policies). Ours allows it for `.github/workflows/trust.yml` only, and only for runs started by the owner's account, allowed by Ron on 2026-12-29. The job reads a pull request with git and runs nothing from it. Without the policy, or for a pull request from someone else, the job does not run, and whoever merges must have another agent run `tools/check-trust.py` with the script and program of `main`.

## D87. Allocators: a block can return a pointer into a region that it was given

- **Tried first** (tested): an arena and a pool written with Tenon as it was. Both were proven at once, with positions in place of pointers. So contracts were already strong enough. What was missing: C expects `alloc` to return a pointer or `NULL`, and `free` to take it back.
- **Options:** (a) stay with positions; (b) `ptr REGION`, a pointer into a region of the same header, or null; (c) owned pieces: `alloc` splits a new region off, `free` joins it again, as in Rust or in separation logic (StarMalloc, Verus' mimalloc).
- **Choice:** (b). It changes D13, which planned (c) for milestone 6.
- **Why not (c):** the set of regions of a block would change while it runs, and regions would get holes. Flow analysis, solver translation, interpreter and secrets would all have to follow that, and all are trusted. (b) keeps one region for the whole heap, so every rule about bounds, overlap and calls stays as it is. That two pieces do not overlap is arithmetic, which the solver does well.
- **What (b) gives up:** a use after `free` is not an error of the type system. It stays inside the region, so it is memory-safe, and a contract about contents fails. Listed in `GAPS.md`. (c) can still come later, on top.
- **A number in contracts:** `p` is the element's index and `MAX` is null, the same sign for "none" as in D50 and D82. So there is no new kind of value in contract lines, and a caller can write `heap[p]`.
- **One type, always nullable.** A second type for "never null" would save a `test`, but a `give` that rules out `MAX` does the same.
- **Why null cannot be mistaken:** a result must lead to an element inside the region, never to its end, because the end of an empty region at address 0 would be 0. That no region holds address 0 is a new assumption, listed in reports that depend on it.
- **Kept apart in the checker:** a pointer that may be null is a kind of its own (`Near`) until it is moved. Only on it may `test r, r` ask for null: an ordinary pointer that has left its region can hold any address, also 0.
- **Safety of the pool against its own data:** `pool_alloc` and `pool_free` compare what they read from memory before they use it, as L0 demands. A block in use is marked in `link`, so giving one back twice, or a pointer to its middle, is refused with 0 at run time, and `need` lines about the lists are not necessary.
- **Result** (tested): `arena_alloc`, `pool_init`, `pool_alloc` and `pool_free` are L2 with both solvers, in under 2 s for the file. A C program takes and returns 200,000 blocks and compares each with its own record.
- **Everyday Tenon stays as it was:** the short reference gets one sentence, and the rest is `tenon help pointers`, as with vectors.
- **Speed** (tested, one Intel CPU, the best of 15 runs of 100,000 calls, two repeats): the arena 1.1 to 1.5 ns per call, Rust 1.1 to 1.3. The pool 3.1 to 4.2 ns for taking and giving back, the same code in Rust 2.3 to 2.9, Rust's `Box` 13 to 15.

## D88. Whole applications are part of the goal

- **Decided by Ron** on 2026-12-29: Tenon is meant for whole applications in the end. Small, critical routines, called through C, come first.
- **What it changes now:** the README, which said that applications were not meant. The order of the work stays. A choice that would block applications later needs a reason here.
- **Not decided:** how to get there. One idea is a simpler language on top of Tenon.

## D89. Claims about bytes that were written at two places

- **Why:** the faster library routines need it. Turning a block round writes 8 bytes at each end per pass, and inserting a byte ends with two writes that overlap. The checker split a claim by the written bytes only if they formed one run (D67). Otherwise the solver got the whole claim and ran out of steps, although the claim was true and both solvers can prove it, Z3 with about twice the steps.
- **Options:** (a) a larger step budget; (b) more hints in the program; (c) split by two runs as well. (a) makes every refusal slower: of the questions that failed, some needed two to three times the budget, and one did not end within 100 s. Five other wordings of the loop did not help (b). So (c), and three smaller changes that it needs.
- **What changed,** all in `src/solve.rs` and `src/term.rs`:
  - The written bytes may form two runs. The run with the newest write is asked about first, byte by byte. The next is asked about only where the first did not write, so its question no longer holds the first run's writes. Then come all other places, without any of these writes.
  - `x - 16 + 1` now counts as `x` plus a constant, so bytes behind and before `x` are seen to lie side by side.
  - `a - (a - b)` becomes `b`, for the index `n - 1 - (n - 1 - i)`.
  - Each question about one written byte, or about all other places, is first asked with few facts, only those about the memory that the claim reads, at the places where it reads, with a tenth of the step budget. Then with all facts. A question that runs out of steps with all facts is asked once more with few facts and the whole budget, also if the claim is not split. Neither is always easier: one question of `reverse.tn` took 6 s with few facts, and less than 0.1 s with all.
- **Why it is sound:** every place is in one of the runs or in neither, and all three cases are asked about. Leaving a write out is right wherever the question already excludes the places of that run. Fewer facts never prove more. The two rewrites hold for all 64-bit numbers.
- **Result** (tested, four cores): a reversal with 8 bytes per side is proven in about 13 s, also with four other solver seeds. An insertion with 64 bytes per pass takes about 50 s, also with those seeds. The 64-byte copy with `jbe` from D83, refused before, is proven in 1.3 s. All 34 program files of that day get the same report as before, in about the same time.
- **Refusals:** one wrong 64-byte copy takes 39 s instead of 55 s. Another, with `add rcx, 65`, takes 203 s, before 221 s: that time goes to the search for repairs (`GAPS.md`).
- **Tests:** `claims_about_two_written_runs`, `a_block_turned_round_is_proven`, `long_copies`. Planted bugs: 10 new or changed ones in `evidence/speed/sabotage.py`, all noticed.

## D90. Wrong wide copies are refused sooner

- **Why:** one wrong 64-byte copy took over 200 s to refuse. Each attempted repair of a loop that writes 64 bytes per pass first asked about every written byte and only then about all other places, where most wrong claims fail. All pairs of repairs were tried, also when the first one worked.
- **Options:** (a) stop the search after a number of attempts that run out of steps, as `GAPS.md` planned; (b) a smaller step budget for repairs; (c) ask in a better order and do not try what is not needed. (b) lost 6 of 30 good repairs in D57, and (a) loses some as well. (c) loses none, so (c).
- **What changed:**
  - `src/solve.rs`: a claim that is split by written bytes is asked about all other places first, then byte by byte.
  - `src/solve.rs`: the question with few facts (D89) leaves out loaded values that the claim does not mention. For those it mentions, it now has the facts about the memory they came from.
  - `src/solve.rs`: of two written runs, the one whose oldest write is newer is asked about first. Before, a single late write beside the older run made that run come first, with all writes of the other still in its questions. With four other solver seeds one such question ran out of steps.
  - `src/check.rs`: pairs of repairs are tried in groups of four, until one passes. Only the first was ever reported, so the report stays the same. The size of a group does not depend on the machine.
- **Why it is sound:** the same cases are asked about in another order, and all of them must be proven. Fewer facts never prove more. A repair is still reported only after a full check.
- **Result** (tested, four cores): the copy with `add rcx, 65` is refused in about 40 s, before 203 s, with the same repair. Four other wrong copies took 1 to 22 s. An insertion with 64 bytes per pass is proven in 40 to 55 s, before in 50 to 60 s, also with four other solver seeds. In the hardest cases the last try, with few facts, needs up to 63 % of the step budget. All 35 program files get the same report as before.
- **What is left:** most of those 40 s are attempted repairs that run out of steps. (a) stays possible if a real case needs it.
- **The price:** where one written byte is wrong, one or two more questions come before it.
- **Tests:** `a_wrong_byte_is_enough` counts the questions for both kinds of mistakes. `a_late_byte_does_not_make_its_run_the_newer_one` counts them for two runs: 17, before 23. Six planted bugs are new or changed in `evidence/speed/sabotage.py`. One of them, a pair reported without a full check, was missed at first, so `a_pair_that_only_mends_what_failed_is_no_repair` was added. Now all are noticed.

## D91. Use after free: `live` lines

- **The gap** (D87): after `pool_free` a block could still write to the memory. That is safe, as it stays inside the region, but it is a mistake, and only a contract about contents could notice.
- **Options:** (a) owned pieces: `alloc` splits a region off, `free` joins it again; (b) a pointer type that is used up by `free`; (c) a header line that says when an element of a region may be touched, as a rule about the allocator's own records.
- **Choice:** (c), `live heap[i]: i >> 3 < n && link[i >> 3] == MAX`. Each access must meet only elements for which the line is true at that moment, else `E-LIVE`.
- **Why not (a):** as in D87: the set of regions would change while a block runs, and every trusted part would have to follow.
- **Why not (b):** the heap is one region, so code reaches the same bytes by index or through a copy of the pointer in another register. A rule about one pointer proves nothing about those.
- **`rep` writes byte by byte,** so it could end its own right half way. With more than one byte it may not write what the line reads. Found by an automated review.
- **It cannot be forgotten:** a block that calls an allocator must have a line that means the same as the allocator's, for whatever memory holds. So the rule goes up through all callers to the C boundary, where the header's comment says it.
- **A callee without a line** may touch all that it gets, at any time. So it may get only live elements, and may not change what the line reads.
- **Not a part of L0.** The line depends on what memory holds, and L0 may not rest on contents. A block that breaks it is still memory-safe and not `ok`. Nothing else in the checker relies on a `live` line, so a mistake in this part cannot make an unsafe program pass.
- **Memory as it is, not as on entry:** so `old`, and a `def` that reads memory, are refused in the line. The line must make sense for every element whatever memory holds, because it is also asked later.
- **What it does not notice** (`GAPS.md`): a pointer kept until its block was handed out again. And code that writes the allocator's records itself can make the line true.
- **Cost for everyday Tenon:** none without an allocator. The short reference grew by half a sentence, the rest is in `tenon help pointers`.
- **Result** (tested): the arena and the pool are L2 with their lines, both solvers, 1.3 s for the file. Reading a block after `pool_free` is refused, with a run as example. Of 24 mistakes planted in this code the tests notice all.
- **Fresh memory:** `need forall i in 0..n: map[i] == 0` was refused with `E-UNKNOWN`, because no input drawn by chance fits. If none does, inputs with memory full of zeros are tried now, and larger inputs count too (tested).
- **Beside it:** the check that a contract allows one result only now uses a result that it has just shown to be fixed when it asks about the next. Without that, the contract of an allocator that finds the first free place ran out of steps (tested).

## D92. Both solvers get one question, so the question itself is tested

- **Why:** `symex.rs` turns a block into questions, and `term.rs` rewrites them on the way. A mistake there passes both solvers (D49). So far random terms and planted faults were all that stood against it.
- **Options:** (a) a second translation, written by another agent, and compare the answers; (b) compare the walk with real runs; (c) move the translation into a proof assistant. (b) now: (a) doubles the trusted code and the author may misread the same line in the same way, and (c) is milestone 7.
- **How:** `tests/walk.rs` runs a block on real numbers in `interp.rs`, which is itself compared with the CPU, and asks the solver at each step whether the walk allows this state there. If it does not, the walk believes something false. It covers every program in the repository, random code of every form, and `rep` between different places.
- **Rewriting:** `tests/rules.rs` gives each constructor of terms every kind of operand and lets Z3 prove that the result equals the plain operation. No rule was wrong.
- **What this does not show:** that the walk asks about everything it should. That stays with the planted faults and the review.
- **Tested against itself:** `evidence/gaps/sabotage.py` plants 17 mistakes in both files. The first round missed four. For three no program copied between different places with `rep`, looked at the count after it, or moved a pointer down. A test was added for these. The fourth showed that the test of rewriting skipped results it had seen from other operands.
- **Planted bugs that no longer fit:** 8 of the 240 matched no line any more, or more than one. They are matched again, and `tests/planted.py` runs with the ordinary tests. The price: whoever changes such a line of the checker also has to adjust the planted bug.

## D93. Smaller promises that nothing checked before

- **One key, one name.** Options: (a) trust the issuer; (b) let the tool check what it can see. (b): within a log a key signs under one name, and a name has one key under one issuer. `tenon key issue` keeps a list and refuses a second of either. CI looks across all logs.
- **Old issuers.** A stolen old issuer key could still certify lines in a new log. CI now asks that every new line is certified by the last issuer in `tenon.trust`. Old lines stay valid.
- **Key files** that other users may read are refused, as `ssh` does.
- **git** in the two CI scripts ignores replace refs and graft files, which could show another history than the one that is merged.
- **Reading back.** Options for the encoder: (a) more tests; (b) a second encoder; (c) a decoder in the tool, sharing no code or table with the encoder, that compares the bytes with the program each time. (c): it covers the very bytes that are shipped, and it can only refuse. It accepts one spelling of each instruction, the one Tenon writes. In its first version it accepted unneeded prefix bytes, which the test with changed bits showed.
- **Tested:** all forms of `tests/encoder.rs`, every single changed bit in one of seven of them and in a linked image, and 3 million random byte strings, compared with iced.

## D94. A `loose` line has to free something

- **What:** if the contract is still strong without a `loose` line, that line is `C-LOOSE`.
- **Options:** (a) a warning; (b) an error. (b): an unneeded line hides a later change that would need it, and one program should have one form. It only refuses where the solver has proven that the line is not needed; without an answer nothing is said.

## D95. `wipe` and `reveal`

- **Why:** an attacking agent found secrets left in registers after `mod_add256` (D54), and a tag comparison whose result decides a jump could not be written.
- **`wipe`,** options: (a) insert clearing code; (b) check that the code clears. (b): Tenon has no hidden instructions. It is opt-in, because most callers do not need it and clearing costs time.
- **Stack slots** count as used by whatever was pushed last. A pushed register that is not an input counts as secret, since the caller may keep one there, and so does everything that a callee without `wipe` pushed.
- **What a reviewer broke.** The first version was refused in review with nine accepted programs that kept a secret: after a call it took flags, `clobber` registers and stack space as cleaned that the callee need not have touched, it did not see the caller's own registers when they were moved, nor the unused part of a register with a narrow result, and `reveal` of a part of a region made all of it public. Now everything that this block did not set itself counts as secret, results are `u64`, and a region is public only where both headers give the same fixed length. Each of the nine is in `callees_may_wipe_and_reveal`.
- **`reveal`,** options: (a) an instruction that makes a register public inside a block; (b) a header line for a result. (b): it is in the contract, so another agent has to approve it, and it is the callers who rely on it. The price is a call.
- **Intel's list** (its page of instructions with data independent timing, read on 2026-12-29) has every instruction that Tenon lets touch a secret. `rep movsb` is on it, with a time that depends on the count, which Tenon keeps public. `rep stosb` is too, but Intel's document 932747 of November 2026 says that it will be removed, so filling with a secret byte is refused now.

## D96. An allocator for blocks of any size

- **Options:** (a) lists of free blocks with sizes written into the heap, as in `malloc`; (b) a separate map with one byte for each 16 bytes of the heap; (c) blocks split in halves (buddy system).
- **Choice:** (b), `heap_alloc` and `heap_free` in `programs/heap.tn`. In the map 0 is free, 1 starts a block, 2 continues it.
- **Why:** giving back needs no merging, since neighbouring zeros are one piece already. The heap itself is only read by its owner, so a write past a block cannot damage the bookkeeping. And its `live` line is short: `map[i >> 4] != 0`. (a) needs contracts about linked lists, which Tenon has no words for, and is faster with many blocks. (c) wastes up to half the memory.
- **"The first place with room" without "there is":** a sequence counts how many free units in a row are still missing, `left[j + 1] = if map[j] == 0 && left[j] != 0 then left[j] - 1 else k`. The block ends where it is first 0. That fixes one result for each input.
- **What it refuses at run time:** null, a pointer to the middle of a block, and the same block twice. `heap_free` returns how many units it gave back, or 0.
- **Written in parts:** the search with vectors in one block was more than the solver could do. With `map_next` and `map_mark` as blocks of their own, each part is easy.
- **Margins** (tested, four seeds): the hardest question takes at most 44 % of Z3's steps. Before, it was 80 to 120 %. What helped most was to write `a + k <= m` and not `a <= m - k` in `give` lines (84 % to 14 %), and to define a number in the header in the same way as the code computes it.
- **Result** (tested): all four blocks are L2 with both solvers. A C program makes 300,000 steps and compares each result with a plain search. Two callers are proven, one that takes the place of a block it gave back, and one that leaves the map as it was.
- **Speed** (tested, one Intel CPU, pairs of taking and giving back): 5 to 8 ns for up to 16 bytes, 24 to 30 ns for up to 100, about 440 ns with 1000 blocks in use. The same method in plain Rust: 6 to 9, 20 to 25 and 670. `malloc`: 14 to 18, 9 to 15 and 15.

## D97. `exists` in contracts

- **Why:** "0 means that the buffers differ" and "there is a zero in the buffer" could not be written, so a compare that stops early had no full contract.
- **Options:** (a) free nesting of `forall` and `exists`; (b) `exists` where `forall` may start a line, not under a `forall`; (c) a name for the element, given by the code. (b): (a) leads to questions that solvers often leave open, and (c) needs a new kind of variable and one more thing to get wrong. (b) covers every case we met.
- **How:** relied on, it is a new number about which only the line is known. To be shown, its opposite, "no element is so", becomes a fact for all elements, and the solver has to find a contradiction. That is the usual rule of logic, and a wrong use of it is among the planted bugs.
- A true line can be refused, because the solver only tries elements that the code or the contract names. The message then says so.
- Safety still never rests on memory contents: a search for a byte that is known to be there needs its compare with the length.

## D98. Products of wide numbers

- **Why:** 256-bit multiplication, the core of most public key code, could not be specified.
- **Meaning:** as long as both factors together, so it never overflows. Written out in rows, as on paper.
- **Proof, options:** (a) give the solver the products; (b) replace each 64-bit product by a free number first, about which only its largest value is known, and compare sums; (c) a second kind of prover for algebra. (a) does not end even for 128 bits. (c) is a new trusted part. (b): if the claim holds for any numbers, it holds for the products, so it can only refuse too much; the real products are asked about if it fails. Long numbers are shown element by element, each with those below as facts.
- **Carries** are now described by top bits instead of comparisons, in the model of `adc` and in contracts. It is the same value, tested against the CPU, and the solvers need far fewer steps.
- **Measured** on one machine: a 256 by 256 bit product, one block for a row and one that adds four rows, checks in 1.6 s; `build` with both solvers takes 12 s.

## D99. `div`, and `/` and `%` in contracts

- **Why:** writing a number in decimal, hash tables and time arithmetic need division.
- **Options for the instruction:** (a) none, multiply by a constant instead; (b) `div` as the CPU has it, 128 by 64 bits, if the quotient fits; (c) `div` with `rdx` = 0. (a) cannot be proven by either solver within 40 s and does not divide by variables. (b) needs a claim about a 128-bit number before each use. (c): one simple rule, and it cannot stop the program. That is the 44th everyday instruction.
- **`E-DIV`** is part of L0: `rdx` is 0 and the divisor is not. Afterwards the flags are unknown.
- **Secrets:** the time of `div` depends on the numbers on many CPUs, so a secret in it is refused.
- **Proof:** quotient and remainder become free numbers, too. For a constant divisor c, `q <= MAX / c`, `r < c` and `a = q * c + r` say exactly what they are, so that question replaces the first one. For others some true facts are used first, as in D98. `terms.rs` checks these facts on numbers.
- **Measured:** `write_u64`, any number as decimal text, checks in 6 s and is refused in 5 to 28 s when wrong. That is slow, and stands in GAPS.md with the other hard blocks.
- No `<<` was added. Shifts in code are by constants, and `x * 8` already says it.

## D100. The library reverses a block and inserts a byte

- **What:** `reverse_bytes` turns a block round in place. `insert_byte` moves the bytes from `pos` on one place up and writes the new byte. Both are ordinary Tenon in `programs/bytes.tn`. The language does not change. The contracts are those of the milestone 4 tasks, with other register choices where needed.
- **Why these two:** Ron chose more routines before 32-byte registers. As plain loops, these took 3.3 and 48 times as long as Rust on long blocks, the worst of all our examples.
- **How to reverse:** 8 bytes from each end per pass, turned with `bswap`. Options: (a) this; (b) 16 bytes from each end. (b) was hardly faster, because `bswap` is the limit, and Tenon has no instruction that reorders the bytes of a vector register.
- **How to insert:** 64 bytes per pass from the end down, then 16, then two writes that overlap for the rest. Options: (a) 32 bytes per pass; (b) 64. Both are equal up to 1000 bytes. At 16 KB (a) takes about 3 times Rust's time and (b) 1.7 at best, and both take 40 to 60 s to prove. So (b).
- **Result** (tested, one Intel CPU, three alignments), time divided by Rust's, whose insertion calls the C library's `memmove`:

| Bytes | Insert | Reverse, Rust for any CPU | Reverse, Rust with AVX2 |
|---|---|---|---|
| 8 | 1.1 to 1.2 | 1.3 to 1.4 | 1.1 |
| 32 | 1.0 | 0.61 to 0.65 | 0.91 |
| 100 | 0.9 to 1.0 | 0.76 to 0.84 | 1.0 |
| 1000 | 1.5 to 1.6 | 0.51 | 2.3 to 2.5 |
| 16384 | 1.7 to 3.3 | 0.49 to 0.52 | 2.5 to 4.1 |

- **Goal of D60 for these routines:** met at 100 bytes, missed at 16 KB, except for reversing against Rust built for any CPU.
- **Proof:** both solvers. Z3 alone takes about 15 s for the reversal and 40 to 55 s for the insertion, and both also pass with four other solver seeds. An edit of `insert_byte` is therefore not checked within a second (`GAPS.md`).
- **Tests:** C compares both with its own loops at every length up to 300 and around the limits. Seven wrong versions are refused. The wrong versions of the whole library moved to `tests/broken_library.rs`, so that the online run puts them on another machine.

## D101. The pool is as fast as the same code in Rust (corrects D87)

- **D87 said** 1.3 times slower. Measured again with both called in the same way, there is no difference to close, so `programs/alloc.tn` stays as it is.
- **Result** (tested, one Intel CPU, the best of 60 rounds, six runs), nanoseconds per call: taking a block 1.5 to 1.8 in both, giving 500 back in random order 1.8 to 2.1 against 1.8 to 2.3 in Rust. Taking one and giving it back at once: 2.4 to 2.9 against 2.5 to 2.9.
- **Why D87 saw a difference:** probably the place of the code in memory. A second copy of Tenon's own bytes, linked elsewhere, differs from the first by 0.3 ns in every run. Rust's compiler also makes nearly the same instructions as ours. We no longer have the old test program, so this cause is **assumed**.
- **What stays true:** Rust can put such a short function into its caller and save the call. Tenon cannot do that for code in C or Rust.

## D103. Memory of whole elements, and a second way to ask

- **Why:** a sorted insert into 64-bit elements, some ring buffers, and a pool block taken and given back were right and ran out of budget. The solver spent it on bytes that overlap in thousands of ways, although the code only touches whole elements.
- **Options:** (a) more steps; (b) a second model of memory, with elements instead of bytes, in the checker; (c) the same model, but another question for the solver where that is certain to mean the same. (c): (a) makes every refusal slower as well, and (b) is a large trusted part.
- **How:** the last bits of many offsets are known, since `i * 8 + 3` ends in 3. Two such places with different last bits never meet. If every read of an array is a known byte of a whole element, the array becomes an unknown function from the element's place to its value, and a read after writes becomes a choice between the written values. Nothing is lost: any function is some memory, and any memory is some function.
- **Bytes the same way, but only on a second try.** With bytes, that question is slower for most programs (a third more time over all 40), and much faster for ring buffers. So it is asked when the first one ran out of steps. No answer other than "out of steps" is ever asked twice.
- **Promises in another element size:** a callee's `forall` about bytes is now used at each byte of the caller's element, not at the first only.
- **One result:** the places tried for `buf[t + i]`, `buf[i - k]` and a choice of the two are now found in every spelling, before only for `buf[i + t]`.
- **Tested:** 240 random questions about elements of 2, 4 and 8 bytes get the same answer in all three forms (`elements_are_read_as_their_bytes`). Planted bugs are in `evidence/gaps/sabotage.py`. All programs in the repository give the same reports as before, in the same total time.
- **Result** (one machine): the sorted insert takes 1 s, before never. Of 36 old attempts by agents to read a ring buffer, 2 run out of budget, 7 before.

## D104. Checks that C callers can switch on

- **Why:** the best proof says nothing if C passes a wrong length. The header only repeated the contract as a comment.
- **Options:** (a) leave it at the comment; (b) checks inside the blocks; (c) checks in the C header, written from the contract, off by default. (c): (b) would be hidden instructions, and they would cost time in every call. (c) costs nothing when off, and the program under it stays byte for byte the same.
- **How:** `tenon build` writes a function `tenon_checked_NAME` for each block that C can call, and a macro that puts it in the place of the block. A line that does not hold ends the program and is named.
- **Not trusted:** no proof rests on these checks, and a report does not mention them.
- **Tested:** `c_callers_can_be_checked` has a right and a wrong call for every operator and every kind of check. All C test programs run with and without them.

## D105. The solver names inputs that chance does not find

- **Why:** a table with given contents, as for squares, CRC or character classes, could not be asked for in a `need` line. No generated input had these contents, so the contract counted as possibly empty.
- **Options:** (a) believe the solver's answer that the lines can be true; (b) let it name an input, and evaluate the `need` lines on it; (c) a header line with an example. (b): (a) rests on an answer about all elements that solvers do not give reliably, and the tests would still have nothing to run on. (c) is one more thing to write.
- **How:** for regions of up to 4, 16 or 64 elements, or up to 256 if the header fixes the length, every `forall` is written out, and the solver gives numbers and bytes. What it names counts only if evaluating the `need` lines says that it fits, so a mistake here cannot pass a contract.
- Only blocks with fewer than ten generated inputs get this. They then have up to ten, as many as L1 asks for, with different numbers.

## D106. No search for pairs of edits where single ones exhaust the solver

- **Why:** wrong code that copies 64 bytes per pass was refused only after 37 s to more than 200 s. Most of that went into repairs made of two edits, each of which used up the solver's budget.
- **Options:** (a) a smaller budget for repairs, rejected in D57 because good repairs were lost; (b) stop the whole search at the first question that runs out; (c) try all single edits, and pairs only if no single edit ran out. (c): (b) loses repairs for ring buffers.
- **Measured:** 40 programs with one wrong instruction or `inv` line each. All get as many repairs as before. For the copy code, one of them lost a "repair" of two edits that made the fast loop unreachable, which is no loss.
- The full check of a repair used to stop all its parts at the first failure, at a point that depends on the machine, and so did the count. Now each part goes on to its own first failure. The reviewer found this by reading.
- The rule counts questions, not time, so the report stays the same on every machine.

## D107. A refused `inv` says when memory facts are the reason

- **Why:** a block that called `arena_alloc` had just learned `n > 0` from the promise of that block, and Tenon refused `inv r8 < n` with "can be false". That promise mentions memory, so L0 does not use it (SPEC section 7). The message did not say so, and looked like a mistake of the checker.
- **Options:** (a) let such facts count for L0; (b) explain it in SPEC.md only; (c) ask the solver once more with all facts and say so in the message. (c): (a) would let safety rest on contracts that may be only tested, and (b) is read only by those who know what to look for.
- This changes a message about a claim that has already failed, never an answer. It is one question with a short budget per refused line, and none in the search for repairs.
- The same block showed that one claim about a whole region after two calls ran out of budget, and the same claim in parts (`0..a`, `a..b`) did not. SPEC.md now says so at `E-UNKNOWN`.

## D108. The issuer key leaves the temporary machines

- **Why:** three issuer keys in a row were lost, because the machines that held them are reset without notice. Each loss needs a new line in `programs/tenon.trust`, a merge past a check that fails on purpose, and new certificates for all agents.
- **Options:** (a) a secret of GitHub Actions that certifies on request; (b) a key on Ron's own computer, used only in sessions that Ron allows; (c) go on and replace it after each loss. (a) lets anyone who may start a workflow certify a name, and (c) makes replacing the key a habit, which is the change that deserves the most attention. Ron chose (b).
- **What stays the same:** the key never leaves that computer, old signatures stay valid, and new ones need a certificate from the last line of `tenon.trust`.
- **The price:** a new agent can only sign after Ron has allowed one session.

## D109. What fresh agents made of the new features

- **Measured** (`evidence/agents/`): 8 new tasks, two models, two runs each. `ptr` with an arena and a pool, `exists`, products of 128 bits, division, and programs with calls written from nothing. All 32 programs passed, and all were right on 400 hidden cases each. Opus needed 1.1 tries on average, haiku 2.5.
- **Attacks on longer contracts:** two agents planted 8 faults in the contracts of six real routines, with code that is proven to do the wrong thing. Six others, of three models, had to judge the 12 contracts. They found all 24 faults they were shown, each with a right example, and called none of the 12 right contracts wrong.
- **What it cost:** 2.39 of the 3.5 million tokens that Ron allowed.
- **What went badly:** two haiku runs needed 6 and 7 tries. One wrote `inv forall i in 0..n: heap[at + i] == 1` and was told four times that the `give` line that follows from it can be false. The other wrote `secs / 60 % 60` for code that divides by 3600 first, which the solver does not manage.
- **Why the first is a fault of Tenon:** a line about all elements is used only at the places the code names. For element `j` of the goal that must be `i = j - at`, and it was not tried, so the example broke a line that the checker had.
- **Options:** (a) always use such lines at that place too; (b) only when the claim has failed; (c) only explain it in the message. (b) and (c): with (a) every question grows. The extra question has half the usual budget, so a refusal of such a program takes some seconds longer (4.7 s for a fill loop that took 1.2 s). It is not asked in the search for repairs: the reviewer measured 18.8 s with it there. Simple loops now pass. For the agent's program half the budget is too little, and a proof that needs nearly all of it would not be stable, so there the message says how to write the line. The run that found this form was accepted at once.
- An extra fact that follows from a line can never make a false claim pass. The new part only chooses places.
- **For the second**, SPEC.md now says at `E-UNKNOWN` to divide in the contract as the code does.

## D110. Seven instructions for 32-byte registers (AVX2)

- **Why:** above 100 bytes the library's searches take 2.5 to 5.9 times as long as Rust's best functions, which use these registers. Ron allowed the work and its agent test on 2026-12-29.
- **What:** `vmovdqu`, `vpbroadcastb`, `vpcmpeqb`, `vpor`, `vpand`, `vpmovmskb`, `vzeroupper`. **Options:** (a) wide forms of the six of D75; (b) those and `vpor` and `vpand`; (c) all of AVX2 that compilers use. (b): joining two comparisons before the one mask is worth about 30 % on long searches (sketches in assembly, tested), and (c) is far more to trust than any routine we have needs.
- **Sketches** (one Intel CPU, ns): finding a byte in 1000 bytes, `memchr` 12, 32 bytes per pass 15, 64 per pass 11; in 16 KB, `memchr` 119, 242 and 159.
- **Registers. Options:** (a) `ymm` registers of their own; (b) `ymm3` is `xmm3` with an upper half, as on the CPU. (b): with (a) a write to one would change the other unseen.
- **Upper halves. Options:** (a) model what every old and new instruction does to them; (b) one rule: once a ymm register has been written, `ret`, `call` and the xmm instructions wait for `vzeroupper`. (b): on Intel CPUs since Skylake each of our xmm instructions is slowed down while an upper half is in use, and before that each change cost tens of cycles ([source](https://johnk.dev/articles/vex-transition-penalties.html)). So (a) would accept code that is right and slow, and the reason would be hidden. The rule is one bit in `src/flow.rs`, new code is `E-UPPER`.
- **The line is exact:** a `cpu avx2` that nothing in the block needs is refused too, because every caller would have to say it as well (found by the reviewer).
- `clobber` names only the `xmm` register, since after `vzeroupper` that half is all that a caller can still see.
- **The CPU. Options:** (a) test for it at run time; (b) a header line `cpu avx2`, which a caller needs too; (c) only a note in the report. (b): (a) is a hidden instruction or a runtime, and with (c) a block that crashes on an older CPU looks like any other. The report also lists `cpu-has-avx2` as assumed, and the C header can check it (D104).
- **Encoding:** always the three-byte VEX prefix, so that there is one form. The short one saves a byte in some.
- **For agents:** REFERENCE.md, which every agent reads first, does not change by a byte. All else is section 16 of SPEC.md (`tenon help avx2`), and one sentence in section 14.
- **Secrets:** all seven are on [Intel's list](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/resources/data-operand-independent-timing-instructions.html) of instructions whose time does not depend on their data (read on 2026-12-29).
- **Tests:** `tests/avx2.rs`: every register combination on this CPU, in three decoders, and programs to accept and to refuse. Planted mistakes are in `evidence/speed/sabotage.py`.

## D111. The agent test for 32-byte registers (the rules were written before its runs)

- **The rule** (D60): a speed feature stays only if tests show that everyday Tenon does not get harder for agents to write. Ron set 3.5 million tokens as the limit.
- **Everyday code. Options:** (a) the 64 runs of D76 again, 3.5 million tokens; (b) show that nothing differs. (b), because this time nothing that an agent sees in such a task differs: a comparison of runs would measure chance only. It passes if the prompts of all benchmark tasks are the same byte for byte, and if the old and the new version answer every program we have with the same report, right programs and wrong ones.
- **Code with vectors** is where an agent can meet the new chapter, so the tokens go there. Three tasks that need 16-byte instructions and must run on every x86-64 CPU, with the version before D110 and the one after it, twice each, with `claude-opus-5-6` and `claude-haiku-5-5`: 24 runs. **Passes if** no accepted run is wrong, the new version has at most one failed run more than the old, and no program in it uses AVX2 without being asked to.
- **Code with the new instructions:** three tasks, twice each, both models, only the new version: 12 runs. **Passes if** no accepted run is wrong and at least 9 of the 12 are right. If fewer are, the feature is too hard to use, and waits.
- The runs stop before 3.5 million tokens, and then what is missing is written here. A run is repeated only if the session broke it.
- **Result: passed** (tested, 2026-12-30; rows in `evidence/speed/avx2-agents.jsonl`).
  - Everyday code: the prompts of all 32 older tasks are the same byte for byte. Of all 234 programs we have, 230 (44 of them refused) got the same report from both versions; about half ran before the last fix, which touches only test runs with 32-byte loads and stores. Four differed. Three are the solutions with 32-byte registers, which the old version must refuse. The fourth is `ring_write_by_source.tn`, once, while the machine was overloaded: 12 later checks, 6 with each version, gave one and the same report. The likely cause is the 60 s backstop for a solver that hangs (D17), which can only turn a pass into "unknown".
  - Code with 16-byte instructions: 24 of 24 right, 12 with each version, 11 of 12 at the first attempt with the old and 10 of 12 with the new. Nobody used AVX2 unasked. Tokens, new against old: 1.01 with both models, but with haiku that is only known to lie between 0.68 and 1.51.
  - Code with 32-byte instructions: 12 of 12 right, all at the first attempt.
  - Cost: 1.70 of the 3.5 million tokens, plus a short question to three agents afterwards. Four haiku agents made one call besides the benchmark's commands, all after their program was accepted, by their own account.
  - **What it does not show:** the tasks have fixed lengths and no loops. A loop with 32-byte registers over any length, as in the library, is harder.

## D112. The library with 32-byte registers

- **`programs/bytes_avx2.tn`** has `copy_bytes_avx2`, `fill_bytes_avx2`, `find_byte_avx2` and `find_difference_avx2`: the contracts of D69 and D78, plus `cpu avx2`. All are L2 with both solvers.
- **Where. Options:** (a) use AVX2 in the old blocks; (b) new blocks in `bytes.tn`; (c) a file of its own. (c): with (a) every caller would need `cpu avx2`, and with (b) every report about `bytes.tn` would list `cpu-has-avx2` as assumed. The caller chooses the version, because Tenon does not look at the CPU by itself (D110).
- **How:** 128 bytes per pass, for shorter regions 32, below that the code of `bytes.tn`. The last bytes go through the same loop again, or are copied first.
- **How the proof shaped the code** (tested): the first version left the 128-byte loop into the 32-byte loop at four places, and two claims ran out of steps. Each way into a loop is proven separately, with all facts of the loop before it. Now nothing leads from one loop into the other, and a hit is found from the four masks. That is proven in about 50 s for each search, and copies in 2 s.
- **Margins:** proven with four other seeds of Z3, and with half of the step budget. The copy and the fill were tried with one other seed only.
- **Mistakes:** 14 planted ones are refused. Eight took 32 to 233 s, so only quick ones are in `tests/broken_library.rs`.
- **The limit for `rep`** is 1536 here, 1024 in `bytes.tn`. If the destination starts at a multiple of 32, the loop is faster up to about 3000 bytes. If not, `rep` is faster from about 1300 on. A block cannot see which it is (D70).
- **Result** (tested, one Intel CPU, three alignments, two Rust builds), time divided by that of the best Rust function. In brackets: the same for `bytes.tn` in the same session.

  | Routine | 32 bytes | 100 | 1000 | 16 KB |
  |---|---|---|---|---|
  | search, `memchr` | 0.47 to 0.53 (0.53 to 0.70) | 0.71 to 0.72 (0.73 to 0.77) | 0.67 to 0.75 (1.8 to 2.0) | 0.93 to 1.2 (3.3 to 3.6) |
  | compare, `==` | 0.90 (1.1 to 1.2) | 0.97 to 1.0 (1.2 to 1.3) | 0.97 to 1.3 (2.0 to 2.2) | 1.0 to 1.5 (3.0 to 3.3) |
  | copy | 0.90 (0.80) | 0.97 to 1.1 (1.0 to 1.2) | 1.0 to 1.4 (1.9 to 2.4) | 0.96 to 1.0 (same) |
  | fill | 0.82 to 0.90 (same) | 0.85 to 0.99 (0.78 to 1.0) | 1.1 to 1.8 (1.5 to 2.3) | 0.99 to 1.0 (same) |

  The higher numbers belong to regions that do not start at a multiple of 32.
- **Not done:** `find_crlf`, `insert_byte` and `reverse_bytes`. The first two could use the same instructions. Reversing needs one that Tenon lacks (`vpshufb`).

## D113. Try the failing inputs early when looking for repairs

- **Problem.** Removing `add rax, 64` at the end of `@hit` in `find_byte_avx2` gives the wrong offset. On one profiled run the verdict took 14.97 s and repairs another 1.72 s. No repair reached the solver. The time in the repair search went into screening edits.
- **Choice.** Start with the group of 32 inputs containing the failed test. Reject a candidate as soon as an execution in that group fails. Trying the failing input alone could reject an edit that the old search kept, since after five unfinished runs in a group the rest are skipped. Use the same order and cutoff as the full run. Keep the full screening and proof for survivors, the same candidate order and the same budgets.
- **Cost.** Candidates that survive can run up to 32 inputs twice during screening. Without a failed test, the extra pass is absent. This does not speed up the initial proof.
- **Tested.** The [timings and reproduction steps](evidence/speed/README.md#rejecting-a-wrong-avx2-search) cover one fault on one Ryzen. No claim about all the slow cases of D112.

## D114. Smaller questions for the bytes read by a vector

- **Problem.** D113 reduced the repair search. The slowest remaining claim in that example was about all bytes before the result. For each byte, the solver got the loop invariant at every candidate position, even when the load and comparison alone settled the claim.
- **Options.** Combine several positions into one question, or keep each position separate and try fewer facts. Groups of four helped, but larger groups could be slower than the original. The second option was faster on the example. [Measurements](evidence/speed/README.md#fewer-facts-for-vector-reads).
- **Choice.** Keep the check for positions outside the reads. For each read position of a non-safety claim with quantified facts, try a short proof from the facts without variables bound by `forall`. Proving a claim from fewer premises suffices. If that proof fails for any reason, ask the original question with the full budget. Safety claims still exclude memory contents. Neither solver nor its limits change.
- **Cost.** A byte that needs the full facts can now cost an extra short question. The regression `vector_lane_needs_a_quantified_fact` needs exactly one such retry. It also tests the missing fact and the safety restriction.
- **Tested.** Six checks, three pairs each, same reports after removing timing and query statistics. The example's median dropped from 16.88 to 6.57 seconds on one Ryzen. This does not measure every slow failure in D112.

## D115. Group four positions after a bit scan and try its range first

- **Why.** Even with D114, a search on a 128-byte step asked about each byte separately. Proving a bound on a 64-bit `bsf` result could also mean trying every bit position.
- **Choice.** For a numeric goal that mentions a bit scan, try the non-vector facts, including the existing range, before enumerating. Apply the usual safety filter first. For the short non-safety proofs of D114 that mention a bit scan, try up to four positions together. Include the loads at offsets read by the group and bit facts mentioning the loaded values. Keep the other non-vector ground facts.
- **Reasoning.** The group asks for the conjunction of all positions, including a partial last group. Selecting facts only removes premises. A missing dependency can make the short proof fail. Any answer other than proof falls back to the original individual checks. The question covering all other positions stays in place.
- **Tradeoff.** Failed shortcuts cost extra questions. Just trimming load facts did little on the missing-offset case. Groups of eight or sixteen made the solver work harder. Four with selected facts helped where grouping alone had been slower in D114.
- **Tested.** [Six paired checks](evidence/speed/README.md#four-positions-per-question-after-a-bit-scan) took 11–51% less median time on one Ryzen. The regression `grouped_vector_proofs_cover_every_lane` caught both skipping the first position of a group and treating all groups as proved.

## D116. Run failing AVX2 stores with longer buffers

- **Problem.** The usual length draws below 200 can expose a bad result while missing the first return to the head of a 128-byte loop with a prewritten tail. For two faulty stores the solver exhausted its budget on the invariant. A proposed jump change sent every short test through a different implementation and was expensive to disprove.
- **Choice.** After a failed run, try 257 bytes for the first mutable byte region with a named length in an AVX2 block. Rebuild all regions with deterministic data. Check the integer width, a 4 KiB total memory cap, pointers and every precondition. Feed a failure through the existing matching of claim and execution site. During repair screening, if there is a failed test, also try 2048 bytes after its original group, above the 1536-byte dispatch in the library.
- **Limits.** These are counterexample searches. A pass or an unfinished run proves nothing. Keep the seeded L1 inputs and the proof of surviving edits. An extra failure can change the diagnostics and which edits reach the solver. A candidate that survives the first group may cost an extra execution. No solver budget changes.
- **Tested.** `wide_store_respects_the_header` exercises shared lengths, the allocation cap, narrow integers and a precondition. `wide_store_counterexamples` rechecks both suggested repairs. The [paired runs](evidence/speed/README.md#longer-buffers-for-faulty-stores) cover two new faulty stores and five controls.

## D117. Exercise each AVX2 comparison separately

- **Problem.** In the D116 wrong-mask example, repeating one operand of `vpand` hides differences in bytes 96 through 127. The first 227 tests passed. Independent random buffers usually disagree much earlier. The checker rejected the block but reported L1 and spent most of its time on candidate repairs.
- **Choice.** For an AVX2 header with exactly two read-only byte regions and their shared length as the sole scalar input, append up to eight tests after the existing inputs. Start with equal zero buffers and change just the last byte of one of the first four 32-byte vectors. Length 128 exercises return and 256 can reach the next loop head. Discard unrepresentable lengths, inputs that violate preconditions and duplicates.
- **Reasoning.** Each new case is an ordinary model execution. Failures use the existing checks for the claim and execution site, and D113 can screen repairs on the failing group. No solver rule, limit or proof obligation changes. Passing tests cannot establish L2.
- **Cost.** Eligible blocks and candidate repairs may execute more tests. A new failure can lower a reported level, alter diagnostic order and prevent mutation checks. Different vector widths, multiple independent lengths and other input shapes are outside this change.
- **Tested.** `comparison_inputs_obey_the_header` checks test construction and filtering. `missing_avx2_comparison_operand` drops each operand in turn. See the [paired measurements](evidence/speed/README.md#isolating-avx2-comparison-errors).

## D118. Try a single match at each AVX2 search boundary

- **Problem.** Changing a 128-byte search step to 129 skipped a byte and left five unfinished runs before testing reached a counterexample. Loading the second vector twice instead of reading the third still passed 294 tests. Both errors took about six seconds to reject on one Ryzen.
- **Choice.** For an AVX2 block taking a read-only byte buffer, its length and one other byte, try a single 1 among zeros with 1 as the search byte. Test offsets 0, 32, 64 and 96 at lengths 128 and 256. Test offset 128 at lengths 129 and 257. Respect argument order, integer widths and every precondition. Skip duplicates. Insert these inputs after the small cases, ahead of the usual random draws, so the five-unfinished limit is less likely to hide the error.
- **Reasoning.** The short cases can expose a wrong return. The long ones can also expose an incorrect invariant on the next pass. Use the existing interpreter and matching of failures to claims. Only a proof can establish L2. The solver rules and budgets stay unchanged.
- **Cost.** Up to ten more executions per eligible block and repair. The extra inputs can shift groups of 32, affect which inputs reach a cutoff, change reported examples and prevent mutation checks on failing blocks. The probes cover one search value and a particular set of boundaries.
- **Tested.** `search_inputs_obey_the_header` checks construction, argument order and filtering. `avx2_search_boundary_faults` checks the failed returns and invariant examples. See the [paired measurements](evidence/speed/README.md#single-matches-at-avx2-search-boundaries).
- **Review correction.** With seed 5 and restrictive preconditions, the solver proposed extra inputs after the random draws and also added them to the small set. Using that enlarged count to insert the probes let five unfinished runs hide a failure. The first correction saved the original prefix length and moved duplicates from later in the list. `search_before_unfinished_draws` reproduces the failure at length 128.
- **Second review correction.** The cross-check and mutation score assume the small set is a prefix. With search cases present, move solver proposals immediately after the original small inputs, then place search cases ahead of random draws. Otherwise an unfinished search case could be treated as a mandatory small run and raise an internal error on a proven block. Test `search_probe_can_be_unfinished` covers that case.

## D119. Keep four positions per bit scan question

- **Tested.** The [D118 profile](evidence/speed/README.md#bit-scan-retries-on-avx2-searches) separates the cost of the prefix, the returned byte and the bound. All 72 four-position groups succeeded for each of two correct AVX2 searches and one missing offset. Each check retried the question about positions outside the loads once with all facts.
- **Choice.** Keep D115. Changing only the bit scan groups to eight increased query counts and elapsed time on all three cases. Between eight and sixteen groups per case needed individual checks. None of those individual checks required a full retry.
- **Limits.** These are measurements with Z3 on one CPU. They do not establish an optimal group size or a general result for other programs. The checker and its budgets are unchanged.

## D120. Keep both bit implications in grouped prefix proofs

- **Tested.** The [four-position timings](evidence/speed/README.md#timing-four-positions-after-a-bit-scan) cover both 128-byte paths on two correct searches and a missing offset. Inside the scanned mask, each group selected all 128 bit facts. Waiting for Z3 dominated there and after the mask. Before it, selecting facts took as long as or longer than waiting.
- **Choice.** Keep D115. Dropping the implications that say the selected bit is set helped the byte search in three pairs, hurt the missing offset in three and gave mixed comparison results. Query counts stayed fixed.
- **Limits.** These are Z3 timings on a shared Ryzen with two logical CPUs available to the checker. They do not isolate solver CPU time or establish that the discarded facts are needed for every proof.

## D121. Reuse bit fact variables within one prefix proof

- **Choice.** Keep D120's premises. Collect each ground vector bit fact's scalar variables once when grouping. Keep a list in ground order, including duplicates. Use each set only for membership. Discard the list after this prefix.
- **Reasoning.** Selected loads are scalar variables. Walking the same children as `mentions` and collecting every scalar variable answers the same membership question for each load. No set iteration determines premise order. The goal, load selection, individual retries and solver budgets stay unchanged.
- **Tested.** [Paired checks](evidence/speed/README.md#reusing-variables-in-grouped-prefix-proofs) matched all 216 grouped Z3 requests byte for byte. Selection including setup was cheaper on all nine prefixes, including the 32-byte paths. Wall times were mixed. Keep the local saving without assuming a general speedup or constant memory cost.

## D122. Merge only the checked Tenon head

- **Choice.** Require all seven existing GitHub Actions jobs directly on an
  up-to-date branch. Keep the force-push block and no bypass actors. The helper
  also requires literal success for each job. No extra runner or write-enabled
  workflow is needed. Keep GitHub auto-merge off.
- **Signatures.** D51, D93 and D108 still apply. The base trust checker alone
  determines whether the trusted fingerprint changed. Evidence alone needs no
  new trusted-code signatures. It still needs all seven jobs. Never infer a
  signature exception from a label, title or list of evidence paths.
- **Tested.** PR 23's seven job records matched the expected workflows. The CLI
  tests intercept GitHub requests, including the SHA-bound merge. The installed
  Codex policy evaluator accepts trailing options on a command prefix, so only
  an independently installed helper with a closed argument list is eligible.
- **Limits.** A local policy cannot be the server's branch protection. See
  [the operator guide](MERGING.md) for activation, assumptions and rollback.
- **Review correction.** A green head alone admitted checks from another PR
  or base. Require exactly one matching PR on each check and both workflow
  runs, including repository IDs, refs and SHAs. Also compare each workflow's
  event-derived run name with the intended PR number, main and base SHA.
  The trust job verifies its checked-out judge against that event SHA.
  Tests `test_same_green_head_wrong_pr_or_base` and
  `test_event_disagrees_with_current_association` cover both sources.
  GitHub returned empty association lists on closed PR 24. The helper rejects
  these records. A matching open PR after rollout remains to be tested.

## D123. The online judge is always `main`

- **Why:** `trust.yml` took the judge from the branch that the pull request aims at. Whoever may push could aim one at a planted branch whose scripts accept everything. By GitHub's documentation, aiming it at `main` afterwards starts no new run, and the green check stays on the commit. Found by the reviewer of D122. We replayed the job, and did not try it on GitHub. The merge helper of D122 refuses such a merge, an ordinary one does not.
- **Options:** (a) run only for pull requests to `main`; (b) run again when the aim changes (`edited`); (c) always judge with `main`, and fail for any other aim. (c): with (a) no `trust` would be reported, and the tests of the other branch would stay green after the change of aim. (b) repeats all checks for each new title or text, and has a moment in which the old results still count. The merge helper would also refuse the second set of checks.
- **After a change of aim** the check stays red, also when it is run again, since that repeats the old event. A new commit is needed, and then all seven checks run against `main`.
- **A step fails, not an `if` on the job:** GitHub counts a skipped job as passed.
- **Tested:** `tests/trust-job.py` plays the steps of the workflow as they stand for eleven events. The version of D122 gets three of them wrong, the one before five. Not tested: GitHub itself, until the first pull request after this one.
- **Not closed:** another workflow with a job of the same name. See GAPS.md.

## D124. A false claim is asked about once, and repairs are compared with a small budget

- **Why:** D121 left open where the time of a check goes, and whether D121 made whole checks faster. [Measured](evidence/speed/README.md#where-a-check-spends-its-time-d124) on four Intel cores:
  - D121 changes no whole check by an amount that shows: 0.95 to 1.04 of the time before, and the same program against itself gave 0.98 to 1.04. It stays, since it saves some of our own work.
  - About 85 % of the CPU time of the two AVX2 searches is the solver. Simplifying and printing questions takes 4 %.
  - A quarter to a third of the solver's time there is reading, and 85 to 88 % of that text was in the question before. For short copies, which ask many small questions, half of it is reading and starting afresh, about 1.7 ms for each question.
  - None of this is what an agent waits for longest. With `tenon serve`, 23 of 45 wrong or harmless edits of library blocks took less than 1 s and most others up to 5 s, but three took 31, 101 and 168 s: copies and a fill without the `inv` about what they wrote.
- **Cause:** a claim about all elements is split into pieces. When the solver had shown a piece false, the whole claim was asked in up to three more ways, some of which used up the whole budget. Then up to 12 repairs were tried, each with the same detours.
- **Choice, first part:** if the claim is false with all facts at the places that were neither written nor read, it is false, and those values are the example. That piece keeps the claim's variable, so facts are tried at the same places as for the whole claim, and the other ways could only fail or run out.
- **Not for a single byte:** a byte that fails still leads to the question about the whole claim. Facts about places such as `i + 8`, after `rep movsb`, are tried only where the claim has a variable. The first version let a false byte end the claim, and the reviewer found six right programs that it refused. Test: `a_byte_that_fails_does_not_settle_the_claim`.
- **Choice, second part:** the edits that might repair a block are compared with 3 instead of 20 million steps for each question. If none helps, the first one that this budget left open is tried again with the whole one, unless the block itself had a question that ran out of the whole budget. An edit is still reported only after the whole block was proved with the whole budget.
- **Tried for the second part:** the small budget alone lost 5 good repairs in 437 programs. Without it for all blocks that are not hard, one refusal still took 115 s. What decided: in all five cases the good repair was the only edit left open, and all others were shown wrong with the small budget. D57 had left such a limit out because it would lose repairs. The second try is what is new.
- **Why it is sound:** no new way to accept anything. Both parts only leave questions out, or give fewer steps. A proof found with the small budget is remembered as one for the whole budget, which is the same question with more steps; no other answer is carried over.
- **Not done:**
  - Terms that are used once written where they are used: a third to a half less text, and 20 to 25 % less time for the two AVX2 searches. No gain elsewhere, and 6.7 s is as far from 1 s as 8.9. It would change the text of every question, so the margins of all hard proofs.
  - Solver state kept between questions (`push`, `pop`): answers would depend on the questions before, and remembered answers (D81) rely on that not being so.
  - One solver process for many questions of `tenon serve`: first checks of the AVX2 copy and fill 1.8 s instead of 3.9. It needs a trusted check of each question's text (D81). Tried in D125.
- **Result** (tested, one run each): 170 to 33 s, 32 to 2 s, 90 to 53 s for the three above, without a server, and 122 to 66 s for a search with a wrong jump. Right programs ask the same questions as before and take the same time.
- **Same answers** (tested): on 91 blocks as they are and 293 edits of them, no verdict, message or repair differs from before. In 7 the example is another one. `insert_byte` and `reverse_bytes` are proved with four other solver seeds. Tests: `false_elsewhere_settles_the_claim`, `a_small_budget_shares_only_proofs`, `an_easy_block_gets_a_costly_repair`.
- **What is lost:** a repair that needs more than the small budget, in a hard block or beside another edit left open. None was seen.

## D125. Each question to `tenon serve` keeps a solver process of its own

- **Question:** D124 named one process for many questions as the next step towards 1 s per edit. A process costs 8 ms, a fresh start inside one 1.7 ms.
- **Tried (a):** a process goes on to the next question only if the text has exactly the form that `solve::smt` writes, one command a line, and the answer was clear. The patch is [here](evidence/speed/one-process.patch), about 60 lines.
- **Tried (b):** a process for each question as now, but the next one started ahead of time. No gain, and an unchanged block took up to 0.4 s longer.
- **Measured** ([figures](evidence/speed/README.md#one-solver-process-for-many-questions-d125)): with (a), 169 instead of 162 of 220 edits took less than 1 s. In ordinary programs it was 149 instead of 146 of 180, and the median edit took 6 % less time. The routines that copy and fill gain most, up to half, but they are finished.
- **Would it have been sound?** Nothing spoke against it. 307 questions gave the same answer, values and number of steps in a new process and, three times, after others in a shared one. That is tested, not proven.
- **Choice:** neither. (a) puts a filter for text written by others into trusted code, at the place where the reviewer once planted a false proof (D81). Soundness comes first, and 3 more edits in 180 are not worth that.
- **When to look again:** if everyday blocks ask hundreds of short questions. The rest of the time is the solver at work on hard questions, so fewer or easier questions are what is left.

## D126. The search for repairs stays as it is, and the work on 1 s per edit ends here

- **Question:** what do the ordinary edits have in common that take over 1 s with `tenon serve`, and can they ask less?
- **Measured** ([figures](evidence/speed/README.md#where-slow-ordinary-edits-spend-their-time-d126)): 34 of 180 edits took over 1 s in this run. For 21 of them the verdict was there within 1 s; the rest went into looking for repairs, and running tests again for them. The other 13 wait for the verdict itself: many questions about `hex_decode`, or one question of 1 to 3 s.
- **Tried (a):** a trial repair's claims shared by four parts, where the first false one ends it, and test runs that stop at the first failure. All reports stayed the same. 147 instead of 146 edits took less than 1 s, which is noise. The patch is [here](evidence/speed/repairs-shared.patch).
- **Tried (b):** as (a), with 6 instead of 12 repairs tried and 1 instead of 3 million steps for each question. 152 edits, but 3 of the 64 refusals that name a repair lost it.
- **The most there is to gain:** without any search for repairs it would be 165 of 180.
- **Choice:** neither. (a) is new trusted code for no visible gain. (b) takes help away from agents, and their success comes before speed. Leaving repairs out unless asked would do the same.
- **What this means:** 81 % of ordinary edits are answered in 1 s, and the usual one in 0.2 s. The rest needs a faster solver or other questions for single hard claims, each a project of its own. Look again when a real program shows an edit that agents wait for often.
- **Next, recommended:** a first real component of many blocks, such as an HTTP/1.1 request parser, built from `find_crlf`, `parse_u64` and an allocator, called from C and measured against Rust's `httparse`. Everything so far is single routines. This would test calls, contracts between blocks and edits in a larger file, and show which gaps matter. It needs no new instruction that we know of.

## D127. The elements of a short region are shown to be fixed one at a time

- **Question:** a parser called from C returns several places through a region such as `o: &mut [u64; 5]`: the end of the name, then of the blanks after it, then of the value. Each is defined by the one before. The check that a contract allows only one result asked about `r` first and then about all elements at once, and ran out of budget. With the same results in registers it passed, because results in registers are taken in turn and each helps with the next.
- **Options:** (a) return them in registers and store them in a second block, which has the whole contract again and the same problem; (b) one call for each result, so more calls and more contracts; (c) take the elements of a region of fixed, short length in turn, like registers.
- **Choice:** (c), for regions of at most 16 elements. Elements that are fixed without it come before the `out`, because `r` often depends on them. The others are asked about once more after it, as `v[0] == x[r]` in `parse_u64` needs.
- **Why it is sound:** the questions for elements 0 to `n - 1` together say the same as the one for all `i < n`. Only what was proved is used for the next. `loose` counts for each element as before.
- **Result** (tested): `three_ends`, with three results that build on each other, is proven in 2 s; before, it was refused after the budget ran out. The first two blocks of an HTTP parser, with five results each, pass too. The 24 blocks in this repository that write to a short region give the same reports in about the same time. Tests: `elements_that_build_on_each_other_are_fixed`, `each_element_of_a_short_region_must_be_fixed`, and six planted bugs, all caught.
- **Not covered:** regions of variable length whose elements build on each other, such as a list of all headers. That needs induction.
- **Added after the review**, which compared about 5,700 random contracts with the old checker and with a check of its own: no weak contract counts as strong, and 371 that were left open are now decided. Two costs. Hard contracts take longer to refuse: `d[i] * d[i] == old d[i]` on 16 `u32` 19 s instead of 5, `ring_read` 45 instead of 34. Eight weak contracts are now refused without an example (GAPS).

## D128. An HTTP/1.1 request parser, one line for each call

- **Question:** a first component of many blocks: the request line and the headers of HTTP/1.1, for callers in C, with a contract that also covers malformed and hostile input.
- **Prior art:** `httparse` and `picohttpparser` fill an array of headers in one call. `verilith-http`, a parser in Rust proven with Verus, does the same, and its specification is a recursive function.
- **Shape, options:** (a) one call that fills the array: its contract speaks of a list where each entry starts at the end of the one before, and the check that it allows only one result would need induction (GAPS); (b) a state machine as a `seq` over all bytes: exact, but far from how fast code works, and it does not say where a name ends; (c) one call for each line, which returns the places in it.
- **Choice:** (c). `http_empty_lines`, `http_request_line` and `http_header_line` in `programs/http.tn`, built from six smaller blocks. The caller makes the loop, so the number of headers and the size of the head are its own limits.
- **Every input has one answer:** 0 for a complete line, 1 if more bytes are needed, 2 for a wrong byte, and 3 after the last header. The last element of `o` is where the next line starts, or where reading stopped: the wrong byte, or `n`. A place that was not reached holds where the line stopped before it. So 1 is never the answer for a line that no further byte can mend. A CR alone where the request line should start gives 1, because it may begin an empty line; so a caller tries again from `http_empty_lines` on.
- **Strict, where RFC 9112 leaves a choice**, since parsers that disagree about a request let attackers hide a second one in it: lines end in CR LF, exactly one space between the parts of the request line, no blank before the colon, no line that starts with a blank. Any `HTTP/1.x` is accepted; the number is returned. `Content-Length` and `Transfer-Encoding` are left to the caller, and so is the rule of one `Host`.
- **Result** ([figures](evidence/http/README.md)): all nine blocks proven with both solvers. Compared with `httparse` 1.10.1 on 3 million damaged requests, answers and places are the same except for three kinds that differ on purpose. Speed 0.95 to 1.10 of its time, although it uses 32-byte registers and this code 8 bytes at a time in ordinary registers.
- **Gaps:** listed with the figures, with those first that really got in the way.
- **Tests:** `c_calls_the_parser`, `mistakes_are_refused` in `tests/http.rs`.

## D129. When the system has no process to give, the runner waits up to 5 s

- **Question:** `tenon run` and the tests run a block in a process of its own. Once, on an online test machine, the system refused to start one, and the check ended with "fork failed" (PR 32). The message did not name the reason. It could not be repeated: no such call failed here in 14 tests at once, and no process was left behind.
- **Options:** (a) leave it and run the job again by hand; (b) run fewer checks at once, which costs time on every run, for a cause that is only a guess; (c) ask again for a short time when the system says it is short of processes or memory, and name the reason if it stays so.
- **Choice:** (c), 50 times, 0.1 s apart, only for `EAGAIN` and `ENOMEM`. No answer about a block changes: without a process there is still no result.
- **Tests:** `tests/native.rs`; two planted bugs.

## D130. A `def` may have parameters

- **Question:** contracts repeat long conditions. In the HTTP parser the characters allowed in a name stood six times in three contracts, and another condition seven times in one (D128). `def` could not help: it had no parameters, and cannot read results.
- **Prior art:** Dafny has `predicate`, Verus `spec fn`, Rust closures and `macro_rules!`; all are used as `name(argument)`.
- **Options:** (a) parameters for `def`, used as `blank(b[r])`; (b) predicates for a whole file, shared by blocks, so that a block could no longer be read by itself and its header would change with a text elsewhere; (c) named sets of bytes only, which is shorter for one use and useless for the others.
- **Choice:** (a). It stays in the block, and the only new thing to learn is what most languages do anyway. **Assumed, not measured:** that agents write shorter and better contracts with it. No test with fresh agents was made, since nothing that was right before changes and the form is the usual one.
- **Meaning:** the text with the arguments put in, in brackets. The parser writes it out, and everything that judges a line reads only that, so the solver's reading and the test runner's reading did not need a second meaning. Because there is no `forall` in a `def`, no variable can be caught.
- **`&mut` regions:** a plain `def` reads memory as on entry. With parameters that would be a trap: `f(1)` could mean the entry value beside `f(d[1])`, which means now. So a `def` with parameters may not read one; its arguments may.
- **Strict:** every parameter must be used, its name must be new, and a line may have at most 4000 pieces with every `def` written out. Twelve names that each use the one before twice would otherwise fill the memory. This limit now holds for `def` without parameters too, where nothing stopped it.
- **Found on the way:** the check of names and types looked at each side of `+`, `-`, `*` and comparisons twice, so a sum with n signs took 2^n steps, and one with 40 never ended. It looks once now. No program here has more than a few signs in one sum.
- **Result:** all nine contracts of the HTTP parser are proven in the shorter form too, in the same time.
- **Tests:** `tests/names.rs`, `long_sums_are_read_at_once`, uses in `both_readings_agree` and in the checks for C callers, and planted bugs.

## D131. The body of a request: its length and its chunks

- **Question:** after the head (D128), a server must know where the body ends. If two servers disagree about that, an attacker can hide a second request in the first.
- **Options:** (a) one block that reads all headers and decides, whose contract would need the list of all headers (GAPS); (b) blocks for each fact, and the decision in the caller; (c) only the chunks, and nothing about headers.
- **Choice:** (b). `http_name_is` compares a header's name without regard to case, `http_length` reads a plain decimal number and refuses everything else, `http_chunk_line` finds the parts of the line before a chunk, `http_chunk_size` reads its number, `http_chunk_end` checks the CR LF after a chunk. Trailers are header lines. The decision itself is an example in C, `framing` in `tests/http.c`: tested, **not proven**.
- **Strict:** a chunk line needs a digit, has at most 16, and blanks only before an extension, as RFC 9112 has it. `httparse` 1.10.1 takes a line with no digit as size 0, and control characters in an extension. `http_length` refuses a sign, a list such as `1, 1`, and numbers from 2^64 - 1 on.
- **Why the size has a call of its own:** with it in `http_chunk_line`, the check that the contract allows only one result ran out of budget with two of five solver seeds. The places and the number separately are proven in 6 s and 1 s with all five. All other blocks for lines return only places too.
- **The older blocks** use names with parameters now (D130). Their contracts say the same; another agent approved the new headers. `http_request_line` has `named(o[0])` where one condition stood seven times.
- **Result** ([figures](evidence/http/README.md)): proven with both solvers. On a million random chunk lines, no difference from `httparse` that is not on purpose. A chunk line takes 1.0 to 2.3 times as long as with `httparse`, a few nanoseconds for each chunk: it is read twice, and the calls count for such short lines.
- **Tests:** `tests/http.c`, `mistakes_in_the_body_are_refused`.

## D132. The elements of a region of any length may build on those before them

- **Question:** `d[0] == a` and `d[i] == d[i - 1] ^ b[i]` allow one result only, but the check asked about each element without knowing anything about the others, and refused. The same for a decoder that copies from further back, and for a list where each entry says where the next one starts. D127 mended this for up to 16 elements.
- **Options:** (a) leave it, and have authors write a `seq`, which cannot say "the element `b[i]` places back"; (b) a line in the header that names the order of the elements, so more language; (c) induction: show that two results that agree on all elements before `t` agree on `t`, for any `t`.
- **Choice:** (c), only when the question without it fails, and after the search for two results. What it shows also helps with the results that depend on the region, such as the length of a list.
- **Why it is sound:** it is complete induction over the element number. The assumption covers only elements before `t`, and elements that `loose` frees in both results are left out of it. Which places the solver looks at can miss a proof, never invent one.
- **Result** (tested): on 900 random contracts, 48 that were refused are now accepted, no other verdict changed, and the checks took 0.3 to 1.1 s longer for each 300. A search through all results with up to 4 elements found no second result for any contract that is accepted, there and in 100 more. Tests: `a_list_of_any_length_must_be_fixed`, and five planted bugs, all caught.
- **Not covered:** elements that build on those after them. And the table of all headers of an HTTP request, for which this was first meant: with every rule about each line, the question is too hard for the solver (no answer in 100 s).

## D133. A claim about every place is also proven in cases, place by place

- **Question:** "no header line before `p` begins with `content-length:`" reads 17 bytes around every place. After one more line was read, the loop's claim follows from the old claim, the line that was read, and the bytes between. The solver had all facts, but ran out of its budget while it looked for these three cases itself.
- **Options:** (a) state the claim in other words: tried in six ways, with other ranges, one name for each line and smaller blocks, always out of budget; (b) a larger budget, which slows every wrong program; (c) ask in cases: once for each place that the facts name, and once for all others.
- **Choice:** (c), only when the budget ran out before, and for at most 6 places. For "all others" the facts are used only at the claim's own place.
- **Why it is sound:** the cases cover every place, whichever places are chosen, and all of them must be proven. Facts that may not support a safety claim are left out as before.
- **Also:** the search for `loose` lines that free nothing uses the induction of D132 too. The review of D132 found that it did not.
- **Result** (tested): `next_length` is proven in 13 s; before, it was refused. On 173 blocks, half of them with a change, no other verdict changed, and all checks together took 286 s instead of 285. Tests: `a_claim_that_reads_far_around_each_place_is_proven`, `no_place_is_left_out`, `a_loose_line_for_a_list_that_is_fixed_must_go`, and four planted bugs, all caught.

## D134. How long the body of a request is, said about bytes instead of a list of headers

- **Question:** D131 left the decision to the caller, because "no second `Content-Length`" seemed to need the list of all headers, which no contract could describe well.
- **Options:** (a) one block that fills a table of all headers: after D132 its contract is possible, but too much for the solver; (b) one block that finds all three headers and refuses doubles: the check for one result gave no answer in 2 minutes; (c) speak of bytes: in a head that was read, a line starts at the first byte and after each CR LF, so "the next line from `i` on that begins with one of the three names" needs no list.
- **Choice:** (c). `http_next_line` finds the next line, `http_name_kind` says which of the three names it begins with, `http_next_name` passes over all other lines, and `http_body_rule` holds the rule of RFC 9112, sections 3.2 and 6. The caller counts what `http_next_name` returns. All refusals of D131 stay.
- **Left to the caller:** the loop that counts, and reading the two values. The example is tested, not proven. That the lines of `http_header_line` are the same lines follows from its contract, which allows CR only right before the LF at the end; this is an argument on paper, not a proof.
- **In the contracts** a letter is compared as `b[p] | 32 == 104`, not through `if`: the check that the contract allows one result was three to four times faster.
- **Result:** proven with five solver seeds, `http_next_name` in 22 s with the change of D133. [Figures](evidence/http/README.md): it costs 30 to 90 ns for each request, more than a loop over headers that were already found, since it reads the bytes again.
- **Tests:** `frames` in `tests/http.c`, `mistakes_in_the_kind_of_body_are_refused`.

## D135. A solver's time is counted by its own work, not by the clock

- **Question:** a question to Bitwuzla had 30 s by the clock (D49), one to Z3 60 s. On a busy machine a question that takes 6 s alone took longer, so `build` refused a correct program. Identical inputs must give identical results.
- **Options:** (a) a step budget for Bitwuzla: 0.11.1 has none for this kind of question, only for its local search; building the solver into the checker, to count for it, is much more trusted code; (b) longer limits by the clock, which only moves the problem; (c) limit the processor time that the solver process itself used.
- **Choice:** (c), 120 s for either solver. The slowest question so far takes 10 s, so other work on the machine and a much slower processor both fit. Z3 keeps its step budget, which is what normally ends a question. A solver that gets no processor time at all for 60 s hangs and is given up. `tenon run` stops an endless run after 2 s of processor time, too.
- **Not solved:** processor time is not a count of steps. A question near 120 s could still be answered on one machine and not on another. None is near it today. Lack of memory can still end a solver.
- **Cost:** a question that Bitwuzla cannot answer now holds a build up for 120 s instead of 30.
- **The first reason is named.** After a question without an answer the checker tries others, which may run out of steps, and then said "the step budget ran out". It now names the first missing answer, and tells "gave no answer" from "the solvers do not agree".
- **Stricter:** if an answer is missing while the checker looks whether a `loose` line is needed, the contract is `unknown`. Before, the line passed as needed.
- **Still never a pass:** only the answer that Z3 gave counts as agreement, if it is all that Bitwuzla printed and Bitwuzla ended without a failure. The first version stopped reading too early in two odd cases, found in the review.
- **Result** (tested, 4 processors with 28 other busy programs): `http_chunk_line` was refused after 313 s, and is now proven in 108 s; alone it takes 16 s. Tests: `a_solver_that_has_to_wait_is_not_given_up`, `both_solvers_must_agree`, and ten planted bugs, all caught.

## D136. A wide number has at most 64 elements

- **Question:** the length of a wide number is that of its operands together after `*`, so a chain of `def`s that each square the one before doubles it every time. Six lines on four elements took 45 s to check, seven over a minute.
- **Options:** (a) count the solver's or the checker's work and stop, which says nothing about the cause; (b) fewer pieces for a line, which would also hit long sums that cost nothing; (c) a largest length.
- **Choice:** (c), 64 elements: the product of two of the widest numbers that can be read, 32 elements each. It is found when names and types are checked, so the refusal takes no time and names the length. This stops the growth, not every slow question: the chain from the question takes 1.7 s when cut at that length, but a comparison with one product of two 32-element numbers still had no answer after 100 s. That was so before, and stands in GAPS.md.
- **Given up:** a product of three factors that together have more than 64 elements. No program here comes near it.
- **Tests:** `a_wide_number_has_a_largest_length`, four planted bugs.

## D137. Two results of a weak contract are looked for at every place of a short region

- **Question:** `forall i in 0..14: d[i] == d[i + 1]` on 16 bytes allows many results, but the report said "could not prove, nor find two". The search tried a `forall` at places 0 to 4 only, so what it found broke the rule further on, and was thrown away.
- **Options:** (a) all places up to the longest region of fixed length, at most 16 elements; (b) all places of any region, which grows the question without need: regions with a length of their own have at most 3 elements in this search; (c) a second search only when the first fails, so more code for a case that takes 0.2 s.
- **Choice:** (a). Both results are still confirmed by running the contract on them, so a wrong example cannot come out of it.
- **Given up:** a contract with three `forall`s in one line on 16 elements had an example before and now has none, probably because so many places pass the limit of facts for each line. At 8 and 12 elements it still has one. The verdict is "unknown", never a pass.
- **Tests:** `two_results_are_shown_for_any_short_region`, one planted bug.
- **Also:** `reverse_bytes` ended with "unknown" when several libraries were built at once. That was the limit by the clock too (D135): beside 28 busy programs the version before D135 refuses it, and the present one proves it. And the test that counts questions about repairs runs on one processor now, so its numbers are the same on every machine.

## D138. A claim about all elements of a sequence is proven by induction

- **Question:** a `seq` can describe the state of a reader after each byte, which says exactly what a valid text is. But the checker followed it over at most 8 bytes, so a block that calls `http_value_end`, "all bytes from `i` to `e` are text", could not conclude that the state stays the same up to `e`. Such a reader had to take 4 bytes at a time itself and was up to 2.8 times as slow.
- **Options:** (a) a line in the code that states a fact in the middle of a block, which is more language, and each use would still need the induction; (b) more than 8 steps, which still has an end; (c) induction for a `forall` about a sequence: show it at `t` from all places before `t`, for any `t`.
- **Choice:** (c), only after everything else failed, with half the usual step budget, and not in the search for repairs. The author says what holds all along the way in an `inv` or `give`. Three things keep the questions small, and only the first two together made a reader with four sequences provable: the last place of the range is asked about by its name and all others apart from it; each part of a claim `a && b` is a question of its own; and first only the place itself and the one before it are looked at.
- **Why it is sound:** it is complete induction over the place, as in D132. At the first place there are no places before, so nothing is taken for granted there.
- **Result** (tested): a reader of all header lines of an HTTP request that calls the fast blocks is proven in 6 s, and in 23 s when it also finds the places of three names on the way, with five Z3 seeds. Before, both ended with "unknown". It takes 0.8 to 1.0 times as long as line by line. On 30 checks of older blocks with a sequence, all but one verdict is the same, 127 s against 113: one path of a wrong `http_length` is now proven where the budget ran out before, rightly, and the block is still refused. Test: `a_state_is_followed_over_a_stretch`, with claims whose steps are right and whose start is wrong, and six planted bugs, all caught.

## D139. All headers of an HTTP request in one call

- **Question:** the rule for the end of a body was proven in parts, but a loop and four calls in C put them together, tested only, and nobody looked at the value of `Host`. In two servers that disagree there, a second request can hide in the first.
- **Options:** (a) places of the three lines from one block and three more blocks for their values, so the caller still joins them; and a `need` cannot speak of a sequence, so the blocks for the values could not say that they begin inside a value; (b) one block that judges the values while it reads the lines, with a contract that follows the text byte by byte; (c) the request line in the same block too.
- **Choice:** (b). `http_headers` gives the kind of body, its length and why a request is refused. Its contract is ten sequences: where in a line a byte is, where the line started, which of the three names it has, and for each name the state of its value and what is known so far. Long stretches go to `http_token_end` and `http_value_end`, which D138 made provable. Only the bytes of the three values are read one by one, each by a small block of its own, so that the large block has few paths.
- **Not (c), for now:** it would only save the caller the order of three calls, and this block is already the slowest to check.
- **Removed, with the approval of another agent:** `http_next_name`, `http_next_line`, `http_name_kind` and `http_body_rule`, whose work it does.
- **Result:** proven with two solvers and five Z3 seeds. Tested: a million heads give the same as a plain reader. 0.9 to 1.3 times the time of `httparse` with a loop that does less. Checking takes 73 to 96 s.

## D140. The comparison of runs with the walk also covers registers that get a pointer

- **Why:** `tests/walk.rs` compares what real runs do with what the checker believes. D139 allowed one more thing there: a run may hold a pointer where the walk holds a number of its own that nothing else in that state mentions. For `http_headers` that is right, because its loop calls blocks that ruin `r8`. The reviewer then showed that the test had become too lenient: a register that nobody has touched also holds such a number, so a walk that overlooks `mov rbx, rdi` passed. An older gap came to light too: `mov ebx, 5` overlooked was never noticed, because the test did not say what `rbx` held at entry.
- **No program was accepted wrongly.** The checker had none of these mistakes, and its own run of each block refuses such a program too (tested by the reviewer).
- **Choice** (the reviewer's proposal): the number may not be one that a register held at entry, nor one that is on the stack, and the registers at entry have the values that the run starts with.
- **Tests:** `runs_that_move_pointers_stay_within_the_walk`, because few real programs do this. Seven planted bugs in `evidence/gaps/sabotage.py`, all noticed.

## D141. Induction comes first for a state that is followed over a stretch

- **Why:** `http_headers` took 73 to 96 s to check and up to 2 minutes when it was wrong. Unlike the ordinary edits of D125 and D126, most of that was lost in attempts that cannot work: 9 of its 610 claims took 73 % of the solver's time. They speak of every element of a sequence over a stretch of any length. Only induction (D138) proves them, and it was tried after all other ways had used up their budgets.
- **Options:** (a) induction first for claims of this kind; (b) first one question with one step of the sequence, which is enough for some of them, then induction; (c) share the claims out over the parts in another way, since three of the nine fell to one part. (b) took 48 s, (a) 42 s, both on the block of D139. (c) gave nothing more on four cores.
- **Choice:** (a). In each step of the induction the question that only follows the sequences of the claim now comes before the one with all of them. That took another 10 s away.
- **Wrong programs:** a repair is compared on the path that failed first, and then on the others. Before, each of up to 12 edits was proven on all paths before that one. While repairs are compared, a claim of this kind that induction does not prove gets one more question, not the whole row of them.
- **Why it is sound:** no new way to accept anything. The same questions are asked in another order, or left out. A repair is still reported only after the whole block was proved with it.
- **What it could cost:** a repair of a block with such a claim, if only the ways left out prove it. Those blocks got no repairs before either when they needed induction, since that was not tried for repairs.
- **Result** (tested, four cores, five Z3 seeds): `http_headers` as it is takes 31 to 39 s, before 73 to 96 s. Three wrong edits of it in smaller blocks took 103, 121 and 85 s after the first change and 58, 49 and 36 s with the second. 340 other blocks and edits of them, 71 with repairs, give the same report as before, in 994 s instead of 1010 s.
- **What is left:** no question stands out any more. The rest is about 600 claims on as many paths, so fewer paths are the next thing.

## D142. Four small decisions of `http_headers` are blocks of their own

- **Why:** after D141 the time to check `http_headers` was spread over 610 claims. Each decision near the end of a path doubles the paths after it, and each path proves the whole contract or the whole `inv` again.
- **Options:** (a) `cmov` instead of jumps, which also gives one path; (b) blocks of their own. (b): each has a contract of one line that an agent can read and edit alone, and it is checked in less than a second.
- **Choice:** `http_host_end`, `http_size_end` and `http_coded_end` say what is known of a header after its value has ended, `http_body_kind` how long the body is. The contract of `http_headers` stays as it was. Another agent challenged the four contracts with 112,607 cases and found nothing.
- **Result** (tested, four cores): 395 claims. 22 to 29 s with five Z3 seeds instead of 31 to 39. It runs as fast as before or slightly faster. Five wrong edits take 7 to 58 s to be refused, and a mistake in one of the four decisions, which took minutes before, less than a second.

## D143. A step of a sequence may use all its earlier elements

- **Question:** the first cipher, ChaCha20 (RFC 8439), works on a state of 16 words. Each new word depends on four words of the round before. A step could use only the element just before it, so a contract could not say this without repeating the code of ten rounds.
- **Options:** (a) sequences of several numbers at once, `seq (a, b, c, d)`, which is new syntax in definitions, uses and errors; (b) a sequence of wide numbers with parts cut out, which has no operators for the parts and gives large questions; (c) `s[E]` in a step for any `E <= k`, with the state laid out in one row, `x[16 * round + word]`.
- **Choice:** (c). No new syntax, one rule fewer to know, and it also says recurrences such as `f[k] + f[k - 1]`. `E <= k` is an obligation of the definition like any index, so a step that uses the element itself or a later one is `C-UNDEF`.
- **Why it is sound:** each element is defined by elements with a smaller index, so there is exactly one such sequence. As before, the step must have a value whatever numbers those elements are, so no induction is needed to see that.
- **In runs** only the elements that a claim needs are worked out. Computing all from the first on took 40 s for a cipher with a block number, now 5 s.
- **Price:** the row needs index arithmetic. Whether agents find that easy is assumed, not measured.
- **Tests:** `a_step_may_use_its_own_earlier_elements`, and `both_readings_agree` as for all contracts.

## D144. Steps of a sequence are followed back to known elements, and only those

- **Question:** one double round of ChaCha20 leads from each of 16 words back through eight half rounds, up to 100 elements. Z3 had no answer in minutes, because each step also held the cases that do not apply, and because the contract computes with 64 bits and masks where the code has 32.
- **Options:** (a) more budget, which helped little; (b) lines in the code after each quarter round, which makes the author do the checker's work; (c) smaller questions.
- **Choice:** (c), as a first try for claims about sequences. From the goal's elements the steps are followed back up to 8 times, until the facts speak of the elements. Comparisons that the facts settle are settled first, one that they leave open makes two questions, and each element is then written out. `narrow` turns masked arithmetic into the 32-bit arithmetic that it is, and an index has one form, a sum of multiples plus a constant, so that `8 * (n - (r - 1))` and `8 * (n - r) + 8` are the same place. A `forall` over at most 64 elements is asked for each one.
- **Then** a claim about all elements is tried with sequences as numbers of which nothing is known, which is enough for a caller that passes on what a callee says.
- **A question over 2 MB** is not asked and counts as a budget that ran out. The largest one in the library has 377 KB. Reading 8 MB took Z3 minutes, which the budget does not limit.
- **Why it is sound:** every term is replaced only by one that the facts make equal, and the solver has said so for each place and each comparison. Leaving facts out can only lose a proof. The new rewrites of numbers are proven one by one in `tests/rules.rs`, 5 widths, and a fact that is not used can never make anything true.
- **Result** (tested, one machine with four cores): the complete cipher for messages of any length is proven in 8 to 11 s, before not in 4 minutes. Wrong code is refused in about 2 s with an example, a wrong line of the contract in 5 to 50 s. The programs in this repository get the same verdicts. 250 checks of them, half with one edit, took 629 s, before 643. Some wrong edits take longer: `http_chunk_size` with `add rdx, 3` for `add rdx, 1` 25 s, before 8 (found by the reviewer).
- **Found by the reviewer:** if the steps end at a known element, a claim about a stretch still needs induction, so that is tried next. The first version refused such a right program. Test: `a_known_element_does_not_end_the_search`.
- **Found on the way:** the cipher was proven, but a loop of plain quarter rounds, `tests/programs/quarter_rounds.tn`, was not, because it counts down and its places had two spellings. Planted bugs that no test noticed led to it.
- **Tests:** `steps_back_miss_no_case`, whose mistakes lie where no test run gets to, `every_narrow_form_is_proven`, `every_index_of_an_element_is_proven`, and 36 planted bugs, all caught.

## D145. A run shows every line that a mistake makes false

- **Why:** one wrong rotation in a cipher makes several `inv` lines and the result false. A run stopped at the first, and the solver then searched for the others, for up to 5 minutes.
- **Options:** (a) report only the first, which hides how far a mistake reaches, and the wrong `give` line is what says that the code is wrong and not the `inv`; (b) look at all lines of the loop at the place where one is false, and run once more without stopping there to see the results.
- **Choice:** (b). A line that a run shows false needs no solver.
- **What changes:** reports of wrong programs can have more entries: other `inv` lines and the `give` line. An access outside a region later in the same run is not added: it follows from the false line, and safety errors come first in a report. No program changes from refused to accepted or back. In the comparison with the version before, that is the only difference.
- **Test:** `a_run_shows_every_false_line`.

## D146. ChaCha20 is the first cipher, with a contract that states the standard's rounds

- **Why ChaCha20:** it needs only additions, XOR and rotations, so it can run in constant time without tables, it is widely used, and RFC 8439 gives examples to test against.
- **Options for the contract:** (a) `give` lines that follow the code's registers, which would repeat the code; (b) one large `def` for a double round, which has too many pieces; (c) a sequence with one element for each word after each half quarter-round, as the standard describes the state.
- **Choice:** (c). `x` is the state, 16 words at a time, and `key_word` the key stream. The definition mentions no register and no order of work, so a faster version with vectors could keep it word for word.
- **In place and with the caller's scratch space:** one pointer for the message is what most callers use, and a block has no arrays on the stack.
- **Three blocks:** one block of key stream, XOR of up to 64 bytes, and the loop. Each is checked alone in 1 to 10 s.
- **Secrets:** key, message and key stream are `secret`, and `wipe` leaves nothing on the stack. The result counts as secret for a caller in Tenon too. A `reveal` line would need another agent's approval and nobody needs it yet.
- **Result:** proven with two solvers and five Z3 seeds. Tested against the standard's examples and the Rust crate `chacha20`. 0.93 to 1.01 times the time of that crate up to 64 bytes, 1.04 to 1.11 times that of its plain version at any length, and 2.8 to 3.2 times that of its AVX2 version from 256 bytes on.
- **Not chosen:** vector additions, shifts and shuffles now. They are a speed feature, so they need a test with fresh agents first.

## D147. Contracts can state remainders of long numbers

- **Question:** Poly1305 (RFC 8439) multiplies and adds by 2^130 - 5, once for every 16 bytes. Contracts had products of long numbers (D98), but no remainder of them, no constant from 2^64 on, and sequences of 64-bit numbers only.
- **Options:** (a) describe the code's own way of folding, step by step, with 64-bit pieces; that contract would repeat the code, and a wrong idea would be in both; (b) name operations such as `mul_mod_1305`, one for each prime, whose meaning is hidden in the checker; (c) let the operators that exist work on long numbers: `% P`, `&`, constants, sequences.
- **Choice:** (c). The contract is then the line of the standard: `a[k + 1] = (a[k] + piece(k)) * r % p`. There is one new form, `m[E..E + 16]` with a place that varies, and it reads as `m[0..16]` did.
- **P** must be 2^k or 2^k - c with a small c. So a remainder can be worked out by folding, without a long division, and one term says what it is. The primes of Poly1305, Curve25519 and secp256k1 have this form.
- **An element of a sequence** is as long as its longest definition needs. If its elements would grow with each step, the block is refused and the message says to end the step with `% P`.
- **Two readings, as before:** `World` in `contract.rs` works out the lines for a run on bytes with its own long division, one bit at a time. The solver's reading is `long.rs`. `both_readings_agree` compares them on random lines, and `tests/remainders.rs` compares the second with 128-bit numbers of Rust.

## D148. Equal remainders are shown by exact algebra, not by a solver

- **Question:** the pass of a Poly1305 loop is right if two sums of products have the same remainder by 2^130 - 5. Neither solver decides this in minutes, not even with the products as free numbers, because the code folds at 2^130 and the contract does not.
- **Options:** (a) more budget or other wording of the products, tried for the same folding as the code: a proof for one way of writing the code only; (b) lines in the code that lead the solver through each fold, which makes the author do the checker's work; (c) a small part of our own that knows sums of products, which D98 left out as a new trusted part; (d) an outside algebra system, a far larger trusted part.
- **Choice:** (c), `src/algebra.rs`, 270 lines. Each side is written as a sum of products of unknown whole numbers, with factors below P. What an addition drops when it passes 2^64 is an unknown of its own, 0 or 1, and so are the high half of a product and the bits that a shift drops. The remainders are equal if the difference vanishes.
- **What the solver still does:** it is asked whether an unknown that is left over, such as the last carry, can be anything but 0. The products are free numbers there. All bounds, `inv r10 <= 4` too, are its work as before.
- **Remainders elsewhere** become free numbers in a question first. If no numbers fit, no remainder does. Only with at most two of them are they written out.
- **Why it is sound:** each rule is one identity about whole numbers, `a + b = (a + b mod 2^64) + 2^64 * carry` and the like, and is tried on numbers in `sums_of_products_keep_the_value`. An unknown leaves a sum only through a fact or an answer of the solver. What the algebra does not know stays an unknown, which can only lose a proof.
- **More that this needed:** two facts about products with a factor that has zeros on top, tried on numbers in `terms.rs`; a place in memory has one form whether written with `*` or `shl`.
- **Found before the merge:** the first version dropped the parts of a remainder that stand above other parts, as in `(x % P * 2^64 - 0) % P`, so it proved false claims. The automatic review of the pull request found it, after a review by another agent and 216,000 random sums had not. Random lines now have this form, and the old version fails on them.
- **Result** (tested, one machine with four cores): a loop over blocks of 16 bytes is proven in 1.3 s, Poly1305 for any length, two blocks, in about 6 s. Twelve wrong versions are refused, eleven of them with a line that is false in a run.
- **Price:** two new trusted files, 470 lines, more than any change since the first solver. Every public key routine on such primes needs the same, so the price is paid once. That is expected, not shown.
- **Tests:** `tests/remainders.rs`, `both_readings_agree`, and planted bugs in `evidence/gaps/sabotage.py`.

## D149. A callee's sequence is taken for the caller's if the caller's fits its definition

- **Question:** ChaCha20-Poly1305 needs one sum over two inputs and a last piece: three calls that go on with the same number. Each call promises its result by a `seq` of its own, and the caller says it by another. Only induction shows that two such sums are equal, and with remainders by 2^130 - 5 no solver does it.
- **Options:** (a) give the caller names for a callee's sequences, which is new syntax and ties a contract to how the callee is written; (b) induction for two sequences with a claim written by the author, more work for agents; (c) the checker compares the two definitions.
- **Choice:** (c). If the caller's sequence has the same first element, reaches as far, and has the same step at every place, with the elements before as any numbers, then the callee's promises are read as being about the caller's sequence. Nothing changes in the language.
- **Why it is sound:** a callee proves its promise for any numbers that fit its definitions. So it holds for the caller's numbers once these fit. Elements past the end are never spoken of (`C-UNDEF`).
- **Smaller parts:** a callee's sequence that ends after at most four steps, as for a call with a fixed length, is written out. Two remainders are equal if they are worked out in the same way from equal numbers, which a solver shows quickly. Where only one side of a claim depends on a case, each case is looked at. A remainder of a plain sum is worked out for the solver instead of being any number.
- **Limit:** the two steps have to be written alike, such as a masked key in the same two halves. Otherwise the claim is `E-UNKNOWN`, never accepted.
- **Found with other solver seeds:** the question whether a leftover carry can be other than 0 used 99 % of its step limit, so a right block failed with one seed of five. Its limit is five times as high now. And a comparison of two steps that read memory is first tried without the facts about other memory: with them, two seeds of five found no answer for a draft of the block that opens a sealed message, and now all of nine do.
- **Result** (tested, one machine with four cores): three chained calls in `tests/programs/called_sums.tn` are proven in 2 s, and twelve wrong versions are refused in 2 to 12 s, ten of them with a line that is false in a run. Draft blocks for the whole seal and open are proven, the longest in about 40 s.
- **Tests:** `a_sequence_of_a_callee_counts_only_if_ours_is_the_same` (24 claims, 14 of which can be false and are not proven), `a_sum_goes_on_through_three_calls` with eight wrong versions, and planted bugs in `evidence/gaps/sabotage.py`.

## D150. Seal and open in the library, all in one file

- **Question:** real programs call ChaCha20-Poly1305 and not its parts. How is it split into blocks, and what does its contract say?
- **Options:** (a) one large block each for seal and open: fewer calls, but every change is checked again as a whole; (b) small blocks in several files: a called block must be in the same file, so the cipher would stand in two files; (c) small blocks in `programs/chacha20.tn`.
- **Choice:** (c). `poly1305_word`, `poly1305_add`, `poly1305` and `aead_tag` make the tag, `same_tag` compares two without a jump, and seal and open join these with `chacha20_xor`.
- **The contract** states RFC 8439 itself: the rounds of the cipher, the sum by 2^130 - 5 over the extra data, the message and both lengths, each with its zeros at the end, and the limit on the length. Nothing in it speaks of the code.
- **Open** gives 1 and the decrypted message only if the tag is right. Otherwise it gives 0 and the message stays as it was. Whether the tag was right is the only thing it reveals.
- **Checked by another agent:** it got the task and the contracts, not the code. It found no wrong demand: 65 messages made by OpenSSL fit, and 122 with one bit changed do not. It approved each change of a header and the one `reveal`.
- **Price:** the four longest headers repeat the rounds of the cipher, and the longest block takes 40 s to check (GAPS.md).
- **Result** (proven with both solvers; speed measured on one Intel machine): figures in `evidence/chacha20poly1305/README.md`.
- **Tests:** `tests/chacha20.rs` with the examples of the standard, random messages beside a plain C version, and wrong versions that are refused.

## D151. Seven instructions for 32-bit numbers in the 32-byte registers

- **Question:** ChaCha20 takes 2.8 to 3.2 times as long as the best Rust crate from 256 bytes on (D146), and seal and open up to 2.5 times, because that crate works on several blocks at once. Which instructions close the distance, and how few are enough?
- **Measured first**, in C with only the instructions in question, 64 KB, one Intel machine, the crate at 35 µs: shifts for all rotations 42 µs, 47 with the state written to memory in each pass, as a Tenon contract needs it; with a byte shuffle for the rotations by 8 and 16 it is 32 and 39 µs.
- **Options:** (a) 16-byte forms, for every CPU: half the speed, and a second set to learn; (b) all AVX2 instructions of this kind, more than 60: a large trusted part that nobody has asked for; (c) the seven that the sketch uses; (d) also instructions that rotate (AVX-512), which many CPUs lack.
- **Choice:** (c): `vpxor`, `vpaddd`, `vpslld`, `vpsrld`, `vpshufd`, `vpshufb`, `vperm2i128`. Ron agreed to add, shift and shuffle; `vpxor` belongs to them, since every cipher needs it. `vpshufb` also looks up 16 values at once, which parsers use.
- **Numbers after the registers** have one spelling: shifts 1 to 31, and two hexadecimal digits for the places of a shuffle. `vperm2i128` takes only the bits that pick halves; those that clear one are refused.
- **In the model** a register is 32 bytes as before. Beside them it remembers the 32-bit numbers that an instruction made, so that a rotation or a sum stays one term for the solvers instead of four. This changes only the spelling. `vpor` and `vpand` of bytes keep the terms they had.
- **Junk:** `vpxor` of a register with itself is 0 and may read junk, as `xor` does.
- **Result** (proven, and measured on one Intel machine): four blocks of ChaCha20 at once are proven in 12 s, a message of any length in 34 s, both on the first version of the contract that the scalar code has. 20,000 random messages equal the crate's. Time against the crate: 1.1 to 1.2 from 256 bytes on, 1.4 to 1.5 up to 64 bytes.
- **Tests:** every instruction with many registers and all numbers on this CPU, three decoders, programs to accept and to refuse in `tests/avx2.rs`, and planted bugs in `evidence/speed/sabotage.py`.

## D152. The agent test for these instructions and for `def` with parameters (the rules were written before its runs)

- **The rule** (D60): a speed feature stays only if tests show that everyday Tenon does not get harder for agents to write. Ron set 3.5 million tokens for both questions together on 2026-12-31.
- **Everyday code**, as in D111: passes if the prompts of all older tasks are the same byte for byte, `tenon help vectors` too, and if the old and the new version answer every program we have with the same report, except those that use the new instructions.
- **Code with 32-byte registers** is where an agent meets the longer chapter. `all_same_32`, `find_either_32` and `swap_32`, with the version before D151 and the one after it, twice each, with `claude-opus-5-6` and `claude-haiku-5-5`: 24 runs. **Passes if** no accepted run is wrong and the new version has at most one failed run more than the old.
- **Code with the new instructions:** `mix_words`, `reverse_words` and `look_up`, twice each, both models, only the new version: 12 runs. **Passes if** no accepted run is wrong and at least 9 of the 12 are right.
- **`def` with parameters** (D130) is in the language already, but it was never measured. `utf8_decode`, `hex_decode` and `parse_hhmm`, whose contracts say one thing about several bytes, with the reference as it is and with one that knows only `def x = EXPR`, twice each, both models: 24 runs, with the new version otherwise. **It stays in the reference if** no accepted run is wrong, it costs at most one failed run more, and for neither model more than 10 % more tokens on average. Otherwise it leaves the reference, and Ron hears of it. How many agents use it is reported too.
- The runs stop before 3.5 million tokens, and then what is missing is written here. Order: the first run of everything, then the second. A run is repeated only if the session broke it.
- **Result:** passed. All 60 runs ended with an accepted program, and every one is right on 400 hidden cases. 3.01 million tokens.
  - Everyday code: all prompts are the same, and so are all reports except those of the three new solutions.
  - With 32-byte registers: 12 of 12 before, 12 of 12 after. The longer chapter costs the larger model 14 % more of the tokens that a task adds, the smaller one 4 % less; with so few runs neither says much.
  - With the new instructions: 12 of 12, 9 at the first attempt.
  - `def` with parameters stays. 12 of 12 with it and 12 of 12 without. All tokens: 0.4 % fewer and 3.7 % more. Without the tokens that every session costs: 3.5 % fewer and 9.6 % more, close to the limit, and mostly from one task, `utf8_decode`, where the smaller model did not use them. 9 of the 12 programs use them. So they do no harm, but the test does not show that they save anything; what they give is contracts that say a rule once.
  - Not by the book: two agents sent two commands at once, one read a page about its own machine and one tried to send a message, both after their program was accepted. No run was repeated or left out.

## D153. ChaCha20-Poly1305 for CPUs with AVX2

- **Question:** the library's cipher works on one block at a time and takes three times as long as Rust's best crate on long messages. How do the instructions of D151 get into it?
- **Options:** (a) replace the old blocks: one version less, but CPUs without AVX2 are left out; (b) a jump inside the block that asks the CPU: hidden from the caller, and every contract would have to speak of both; (c) a second version of the cipher, seal and open beside the old ones, and the caller picks, as in D112; (d) a file of its own: it would repeat the 300 lines that both versions call, since a block can only call blocks of its file.
- **Choice:** (c). `chacha20_four` makes four blocks at once, `xor_four` applies them, and `chacha20_xor_avx2`, `chacha20_poly1305_seal_avx2` and `chacha20_poly1305_open_avx2` have the contracts of the old ones. New for the caller: `cpu avx2`, the xmm registers, and a scratch buffer of 64 numbers.
- **One block at the end:** with at most 64 bytes left the old `chacha20_block` is called, so short messages cost what they did.
- **Two double rounds in one pass** of the loop would save storing and loading the state every other time, about a tenth. Their proof did not end within 110 s, one double round takes 12 s. Left out.
- **A sturdier loop:** the first `xor_four` counted bytes and failed with two of five other solver seeds. Counting the 32-bit numbers, as the contract does, is proven with all of them in half the time. Eight steps written out instead of the loop were worse.
- **The test that compares runs with the checker** (`tests/walk.rs`) could not find the state of a run in `chacha20_four`: the solver would have had to undo two rounds. It now also asks with the known numbers put into the definitions, as it did for long numbers. Whatever fits that fits the question as it was.
- **Tests:** the C programs of the old versions run with the new ones too, `mistakes_in_the_avx2_versions_are_refused` has 14 mistakes, and the crates are compared on random messages.

## D154. Three online test parts of the same length

- **Question:** the online check `test (2)` took 29 minutes, `test (1)` 14 and `test (0)` 4, and a merge waits for the slowest. How do they come closer, with the same seven required checks on main?
- **Options:** (a) more parts: 9 minutes each with five, but the new names would have to be added to the rules of main, or hang behind jobs that only pass results on, and the merge helper (D122) accepts exactly seven checks; (b) the same three names with the files dealt out by their time; (c) building the tests with more optimization: tried with `tests/remainders.rs`, 107 and 106 s, because the time goes to the solvers.
- **Choice:** (b). Two parts name their files, and the third takes every file that they do not name, so a new file is never forgotten. Expected from the times of one run: 15 minutes each.

## D155. A shown mistake ends the long questions about the other claims

- **Question:** one wrong line in seal or open took 4 to 45 s to refuse, although a test run shows the mistake within the first second. Where does the time go?
- **Found:** (1) after the run, the solver still tried to prove every other claim with the full budget, about 40 questions for the hardest. Half of that time was not even the solver's: the checker wrote questions of up to 20 MB and then threw them away, because over 2 MB no solver is asked. (2) For unsafe code, up to 18 s went to the question whether a fact about memory would help, which only adds a hint to the message.
- **Options:** (a) report the shown mistake alone: fastest, but an agent would meet its mistakes one at a time; (b) smaller step budgets for the rest: tried with 3 million and 300,000 steps, 25 to 43 s, no gain, since the number of questions stays; (c) a limited number of questions for each of the other claims, and a list of those that are then still open.
- **Choice:** (c). Once a run has shown a claim of a safe block to be false, every other claim gets 8 questions. What they prove or refute is reported as before. What they leave open is in the new field `undecided`, not among the errors. The hint gets 2 questions; the only hint in 300 random edits came with the first.
- **Full step budget** for these 8: with 2 million steps, two of 443 random edits lost the repair that the report offers, and others took longer, because the search for repairs could not use the answers. 16 and 30 questions took 10 and 19 s where 8 took 6.5.
- **Too long questions** count as asked, and writing one stops at 2 MB. That holds for right programs too and changes no answer, because such a question was never asked.
- **No false blame:** an open claim does not borrow the example of a run that failed on another path, and an example that the solver finds with the last question does not count, since some claims are right although the first example says no. Both are then `undecided`. The reviewer found the second by reading.
- **Soundness:** the limit can only turn an answer into "unknown". It applies only if the same check holds a claim that a run has shown to be false, so the block is refused in any case. Should a claim ever be open without one, the check ends with an internal error.
- **What it costs:** an agent with two mistakes may learn of the harder one only after mending the first.

## D156. Long computations that are done in two ways

- **Question:** SHA-256 needs four proofs that the solver does not manage. (1) Eight rounds in one pass of a loop: the code and the contract work out the same numbers in another order, and as one question this is too much. (2) The routine for one block counts its 64 words and 68 states from 0, and the contract of the whole message counts them through: `near[k] == words[64 * j + k]`. (3) A table of 64 constants. (4) Facts at the head of a loop such as `rax == s[rbp]`, and places such as `i + 72` and `i - 3`, were not put to use.
- **Options:** (a) write the program so that the old checker can follow: one round in each pass moves eight registers each time, which costs speed, and (2) cannot be avoided, since a contract has one way of counting; (b) a lemma language, in which the agent writes the steps of a proof: general, but new syntax that every agent would have to learn, so it needs an agent test; (c) teach the checker these four kinds of claims, with no change to the language.
- **Choice:** (c). A first trial had about 30 changes in `solve.rs`. Switching them off one after the other showed that one clean method for (2) replaces 17 of them, and four more were not needed. What is left, about 300 lines:
  - `swept`: for a claim with more than 50 parts, every part is worked out for 8 made-up inputs. Parts that agree for all 8 may be equal, and the solver has to prove each pair, from the inside out, with the parts that both have as any numbers. So each round is a few short questions. This is known as sweeping, from tools that compare circuits.
  - `in_step`: that `x[i] == y[j]` for all places in a range, by complete induction. The two steps are compared piece by piece, each case of a step on its own, and a piece may use the claim at the places before.
  - `each_place`: a claim about at most 256 places with numbers for ends is tried at each of them, without the solver, and holds if every one is true by arithmetic alone.
  - Smaller ones: whether a callee's sequence is the caller's is compared piece by piece too, and from the first element on with what is known about memory; the lines before a claim are tried first, alone; a variable may stand for a younger one if that leads to no circle; the elements with which a pass begins are told from those at its end; `4 * (i + 72)` and `4 * i + 288` are one term, and the element before `i` is looked at as `i - 1`.
- **Soundness:** nothing that is guessed counts. The made-up inputs only choose what to ask. `swept` puts one part in place of another only after the solver has proven them equal without any facts. `in_step` knows its own claim only at places that are smaller, and asks that both places lie inside their sequences. `each_place` takes the end of the range from the claim itself, where a place beyond it makes the claim true.
- **Cost:** the programs in the library take the same time as before, and so do wrong versions of them. Once a run has shown a mistake, the new first tries are left out, because of the few questions that the other claims then get (D155). Of 268 random wrong versions one report differs: a missing `inv` in `chacha20_block` gets the same 15 errors, and the sixteenth claim is now open instead of refuted.
- **Tests:** `tests/steps.rs`: schedule, rounds and one block of SHA-256 are proven and 10 wrong versions are not; eight steps in one pass, one of them wrong for one of 2^32 numbers, or where two numbers differ in one way; 3 right and 15 wrong claims about two sequences, 5 of them wrong for one of 2^64 numbers; a caller whose step has one wrong piece, again for one number; 8 claims taken apart, the pieces enough for each; 6 wrong tables. 18 planted bugs in `evidence/sha256/sabotage.py`.
- **Luck:** the first version of `in_step` failed with three of four other solver seeds, because it handed over every fact. It now begins with those about the same sequences, and all seeds pass.

## D157. SHA-256 with the instructions that Tenon has

- **Question:** SHA-256 for a message of any length, callable from C, proven against FIPS 180-4, and about as fast as plain Rust. Where do the 64 constants live, since Tenon has no constant data, and how is the work divided?
- **Options for the constants:** (a) constant data in the language: new syntax, a new kind of region and a new part of the output file, for one table; (b) the constants inside the instructions of each round: 64 rounds written out, a block four times as long, whose proof would be one question for all; (c) the caller hands over the table: then a wrong table gives a wrong digest, and every caller has to know it; (d) a block writes them into the caller's scratch memory, once per message.
- **Choice:** (d). With clearing the memory it seems to cost 25 to 30 ns per message, which shows only below 64 bytes. The contract says what the memory holds afterwards.
- **Blocks:** one word of the padded message, the 16 words of a block, the schedule, the rounds, one block of the message, the digest, and the whole. The padding is a definition, `octet(i)`, that gives byte `i` of the padded message, so the code never writes a padded copy.
- **Counting:** the rounds of one block count from 0, and only `sha256_next` says which part of the long sequences that is. With the count of the whole message in the rounds themselves, no proof ended.
- **Sequences:** a state of eight numbers is one sequence of pairs (a, e), since b to d and f to h are only older values of these two. 128 places belong to each block, of which 68 are used.
- **Eight rounds in one pass** of the loop, so that no register has to be moved. The schedule takes two words in a pass and keeps the last two in registers.
- **Tests:** `tests/sha256.rs` runs the standard's examples and random messages in C, and has 20 mistakes. Figures in `evidence/sha256/README.md`.

## D158. The CPU's own SHA-256 instructions

- **Question:** our SHA-256 is as fast as plain Rust, and 3.6 to 5 times slower than Rust with the SHA instructions, which most CPUs of the last years have. Which instructions does Tenon need for that, how does a block say that it needs such a CPU, and can the checker prove code that does 64 rounds without a loop?
- **Options for the instructions:** (a) all of SSSE3 and SSE4.1 with the three SHA instructions: 50 more, nearly all without a use here; (b) one macro for a block of the message: short to write, but it hides 90 instructions; (c) the three, and the four others without which they are of no use: `paddd`, `pshufd`, `pshufb`, `palignr`.
- **Options for the CPU:** (a) a list, `cpu avx2, sha`; (b) one name for each block, `cpu avx2` or `cpu sha`. No routine here needs both, and a list would have to have an order and a rule for callers.
- **Choice:** (c) and (b), both smaller, and both can grow. SPEC section 17 and `tenon help sha` say it all in one place, and REFERENCE.md is unchanged, so an agent with another task reads nothing new. A register alone is no state: `sha256rnds2` reads `xmm0` without saying so in its text, and the checker treats it as read.
- **The checker:** the instructions needed few lines. The proofs needed more, in `solve.rs`:
  - With `cpu sha` a load of 16 bytes gives four names of 32 bits, as the contract speaks of them, and not 16 bytes.
  - `back_to_known` goes back up to 64 steps, where the sequence begins, if the block has no loop. When a large claim stays open it begins again with only the elements that a pass starts from.
  - `swept` (D156) matches values, whatever their width, tries both sides with the bitwise parts opened, and gives up after four pairs that are not equal. `prove_worked_out` uses it where the claim is about numbers from memory.
  - `prove_elements`: a claim about all elements of a region after 8 to 64 of them were written is taken apart: memory before, for the places that were not written; then each written element alone. And the proof that there are no others.
- **Soundness:** as in D156 nothing guessed counts. `prove_elements` asks three questions that together are the claim, each proven by the old code. That a place beyond 2^62 can have the bytes of another is the reason for the third. Names of loaded numbers are put in place of values only through equations among the facts, and a condition before such a fact counts only once it is proven.
- **The model** was compared with this machine's CPU, and the encoder with our decoder, iced-x86 and GNU's assembler.
- **Cost:** the older library takes the same time as before. REFERENCE.md does not grow.
- **Tests:** `tests/sha.rs`, with the CPU, the decoders, programs to accept and to refuse, a schedule in a loop and 64 rounds without one, 6 wrong versions of these, and 3 programs that are wrong for one of 2^32 numbers. 17 planted bugs in `evidence/sha256/sabotage.py`, beside the 18 of D156. Three of them were missed at first and led to three new tests.
- **What stays:** a wrong round for one of 2^32 numbers in the unrolled block is refused, but can take more than 9 minutes (GAPS.md).
- It is merged only after an agent test, as the speed rule asks.

## D159. Definitions that several blocks share

- **Question:** the headers of `programs/chacha20.tn` hold 174 `def` lines, and only 33 of them differ. An agent that writes the next block of a cipher writes them again, and one wrong digit in them is a wrong contract. How can blocks share them, when a block has to be readable from its own text and the contracts that it names, and an approval has to cover all that a contract means?
- **Options:** (a) `def` lines above all blocks that every block sees: shortest, but each new line changes what every block can mean, and a name there is taken everywhere; (b) `use BLOCK`, the lines of another block: no new kind of thing, but these lines speak of that block's inputs, and a change to its header would reach into others; (c) named sets, `defs NAME`, and a line `use NAME` in each block that wants one.
- **Choice:** (c).
  - A set speaks only of its parameters and of its own earlier lines. So it can be read, and checked, alone.
  - The parser puts the lines that a block needs before the block's own `def`s. Everything after the parser works on that full block: proofs, tests, mutants, `rev`, `crev`, the log, proposals, `calls` and the C header. So an approval covers the meaning, and nothing in the checker had to learn about sets.
  - Only the lines that are needed, so a set can grow without a change to any contract.
  - `tenon edit` changes a set as a whole. If a contract would change through that, it refuses and names the blocks. So no edit needs an approval for several blocks at once: a new meaning gets a new name, and the blocks follow one by one.
  - A proposal holds the full text, so the reviewer sees what it means, and a later change of the set cannot give it another meaning. On approval the file gets the short form where that is the same block.
  - The names of parameters in a set may be names of the block too. They are then written with a number behind them (`a2`) in the full text, which stays readable by itself.
- **Measured:** with two sets `programs/chacha20.tn` has 51 KB in place of 59. Nine of its 15 blocks keep their `rev`; the others have their own lines before the shared ones, so they get another `crev` if they are changed.
- **Soundness:** a mistake here could only give a block another meaning than its text says. `a_block_means_the_same_with_its_own_lines` compares the two, and what is stored in the log is the text that was proven.
- **Tests:** `tests/sets.rs`, 10 tests, among them 19 wrong files, all commands that change a file, and an approval after the set has changed. 21 planted bugs in `evidence/sets/sabotage.py`.
- It is merged only after an agent test: it adds a sentence to the short reference, which every agent reads.
- **With it:** the reviewer of D158 planted two mistakes in the checker that no test noticed. Both have a test now, in `tests/steps.rs` and in `src/solve.rs`, and a planted bug in `evidence/sha256/sabotage.py`.

## D160. The agent test for the SHA instructions and for shared definitions (the rules were written before its runs)

- **The rule** (D60): a feature that every agent reads about, or that is there for speed, stays only if tests show that everyday Tenon does not get harder for agents to write. Ron set 3.5 million tokens for both features together on 2027-01-01. Each is judged alone: one can pass and the other fail.
- Three versions: **old** is main at f5bc07b; **sha** is old with D158; **defs** is old with D159. Models: `claude-opus-5-6` and `claude-haiku-5-5`. Every run is a fresh agent with one task, as in D152.
- **SHA, everyday code:** passes if the prompts of all older tasks and `tenon help vectors`, `avx2`, `pointers`, 6 and 7 are the same byte for byte as in the old version, and if both answer every program that we have with the same report. Then there is nothing that an agent could notice, and no runs are needed.
- **SHA, new instructions:** `sha_rounds`, `sha_words` and `big_endian`, twice each, both models, version sha: 12 runs. **Passes if** no accepted run is wrong and at least 9 of the 12 are right.
- **Definitions, everyday code:** the short reference has one more sentence, and two others are shorter. `parse_hhmm`, `hex_decode` and `insert_sorted`, which need no second block, versions old and defs, twice each, both models: 24 runs. **Passes if** no accepted run is wrong, defs has at most one failed run more than old, and for neither model it costs more than 10 % more tokens on average.
- **Definitions in use:** `mix_list`, `hex_end` and `days_left`. The file already has a block that speaks of the same things; in the old version its header holds the `def` lines, in the new one a set does. Versions old and defs, twice each, both models: 24 runs. **Passes if** no accepted run is wrong and defs has at most one failed run more than old. Tokens, attempts and how many agents write `use` are reported.
- The runs stop before 3.5 million tokens, and then what is missing is written here. Order: the first run of everything, then the second. A run is repeated only if the session broke it.
- **Result, new SHA instructions:** passed. 12 of 12 right, 11 at the first attempt.
- **Result, everyday code with definitions:** passed. 12 of 12 right before and after, 7 and 10 at the first attempt. All tokens: 0.1 % fewer for the larger model, 8.9 % more for the smaller, which is close to the limit. Nearly all of that is one run of `hex_decode` with three attempts, 101,279 tokens; its mistakes were swapped digits and a loop that took too much for granted, in a block without `use`. Without the tokens that every session costs the smaller model needs 23 % more, and without that run 5 % less, so the test is too small to tell.
- **Result, definitions in use:** passed. 12 of 12 right before and after, 11 and 12 at the first attempt. 1.1 % fewer tokens for the larger model, 2.0 % more for the smaller. 7 of the 12 programs say `use`: all 6 of the larger model and 1 of the smaller, which mostly wrote its rule without names. So shared definitions do no harm, but the test does not show that they save anything.
- **Result, everyday code with the SHA instructions:** passed. The prompts and the help pages are the same (at the end of `tenon help avx2` there is one line break more, not a letter else), and so are the reports about all 133 programs that do not use the new instructions.
- **Not by the book:** four runs of the old version broke because that copy could not find its solver. They were repeated, and their 195,435 tokens count: 3.25 million in all. In 16 runs of the smaller model one command was the name of the tool alone.

## D161. SHA-256 with the CPU's instructions, and shared definitions in `programs/sha256.tn`

- **Question:** how does the library use D158, and should the file use D159?
- **Options for the version:** (a) replace the old blocks: older CPUs would be left out; (b) a second version beside the old one, and the caller picks, as in D112 and D153; (c) a file of its own: it would repeat the blocks that both call.
- **Choice:** (b). `sha256_sha` has the contract of `sha256` and adds `cpu sha`. It shares the constants, the padding of the last block and the digest with the old version. New are four words of the message with one shuffle, four words of the schedule in one step, and all 64 rounds without a loop.
- **Definitions:** the functions and constants of the standard stand once, in `defs fips180`. What speaks of the message, such as its padding, stays in the headers, as a set knows no block's inputs. Five of the eight old blocks keep their `rev`. The headers of the other three had an unused `def` or another order, so their new text went to another agent for approval.
- **Figures:** `evidence/sha256/README.md`. 2 to 4 times faster than before, 1.2 times the time of Rust's crate on long messages and up to 1.9 times on the shortest.
- **Tests:** the C program runs with both versions, 8 more mistakes are refused, and 100,000 random messages are compared with the crate.

## D162. Trusted blocks, and a first device: the serial port of a PC

- **Question:** a driver has to talk to a device, and no proof reaches into a device. What may be believed, who says so, and how little can it be?
- **Ron's decision** (2027-01-02, for the first driver only, the 16550 serial port of a PC; a second one needs a new question to Ron):
  1. Only blocks marked trusted may talk to a device, and only at the device addresses that they name. Tenon enforces this.
  2. They get no other freedom. Memory, registers and stack are checked as everywhere else.
  3. What is believed about the device is written down. Every report lists it and says "proven if this holds", never just "proven".
  4. A second agent compares each trusted block with the manual of the device and signs it before it counts.
  5. Still forbidden: devices that write to memory by themselves, interrupts, and switching off any check.
- **First device:** options were the serial port, the VGA text screen and a network card. The serial port has the smallest manual, needs no memory shared with a device and no interrupts, and every kernel starts with it.
- **Options for the contract:** (a) a trusted block is believed as a whole, as `unsafe` code is in Rust: then nothing is known about which bytes were sent; (b) a model of the device inside Tenon, as in the [verified Pancake driver](https://arxiv.org/abs/2501.08249): strong statements, but the model is a large thing to trust, and there is one for each device; (c) the bytes that went through each port are part of the contract, as regions that stand for no memory.
- **Choice:** (c). That the right bytes go to the right port in the right order is proven. Only what the chip does with them is believed, and that is one or two sentences for each block.
- **How:** each port and direction has a log, a register number that no instruction can name (`src/model.rs`). It holds a pointer to the next place of its region, so `out dx, al` is a store there and one step on, and `in al, dx` a load. Bounds, aliasing, loops, calls and the one-result check needed no new rules. A log of writes starts with zeros, and the contract cannot ask for anything in it on entry. Answers of the device are any bytes at all: no `need` can speak of them.
- **The port stands in the code:** `mov edx, PORT` right above. So no port is ever computed, and who reads the block sees which one is meant. The eight ports of the first serial port are the only ones that Tenon knows.
- **Approval:** the header that gets fingerprinted, logged and approved is the whole text for a trusted block. So every rule about headers from D33 holds for its code too, also that callers are checked again after a change.
- **Level:** `L2-if` is a word of its own, so that nobody who looks for `L2` takes it for a full proof. `ok` stays true, because all that can be proven is proven and the rest was approved.
- **Interrupts:** the chip has a switch for them, port 0x3f9. Tenon refuses to write anything but 0 there, as it refuses an access out of bounds. The same port takes the upper half of the speed divisor, which is 0 from 450 baud on, so nothing useful is lost.
- **Not in the contract:** in which order two different ports were used. One log for all ports would say it, but every contract would have to speak of positions in it. The approver reads the order; the blocks are short.
- **Short reference:** unchanged. `tenon help 10` has it all, and `E-TRUSTED` and `E-PORT` lead there. So nothing that agents read for everyday code is different, and by D160 no agent test is needed.
- **The driver**, `programs/com1.tn`: `com1_start` sets the port to 115200 baud, 8 bits, no parity, 1 stop bit; `com1_try` sends one byte if the chip is ready; `com1_send`, a plain block, sends many and stops after a given number of tries, so it always ends. The reviewer compared the first two with the manual ([PC16550D](https://pdos.csail.mit.edu/6.828/2018/readings/hardware/PC16550D.pdf)). It sent the first version of `com1_try` back because the sentence about the chip was wrong if `com1_start` runs a second time: that empties the chip's buffer.
- **Tests:** `tests/com1.rs` for the driver. `tests/ports.rs`; planted bugs in `evidence/ports/sabotage.py`. `tests/com1/run.sh` runs the driver on a PC emulated by QEMU 8.2 and compares every byte.

## D163. SHA-256 about as fast as Rust, without a new language feature

- **Question:** `sha256_sha` took 1.2 to 1.9 times as long as Rust's crate with the same instructions. Does it need contracts that can name `xmm` registers, or constant data, or is there another way?
- **Measured first:** versions of the finished code, changed by hand and not proven, against the crate. Three things cost the most, none of them a limit of the language. (1) All 64 words of the schedule came first, then the rounds, so the CPU filled up with rounds that wait for each other. (2) The constants and the first state were written 4 or 8 bytes at a time and read 16 at a time, and the CPU has to wait for that. (3) The last block of a message was made word by word.
- **Options:** (a) `xmm` registers in contracts, which would save one trip of the state through memory for each block: a language feature, an agent test, for a few percent; (b) constant data in the language, the same for short messages only; (c) write the code better.
- **Choice:** (c). `sha256_turn_sha` does schedule and rounds side by side, as the crate does. The state stays in the order of the CPU's instructions between blocks. `sha256_table_sha` writes 16 bytes at a time. `sha256_words_sha` takes whole pieces of 16 bytes as long as there are any, then words, then zeros.
- **The contract** of `sha256_sha` is the same as before. Its helpers have new names, as their contracts differ.
- **What the proofs wanted:** in `sha256_turn_sha` the lines about the schedule have to stand before those about the rounds: then the block is proven in half a minute, else not in five. In `sha256_step_sha` four lines stand twice, once with `work[0] == near[0] =>` before them. Without these the checker does not find that the callee's sequence is its own (GAPS.md).
- **Figures:** `evidence/sha256/README.md`.

## D164. A long question without an answer is the last one about its claim

- **Question:** a run shows a wrong register at the end of `sha256_turn_sha` at once, but the answer took over 10 minutes. D155 leaves 8 questions for each other claim, and here two of them, with 190 and 240 KB of text, took 8 s and then 2 minutes, where the processor time ran out.
- **Options:** (a) a limit on the length of these questions: of 48 that were longer than 100 KB in 134 wrong versions of the library, the solver answered 28, mostly within a second, and these answers would be lost; (b) less processor time: then a slower machine gives another report; (c) after the first question of over 100 KB that stays open, no more about this claim.
- **Choice:** (c). Long questions are still asked, and only one of them can be slow for each claim. It applies only where D155 does: a run has shown a mistake, and the block is refused in any case.
- **Measured:** the mistake is refused in 27 to 37 s. Of 434 random wrong versions of the library, the samples and the test programs (one or two for each block and seed, without the three slowest blocks), 7 leave a long question open, and all 7 get the same report as before, with the same repairs and the same open lines. The others ask the same questions as before. The reviewer tried 114 more, mostly of SHA-256. The limit acted in 8: 6 got the same verdict and level, and 2 got an answer in 10 and 15 s where there was none after 400 s. An error that only a later question would have shown can move to `undecided`: one `E-GIVE` of a wrong `sha256_schedule` did.
- **Soundness:** as in D155, it can only turn an answer into "unknown".
- **Tests:** `a_limit_ends_after_a_long_open_question`, the mistake itself in `tests/sha256.rs`, and four planted bugs in `evidence/speed/sabotage.py`.

## D165. SHA-256 on short messages: the constants come with the rounds

- **Question:** up to 64 bytes `sha256_sha` took 1.2 to 1.4 times as long as Rust's crate (D163). Where does the time go, and does less of it need a language feature?
- **Measured first,** on the finished code, changed by hand and not proven. (1) About half of it was our benchmark: it cleared `work` before each call, 544 bytes, which neither the code nor the contract needs. Without that the old code took 1.08 to 1.19 times as long. (2) Before the first round the CPU had to take in the 96 instructions that write the table of constants. (3) `work` was wiped 8 bytes at a time. (4) Between two blocks the state goes through memory, about 1 ns for each block.
- **Options for (2):** (a) constant data in the language; (b) the constants in the code of every block, without a table: as fast up to 119 bytes, but 5 % slower from 1 KB on; (c) only the first block of a message has them in its code, and writes the table for the others.
- **Choice:** (c), which is as fast as a ready table up to 64 bytes and 1 to 2 % slower above. The CPU loads the constants while it waits for the rounds. `sha256_digest_sha` wipes 16 bytes at a time. The contract of `sha256_sha` is the same. `sha256_table_sha` is gone.
- **For (4)** a loop or a contract would have to name `xmm` registers. That is a language feature for 3 % on long messages, so not now (GAPS.md).
- **What the proofs wanted:** the table as a region of its own in `sha256_first_sha`. As a part of `work` the solver had no answer after 6 minutes, apart from it half a minute. And `sha256_open_sha` between that block and the one that knows the message: without it 3 of 4 other solver seeds failed.
- **Figures:** `evidence/sha256/README.md`.

## D166. Twenty rounds of a cipher in one piece: three small changes to the checker

- **Question:** the AVX2 cipher takes 1.17 times as long as Rust's crate at 64 KB. Measured on the finished code, changed by hand: the state goes through memory between two double rounds and at the start, where small stores are read back as 32 bytes, for which the CPU has to wait. A block with all rounds in a row, and its state in registers from the start, is about as fast as the crate. Three things kept it from being written and proven.
- **(1) A claim that leads back to what is known in many steps** is written out only if that takes at most 400 steps. Twenty rounds are 640. Options: (a) a higher limit; (b) parts of the rounds as blocks with memory between them, which is what costs the time. Choice: (a), 700. It is a matter of time only, as what is written out is proven after that.
- **(2) Two sequences that go the same way** (D156): a step was compared with everything known about their elements, also the 64 results that a callee promised. That used up the budget. Now first without claims about single elements. It is one more question with fewer facts, and fewer facts never prove more.
- **(3) `vperm2i128`** wanted both of its registers known in full. So two halves that were made in xmm registers could be joined only through memory. Options: (a) another instruction, `vinserti128`; (b) the upper half may be junk if neither digit picks it, which the instruction's own table in SPEC.md says already. Choice: (b), nothing new to learn. The lower half must still be known in both, picked or not: one rule for all instructions that read a register, and no use for more was found.
- **Soundness of (3):** the walk takes any bytes for a half that is not known, so a proof that leaned on them would fail. Runs take 0 there, and never read it: changed copies of a program, which are run to test a contract, go through the same analysis first (found by the reviewer).
- **Tests:** in `tests/avx2.rs` two accepted programs and five refused ones; in `tests/steps.rs` the rounds and the block that calls them (since D167 those of `programs/chacha20.tn`), with five mistakes, two of them wrong for one number of the counter only. Planted bugs in `evidence/speed/sabotage.py`.

## D167. ChaCha20 for AVX2 as fast as Rust's crate

- **Question:** with D166 the twenty rounds can stand in one piece. How are they cut into blocks?
- **Options:** (a) all in `chacha20_four`, whose contract speaks of a place in the sequence of the whole message: no answer in 6 minutes; (b) the rounds in a block that counts from 0, and `chacha20_four` says which part of the message that is; (c) the same with a small block between the two.
- **Choice:** (c). `chacha20_rounds_avx2` has the code, and `chacha20_four_near` says in its `give` lines where its places are in the longer sequence. With (b) these lines reached `chacha20_xor_avx2` too, which then ran out of steps. The price is two calls for each 256 bytes.
- **The contract** of `chacha20_four` is the same as before, apart from `stack`. Those of the blocks that C calls have not changed.
- **`xor_four`** takes 256 bytes without a loop, as most of its calls have that many.
- **Result:** 0.99 times the crate's time at 4 KB and 64 KB on one Intel machine, before 1.18. Figures in `evidence/chacha20/README.md`.
- **Cost:** the library takes longer to check, see GAPS.md.
- **Left out:** the old loop is gone. It was shorter, but nothing needs it now.

## D168. Lists and trees with links that are numbers, and no new language for them

- **Question:** whole applications need linked structures. What has to be added first?
- **Options:** (a) nothing: links are indices, and contracts say what holds at each node and its neighbour; (b) the same with *ghost* arrays, which only contracts can see and which cost nothing at run time; (c) pointers stored in memory, with a type that keeps them valid; (d) a proof object for each node that says who owns it, as in Verus.
- **Choice:** (a) now. It needs no change to the checker. (b) is the next step if it is worth it; it changes trusted code and needs an agent test, so a limit from Ron.
- **Prior art:** "Predictable Verification using Intrinsic Definitions" (arXiv 2404.04515) proves 42 operations with such local rules, up to red-black trees, with ghost fields. The idea of a rank that falls is theirs too.
- **Proven:** `programs/list.tn` (search, add, insert, remove) with both solvers and four other Z3 seeds, in about 5 s together, and the search in a tree (`samples/tree_has.tn`) in 4 s. Both searches are complete: 0 means that no node has the key.
- **What the measurement says** (`evidence/lists/README.md`): following a link by number, with its bounds check, is as fast as safe Rust with the same arrays, and faster than Rust's boxes in random order. So nothing speaks for (c) on speed. Ranks in memory cost little at the front of a list, and make an insertion in the middle take time in proportion to the array. That speaks for (b).
- **Against (a):** the seven lines of the list stand in each block, twice where it changes the list, since a `def` may not have a `forall`. C can pass six arguments, so a tree with its limits cannot be called from C.
- **Recursion** waits until a real program needs it.

## D169. Ghost regions: arrays that only the proof sees

- **Question:** the ranks that prove a list stand in memory, and inserting in the middle moves all of them (D168). How can a proof have such numbers without the code paying for them?
- **Options:** (a) ghost regions in registers of their own, `in ghost0 = rank: &mut [u64; n]`, changed by `ghost` lines; (b) a ghost named without a register, which a call matches by its name; (c) no array, but `need` lines that say "there is a rank such that"; (d) a list as a value of its own in contracts, with rules for it built in.
- **Choice:** (a). To an agent it is one more region, in the form that `in` lines have already, and a call passes it like any argument. In (b) a block that works on two lists could not call one that works on one. (c) needs a solver to find the ranks, which it does not. (d) is easiest to use for lists, and no help for trees or anything else.
- **In the checker:** the registers `ghost0` to `ghost7` come after the logs of D162's ports, which were already registers that no instruction can name. So regions, calls and loops needed no new rules. New are the two forms of the `ghost` line.
- **Why it is sound:** (1) No instruction can name a ghost, and the text of a `ghost` line names nothing but a ghost to change, so what the CPU does is the same without them; `tests/ghost.rs` compares the bytes. (2) Contents of a ghost count as contents of memory, which L0 never relies on. (3) The new contents of `ghost forall` are given element by element by a value that exists, so the fact cannot be a contradiction. (4) The length of a region in memory is known to be small, because addresses are. That of a ghost is not, so it has to be the length of a region in memory too, or a small number. (5) Two results that differ only in a ghost do not count as two, but every other result has to be fixed even if the ghosts differ.
- **New assumption:** C passes no ghosts, so the `need` lines about them are assumed for every call from C. That every block called before is proven does not show them: one may give `g[0] == 1` where the next needs `g[0] == 2` (found in the review). One block that makes the calls does show them. Every report with a ghost names the assumption.
- **Names:** `ghost0` and not `g0`, because that would be taken from names that programs may use already.
- **Left out:** ghosts as results or for single numbers (a region of one element does that), elements other than `u64`, moving a ghost to another register, and `ghost` lines among the lines that mutation tests change: another proof of the same code is no wrong code.
- **Measured** (`evidence/ghosts/README.md`): the four list blocks are proven in about 7 s. Insert and remove in the middle take 3.0 ns at 10 and at 1000 nodes, as in safe Rust; with ranks in memory it was 11 and 341 ns.
- **Agent test:** passed, D170.

## D170. The agent test for ghost regions (the rules were written before its runs)

- **The rule** (D60): a feature that is there for speed stays only if tests show that everyday Tenon does not get harder for agents to write. Ron set 3.5 million tokens for this one test on 2027-01-02.
- Two versions: **old** is main with D168, **ghost** is old with D169. Models: `claude-opus-5-6` and `claude-haiku-5-5`. Every run is a fresh agent with one task, as in D152.
- **Everyday code:** passes if the prompts of all older tasks, the short reference and `tenon help` 1 to 17, `vectors`, `avx2`, `pointers` and `sha` are the same byte for byte, and if both answer every program that we have without a ghost with the same report. Then there is nothing that an agent could notice, and no runs are needed. Section 18 has one sentence more, which the tasks below cover.
- **Ghosts in use:** `list_take`, `list_put` and `list_cut` take out the first node, put one in anywhere, and take out the one after a given node. The header has the seven lines that say what a list is, as `need` and as `give`; the agent writes the rest of the contract, the code and the proof. In the old version the ranks are in memory, in the new one a ghost. Versions old and ghost, twice each, both models: 24 runs. **Passes if** no accepted run is wrong and ghost has at most one failed run more than old. Tokens and attempts are reported.
- The tasks were chosen because their solutions are proven with five Z3 seeds. A fourth, moving a node to the front, was left out before any run: two of its four other seeds gave no answer.
- The hidden cases compare `next` and the result. They do not look at the ranks, which a caller from C could not see as a ghost; what the contract says about them is proven.
- The runs stop before 3.5 million tokens, and then what is missing is written here. Order: the first run of everything, then the second. A run is repeated only if the session broke it.
- **Result, ghosts in use:** passed. 12 of 12 right before and after, with 35 submissions before and 20 after. Tokens: 11 % fewer for the larger model, 6 % fewer for the smaller. The gain is all in `list_put`, where ranks in memory have to be moved by a loop: 25 % and 23 % fewer. In `list_take` the ghost costs 6 and 7 % more, in `list_cut` 7 % fewer and 9 % more: agents read section 19 first. Every program with a ghost has the `ghost` lines that it needs and no more than four.
- **Result, everyday code:** the prompts of all older tasks, the short reference and the help pages are the same. Both versions give the same report for each of the 94 files without a ghost, to the letter.
- 1,411,111 tokens in all. One run of the smaller model on the old version made one call of another tool after its program was accepted; it counts.

## D171. The ranks of `programs/list.tn` become a ghost

- **Question:** how does the library use D169?
- **Options:** (a) the four blocks take `rank` in `ghost0`, and C no longer passes it; (b) new blocks beside the old ones; (c) keep the ranks in memory, where C could read them.
- **Choice:** (a). The file is a day old, and nobody else has used it. Ranks that C may read would have to be right in memory, which is what made inserting slow. The `need` and `give` lines say the same as before; only the registers differ. `rank_shift`, the loop that made room for a rank, is gone.
- **Price:** C has no rank to get wrong, but the `need` lines about ranks are assumed for each call from C (D169). One of them could be checked at run time before, and now cannot: that the node to be added is not in the list yet (`rank[x] == 0`). `TENON_CHECK` no longer sees a node that is added twice (found in the review).
- **Measured** (`evidence/lists/README.md`): insert and remove in the middle take 3.0 ns at 1000 nodes, before 341, in safe Rust 3.0.
- **Left:** `samples/tree_has.tn` has its limits in memory. It only searches, so they cost room and no time.

## D172. Sums of bits are compared by exact algebra, not by a solver

- **Question:** `programs/crc32.tn` works bit by bit and takes about twice the time of plain C. Code that takes eight bytes at once from small tables takes a tenth of it. Its proof says that two long sums without carry are equal, and a solver that tries cases does not find that: with 16 bits at a time it took 9 s, with 32 it ran out of steps.
- **Options:** (a) a table for one byte at a time, which Z3 proves, at about 2.5 times the time of eight bytes; (b) another wording of the sums, tried in three forms without an answer; (c) a small part of our own that knows such sums, as D148 did for remainders; (d) the instruction `pclmulqdq`, which is faster still, but is a new instruction, and its proof needs (c) or more.
- **Choice:** (c), `src/bits.rs`, about 150 lines. Each bit of a number is the sum of bits of unknowns. What is known gives equations between such sums, and a claim holds if it is a sum of them.
- **The solver still decides** whether a fact applies: an equation with a condition, such as `i < 16`, counts only if the solver shows the condition from what is known about numbers. So it does whether the element at the end of a loop is the one the code has come to.
- **Why it is sound:** each rule is one identity about bits, tried on numbers in `each_bit_is_the_sum_that_stands_for_it`. What the rules do not know stays an unknown, which can only lose a proof. `what_follows_by_bits_follows_for_the_solver` has Z3 prove every conclusion again on small numbers, from the named equations only.
- **Found before the review:** the first version lost an equation from the list of those used if two of its bits were used in one sum, so its condition was not looked at. `an_equation_used_for_two_bits_is_named` fails on that version.
- **When it is tried:** only for a claim about an element of a sequence, if `^` occurs in the facts or one step back. All other questions are the same as before: 147 of 148 reports of blocks as they are and with one line changed were the same, and the one that differs is the new program.
- **Result** (tested, one machine with four cores): `tests/programs/crc_tables.tn`, CRC-32 eight bytes at a time for any length, is proven in 5 s; before, it had no answer after 85 s. Eight wrong versions are refused.
- **Price:** one new trusted file. No new syntax, and nothing in the short reference, so there is no agent test.
- **Planted bugs:** `evidence/bits/sabotage.py`, 22 of 22 noticed, four of them only after a test was added.

## D173. A cheaper hash for the table of terms

- **Question:** every term is looked up in one table so that equal terms are one. In short checks that lookup takes up to a tenth of the time, most of it in Rust's default hash, which is made to withstand chosen input.
- **Options:** (a) leave it; (b) a crate with a faster hash, one more dependency in the trusted base; (c) a few lines of our own.
- **Choice:** (c), `Quick` in `src/term.rs`: turn, xor, multiply. The table still compares whole terms, so a poor hash can only cost time. A program made to slow the checker down could do so before, too.
- **Result** (tested, one machine): 3 to 10 % less time for a check of five programs, with the same reports.
