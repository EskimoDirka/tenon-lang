# Known gaps

Everything we know Tenon does not do, cannot promise, or has not tested, from milestones 1 to 4. Each gap has the milestone that fixes it, or the reason it is accepted. DECISIONS.md has the detail behind each number (D...).

**Rule:** a change that finds or leaves a gap adds it here in the same pull request. A fix moves its line to "Closed", with the test that shows it. Before a milestone is called done, every gap planned for it is closed or moved, with the reason. Milestone 4 moved what it left open to milestone 5; the reasons are in D48.

## Could let something wrong through

| Gap | Plan |
|---|---|
| Whoever holds the issuer key can certify two names for one agent, and an agent can hand its key to another (D33) | Accepted: some root of trust is needed. Ron chose the project chat's Claude, which starts the threads and writes no Tenon code |
| If the issuer's machine is reset, its key is lost (D33) | 5, first: before a real routine is approved. A way to name a new issuer without starting the logs again |
| Agents on one machine can read each other's key files (D33) | Accepted, with a rule: one key per machine or session, never per helper agent |
| `tenon.trust` can be replaced together with a new log. Reports then show a different `issuer`, but no tool compares it (D33) | 5, first: before a real routine is approved. CI compares the issuer and the logs with `main` |
| Nobody knows who wrote headers that were in a file before its log began (D27) | 5, first: before a real routine is approved. With the comparison above, files on `main` must have a log |
| Two agents can agree on a bad contract, or share a blind spot (D12) | 5: a different model as challenger, measured on the real routines. Never fully closed |
| A precise contract can ask for the wrong thing (D11) | 5: task examples as well as challengers, as the benchmark does already (examples and hidden cases). Never fully closed |
| `loose` may free more than the code needs (D26) | 5: warn when the block still passes with the line removed |
| One solver decides L2 (D10) | 5, first: before a real routine is approved. `build` asks a second solver. It was planned for before the comparison with Zero and was not done, so L2 there rests on Z3 alone; the hidden cases found no accepted run that was wrong |
| The instruction model was tested on one CPU type (D14) | 5: run the hardware tests on an AMD machine too |
| Term rewriting is tested on random terms, not proven (D18) | 7 |
| The encoder is tested, not proven (D9) | 7 |
| The commit rule does not see programs inside SPEC.md or tests (D30) | Accepted: they are examples, and nothing depends on them |
| The commit rule separates commits, not people: one agent can write both (D30) | 5, first: before a real routine is approved. Trusted code needs a signed review by another agent |

## Limits what Tenon can do

| Gap | Plan |
|---|---|
| A callee's `forall` may not be used at a place the caller needs, mostly when they see the bytes in different sizes (D35). A correct program is then refused | 5, if real routines hit it |
| A contract with a running total or a recurrence is not shown to allow one result: that needs induction | 5, if real routines hit it |
| Contracts cannot say "some element", sum or fold a buffer, or use XOR, bit operations, division or remainder. So checksums, and "the buffers differ", cannot be specified | 5: decide which to add, from real routines |
| A block write into a ring buffer that wraps around was not proven in six formulations; the solver ran out of its budget | 5 |
| A contract that fixes a position through new values, such as `forall i in r + 1..len + 1: a[i] > v`, is not shown to allow one result, although the same rule with `old a[i]` is (D44) | Accepted for now: the error says so |
| A move between overlapping ranges was not proven: the solver ran out of its budget in every form, also with one direction only | 5 |
| A result returned through memory (`at[0]`, `size[0]`) beside a changed buffer was not shown to allow one result | 5: until then, return results in registers |
| Inserting into a sorted array of 64-bit elements runs out of solver budget in the one-result proof. With bytes it takes 6 s | 5 |
| A region may be 2^64 - 1 bytes long in a proof, though no memory is that large. A routine that returns an end index, or `MAX` for "not found", is then refused: 12 refusals in the full comparison (D45) | 5: assume that no region is longer than 2^47 bytes, which every x86-64 caller meets, and list it as an assumption. A change to trusted code, with its own review |
| Copying out of a ring buffer took 19 refusals with `E-UNKNOWN`; the smaller model failed 2 of 3 (D45) | 5: with the ring buffer gap above |
| A right contract with `forall i in 0..r` is refused with `E-INTERNAL` when `r` can be `MAX`: the test runner cannot walk through that many values and calls the line undefined (D47). Nothing unsafe gets through | 5: count such a line as not tested, in place of undefined. A change to trusted code, with its own review |
| No recursion (D36), no local arrays or arguments on the stack (D37) | Not planned for v0.1: pass scratch space as a region |
| `tenon run` and `tenon list` work on one file; code cannot be called from C yet | 5 |
| Each way into a loop is followed on its own, so work grows with the number of paths (D19) | 5, if real routines hit the limit |
| A register known on only one possible path counts as junk (D20) | Accepted: set the register first |
| No allocators or ownership transfer (D13) | 6 |
| No overlapping copies or linked structures (D4) | Not planned for v0.1 |
| No vector instructions, so no competitive bulk copy or crypto speed (D8) | After the core is stable |
| No check that timing is independent of secrets (D32) | 5, before any crypto routine |

