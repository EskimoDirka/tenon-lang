# Tenon decisions

Status: draft for v0.1, 2026-12-28. No compiler code exists. Newest decisions go at the end; a reversed decision stays, marked "replaced by".

Evidence labels: **proven** (machine-checked proof), **tested** (we ran it), **sourced** (someone else's published claim, linked), **assumed** (our judgement).

"Throwaway check" means a Python script that turned the sample programs into solver questions. It is not the compiler, has not been reviewed, and is kept only so the results can be repeated (`evidence/`). It ran on one Intel Xeon 2.1 GHz cloud machine.

## D1. Build Tenon, with an early stop point against Zero

- **Options:** (a) stop and use Zero; (b) build only contract checks on top of Zero; (c) build Tenon through milestone 4, then compare with Zero and decide.
- **Choice:** (c). Decided by Ron on 2026-12-28.
- **Why:** On 2026-12-28 Zero 0.20.0 already checks agent-written x86-64 bytes for memory bounds and proves functional contracts with a solver. Tested: it proved its own `memcpy` in about 2.4 s. Also tested: it still said `PROVED` after we deleted the line of the specification that says the bytes are copied. So the contract-strength gap is real in the closest tool; the "typed, verified assembly for agents" gap is mostly not.
- **Cost of being wrong:** milestones 1 to 4 of work.
- **Stop rule:** if at milestone 4 agents do no better in Tenon than in Zero on success or tokens, move the contract checks to Zero and stop the language.

## D2. Agents write plain text; edits are addressed by block

- **Options:** (a) plain text; (b) JSON or another structured tree; (c) edit operations on a stored program graph.
- **Choice:** (a) for content, with structured addressing: replace block X, based on version Y.
- **Why:** Sourced: models scored lower when returning code inside JSON ([aider, 2024](https://aider.chat/2024/08/14/code-in-json.html)); editing by named program unit instead of by matching text helped most models ([CodeStruct, 2026](https://arxiv.org/pdf/2604.05407)). Both studies use mostly Python, and the first uses 2024 models.
- **Against:** text needs a parser and a canonical-form check. A graph cannot be malformed.
- **Status:** assumed for Tenon. The format experiment at milestone 4 decides. Switch only if another form gains 10 points of success, or matches success with 25% fewer tokens, and the 95% interval excludes zero.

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
- **Limit:** a local tool can check that two approvals carry different agent identities. It cannot check that the agents think independently. Assumed useful; measured at milestone 2.
- **Trusted base:** a change to the instruction model, encoder or checker cannot be in the same commit as Tenon programs that depend on it. CI enforces this.

## D13. No ownership transfer in v0.1

- **Options:** (a) borrow for the length of a call only; (b) owned regions that can be passed, split and returned; (c) pointers stored in memory with full tracking.
- **Choice:** (a) now, (b) at milestone 6 with a bump allocator as its test, (c) not planned.
- **Why:** (a) is enough for parsers, crypto and hot loops, and is the smallest thing to get right.

## D14. The instruction model is tested on hardware from milestone 1

- **Options:** (a) trust the manual; (b) compare with an existing formal model; (c) run each form on a real CPU with random and edge-case inputs and compare all registers and flags.
- **Choice:** (c) as a gate for every instruction form; (b) for a second opinion before milestone 7.
- **Limit:** testing shows agreement on tried inputs, on the CPUs we have. It is not a proof.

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

## Trusted base (planned)

Instruction model, encoder, checker (parser, obligation generator, contract checks), Z3 and Bitwuzla, the loader that runs the code, the Rust compiler that builds the tool, and the CPU. Callers outside Tenon are trusted to pass valid regions.