## Not measured well enough

| Gap | Plan |
|---|---|
| Tenon and Zero were too close to rank on success when Zero proves only memory safety: 45 and 42 of 48 (D45) | Accepted: measured on eight tasks that Tenon was not tuned on. Larger tasks come with the real routines |
| Error reports do not always lead to a repair: of 18 full-comparison runs refused at first, 11 were right within two more tries, 4 within five, and 3 never (D45) | 5: the ring buffer and end-index gaps above, which caused most of the refusals |
| Reading cost was measured with one agent per model and language, and writing is estimated from characters (D43) | 5, if tokens are compared again: exact counts with `bench/run.py` |
| The tasks leave out what Tenon cannot specify, such as checksums, which favours Tenon (D42, D45) | 5: the checksum routine decides what contracts must be able to say |
| Every benchmark counted tokens as one total per agent, without input, output or price | 5, if tokens are compared again: use `bench/run.py` where the command line can sign in |
| Planted wrong contracts were short, and we chose the faults | 5: longer contracts, faults chosen by another agent |
| Benchmark agents had a shell and the session's tools. Commands were recorded, not blocked (D41, D45) | 5, if agents are measured again: `bench/run.py` gives an agent only the benchmark tools |
| Fresh agents changed a program with calls (4 of 4 right), but none has written one from nothing, and only one used `known` (D39, D43) | 5: the real routines call each other |
| Speed was measured on small blocks on one machine (D10, D31) | 5: under 1 second on real routines |
| `same` in the mutation report means no difference was seen, not that there is none (D24) | Accepted: the strength proof covers it when it succeeds |
| Zero's prover was tried by agents once per task and model, with a guide by us; we could not prove two of the tasks either (D46) | Accepted for the decision on Zero. Repeat when Zero's prover leaves its experimental state |
| Tenon's and Zero's references in the full comparison were both written by us, after the pilots showed how much their length matters (D43, D45) | Accepted: both got the same care, and both are in the repository |
| The four pilot tasks used to shorten Tenon's reference are Tenon's own choice, so it may fit some kinds of task better (D44) | Partly met by eight new tasks (D45) |
| The formats were compared on programs of one block. A stored graph may save more on large programs (D47) | 5: measure again on the first real routines |
| Agents sometimes call a session tool after they finish: about ten haiku runs, mostly a refused message (D45) | 5: `bench/run.py`, which offers only the benchmark's tools |

## Closed

| Gap | Closed by |
|---|---|
| `forall i in pos..len: buf[i + 1] == old buf[i]` was not shown to allow one result | D44. Test: `shifted_elements_count_as_fixed` |
| Proven code in another spelling had to be sent again in full (6 of 13 refusals in the second pilot) | `tenon fmt` (D44). Test: `another_spelling_is_rewritten_not_refused` |
| A loop fact with a subtraction used up the solver's budget beside facts about memory | D44. Test: `numbers_are_decided_without_memory` |
| The checker could crash instead of reporting an error, because a stored solver answer lacked its values | Test: `numbers_are_still_checked_beside_memory` |
| Zero was measured without its experimental prover (D42) | The 16 runs of D46 |
| Mutation testing missed the weak copy contract | One-result proof (D11), then changed results (D24). Test: `weak_copy_contract_is_refused` |
| Trusted code and programs could change in one commit (D12) | `tools/check-commits.py` (D30). Test: `tests/check-commits.sh` |
| One agent could approve its own contract change under a second name (D27) | Signed logs (D33). Test: `a_second_name_does_not_help` |
| No issuer key existed, so nothing could be approved (D33) | `programs/tenon.trust`. Test: `programs_have_an_issuer` |
| A new program in a linked folder could start with an unsigned log, which was then refused | Test: `linked_folders_have_one_issuer` |
| A proven block without approval claimed L1 although its tests had not finished | Test: `long_loops_can_still_be_proven` |
| An approver could not see the first block of a new file | Test: `loose_is_strong_only_with_approval` |
| 31 instructions, calls and stack use were missing (D8) | Tests: `accepted`, `rejected`, `accepted_mutants_never_misbehave` in `tests/calls.rs`; every form in `tests/hardware.rs` and `tests/encoder.rs` |
| `E-STALE-DEP` was never raised | Test: `edits_look_at_calls` |
| `tenon check` ran blocks one at a time and could not be limited to some of them (D31) | D40. Tests: `parallel_checks_repeat`, `a_partial_check_says_so` |
