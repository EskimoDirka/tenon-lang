# Known gaps

Everything we know Tenon does not do, cannot promise, or has not tested, from milestones 1 to 5. Each gap has the milestone that fixes it, or the reason it is accepted. DECISIONS.md has the detail behind each number (D...).

**Rule:** a change that finds or leaves a gap adds it here in the same pull request. A fix moves its line to "Closed", with the test that shows it. Before a milestone is called done, every gap planned for it is closed or moved, with the reason. Milestone 4 moved what it left open to milestone 5; the reasons are in D48.

## Routine merges

- D122 tests the merge request with simulated GitHub responses. A real merge
  through the installed helper still needs verification after independent review.
  Missing GitHub metadata blocks automation.
  GitHub checks the head atomically and enforces its branch rules, but an API
  client cannot freeze check reruns, PR metadata or administrator settings.
  Keep policy changes separate and stop automation during ruleset maintenance.
- Dry run tried against live GitHub on 2026-12-31. PR 43 was refused while its
  checks ran and with another head, and accepted once all seven were green:
  each check and run named exactly that PR, and the run names were as expected.
  Merged PR 42 was refused. Only reads were sent, `--merge` was not tried.
  The helper calls `/usr/bin/gh` with a cleared environment. The cloud machine
  has neither that path nor a login there, so the trial replaced how `gh` is
  started. Not tried: the unchanged program with a normal login.

## Could let something wrong through

| Gap | Plan |
|---|---|
| What a trusted block takes for granted about a device is not checked by anything but the agent who approves it (D162). That includes the order of writes to different ports, which the contract does not say, and that a port without a device answers with ones, so that a missing serial port looks ready | Accepted: the blocks are few and short, each report repeats what they assume, and a test on an emulated PC compares the bytes |
| With more than 2^56 tries or bytes, the contract of a block that uses a port says nothing, and a C caller without `TENON_CHECK` is not told (D162) | Accepted: it is the limit for regions, and counting that far takes years |
| Whoever holds the issuer key can certify two names for one agent, and an agent can hand its key to another (D33). Reduced by D93: `tenon key issue` refuses a second name or key, a log takes one key under one name only, and CI compares all logs. An agent that makes two keys and gets a name for each is still not noticed | Accepted: some root of trust is needed. Since 2026-12-29 the key lives on Ron's own computer and is used only in sessions that Ron allows (D108) |
| Agents that run as one user on one machine can read each other's key files (D33). For other users, a key file that they may read is refused (D93) | Accepted, with a rule: one key per machine or session, never per helper agent |
| Two agents can agree on a bad contract, or share a blind spot (D12) | Never fully closed. The three routines were attacked by two models, one of them not the author's (`evidence/milestone5/`). Both are from one maker |
| A precise contract can ask for the wrong thing (D11) | Never fully closed. Each real routine is compared with other code that does the same (`tests/routines.c`) |
| `loose` may free more than the code needs (D26). A line that frees nothing is refused (D94), but if the code always leaves the freed bytes alone, nobody says so | The approver judges it. The mutation report shows an example of what the line lets through |
| If the issuer's key is stolen, not lost, its holder can sign lines that look older than the new issuer (D51). In CI they no longer count: new lines need the current issuer, also in a new log (D93). Outside this repository, whoever takes over a log has to compare it with an older copy | Accepted |
| CI knows who approved a trusted change, but not who wrote each commit; all agents here use one GitHub account (D51) | Accepted: the proposer signs for the whole change |
| Both solvers get the same question from us, so a mistake in our translation passes both (D49). Reduced by D92: about 20,000 states that real runs pass through are compared with what the checker believes there. That tests our reading of instructions, calls and loops; it proves nothing, and it does not test whether the checker asks about everything it should | 7. For the second half: native runs, planted faults, and the review of trusted code |
| C callers are not checked by the tool: a wrong length or a `need` that does not hold is up to them (D49). Reduced by D104: with `TENON_CHECK` the header checks most of it at each call, when the C program runs. Not whether memory is mapped, long enough or still alive, nor `need` lines with wide numbers | Accepted: a tool that proves C code would be another project. Callers written in Tenon are proven |
| Term rewriting: the solver has proven about 18,000 rewrites and 7,000 reads of memory, which meet every rule for the shapes and constants we listed (D92). Other constants, and folding of two constants, are only tested, on random terms (D18) | Accepted: a rule that holds for the listed constants and fails for others would have to depend on the constant itself |
| The encoder is tested, not proven (D9). Since D93 a decoder that shares nothing with it reads back every block before `build` writes it. What stays: the same mistake in both, and in the two decoders and the CPUs they were tested against | 7 |
| The commit rule does not see programs inside SPEC.md or tests (D30) | Accepted: they are examples, and nothing depends on them |
| GitHub knows a required check by its name only. Whoever may push to this repository can start a workflow of their own with a job called `trust`, also from a branch that a second pull request aims at. Which of two results GitHub then believes is not documented, and not tried (D123). A pull request from a fork can bring such a job in `test.yml` too, and there the real `trust` job does not run at all (D86), so the only `trust` check could be the false one | Only the owner's account can push and merge. **For a pull request from another account, another agent must run `tools/check-trust.py` with the script and program of `main` before anybody merges it (D86), whatever its checks say.** For one from here, the real check stands there in red, the merge helper of D122 refuses two checks of one name, and the run on `main` after a merge judges the change again. GitHub offers required workflows, which would close this, only to organizations |

## Limits what Tenon can do

| Gap | Plan |
|---|---|
| The only device is the first serial port of a PC, and only without interrupts (D162) | A second device needs a new decision by Ron about what may be trusted |
| A block that calls a driver several times is refused with `E-CALL` unless the driver's own `give` says, on a line of its own, how many bytes it passed at most, such as `give sent <= 1`. L0 proves that bound for every driver, but callers are not told (D162) | Tell callers by themselves, when the checker is next changed |
| The serial driver only sends. Receiving was left out, because it would need a rule for bytes that are lost when nobody reads in time | When a program needs input |
| A callee's promise about all elements is used at the places that the claim and the code name, also when the two see the memory in elements of different size (D103). A claim that needs it anywhere else is refused, although it is true | When a real routine hits it: a step of the caller that reads the place is enough |
| The table of all headers of a request, with every rule about each line, is too much for one contract: the check for one result gave no answer in 100 s (D132) | Return one line for each call, as the HTTP parser does, or say where entries start by the bytes before them. Simple lists work since D132 |
| Elements that build on those after them, from the last to the first, are refused as not proven (D132) | When a real routine works that way |
| Once an online test machine refused to start a process, and the cause is not known (D129) | The runner now waits and tries again, and names the reason if that does not help. Look at it again if a check ever ends with "fork failed: ..." |
| The limit for a solver is 120 s of its own processor time, since Bitwuzla has no step budget (D135). A question near that limit could be answered on one machine and not on a slower one; the slowest so far takes 10 s. It can only refuse, never accept, and the message says so | A step budget, if a later Bitwuzla has one |
| Parameters in `def` do no harm (D152: 12 of 12 programs right with and without them), but they saved no tokens either. That they make longer contracts better is assumed, not measured (D130) | Accepted. The HTTP and ChaCha20 contracts use them |
| No instruction compares bytes for smaller or larger 16 at a time, and there are no constant tables (D128) | When a routine needs more speed: the HTTP parser is about as fast as `httparse` without them |
| Reading the head of a request takes three calls: empty lines, request line, headers (D139). Their order is up to the caller; each is proven. A Tenon block that makes all three calls has no complete contract, because a sequence can start only at a value known on entry, not at the end of the request line | When a program needs it: put the request line into the same contract, or let sequences start at a result |
| `Host` between `[` and `]` may be any hexadecimal digits, colons and dots, and the form `[v1.x]` is refused (D139) | When a server uses the address: it has to read the address itself then, which finds the rest |
| `http_headers` takes 22 to 29 s to check, before D141 and D142 73 to 96 s, and a wrong edit of it up to 1 minute | No single cause is left: about 400 claims, and for a wrong edit up to 12 repairs. Next would be fewer claims for each path |
| A contract with several results in memory that build on each other and a `seq` can run out of budget with some solver seeds (D131) | Split it: places in one block, the number in another |
| A claim can stay in `undecided` although it is false too, and then the next check reports it (D155) | Accepted: the block is refused either way, and the shown mistake comes at once |
| Wrong lines about a cipher's state take 5 to 50 s to refuse when the code is right, wrong code about 2 s (D144) | When a second cipher shows which questions to leave out |
| Without AVX2, ChaCha20 takes 2.8 to 3.2 times as long as the best Rust crate with it, and about as long as the crate's plain version. With AVX2 both take the same time from 1 KB on (D167) | The SSE2 version would be a third one to keep. When somebody needs it |
| `programs/chacha20.tn` as a whole takes 150 s to check, before D167 85 s: `chacha20_rounds_avx2`, `chacha20_four_near`, `aead_tag` and `xor_four` alone 25 to 40 s each, seal and open over 20 s. A wrong line in seal or open is refused in 3 to 8 s, or in about 20 s together with a proven repair (D155), before up to 45 s | Change one block at a time: only that one and its callers are checked again |
| A wrong last step after a long remainder, such as adding 4 instead of 5 before the final comparison, is refused as `E-UNKNOWN` without an example: it is wrong only for numbers next to 2^130, which no test run draws (D148) | When an agent is seen to lose time with it |
| A caller's sum counts as its callee's only if both steps are written alike: the same additions and products in the same order, a masked key in the same halves. Else the claim is `E-UNKNOWN` (D149) | When an agent is seen to lose time with it. SPEC.md says to write the step as the callee does |
| Remainders by other numbers than 2^k and 2^k - c with a small c, such as the prime of P-256 or the group order of Ed25519, cannot be written (D147) | When a routine needs one: the algebra does not depend on the form of P, but the working out of a remainder does |
| A sequence with a dense index, 16 places for each block of key stream, was not provable, so blocks lie 1024 places apart (D146) | Accepted: it costs only a longer index in the contract |
| The bits of a place must be said in a way that the checker settles: `if start(e) & 32 == 0 then 0 else 1` in the contract of `chacha20_block` is proven in seconds, the shorter `(e - 16 >> 5) & 1` not in minutes (D146) | When a second cipher needs it: known bits of a shifted number |
| The variable of a `live` line counts as a name that the block needs. If a set that it uses has a `def` of that name, the block is refused as having two things of one name (D159) | When it happens: choose another variable |
| With the SHA instructions `sha256_sha` takes 1.04 to 1.09 times as long as Rust from 256 bytes on, and 0.98 to 1.07 times up to 64 (D165) | Accepted. Most of what is left is the state, which goes through memory between two blocks, 3 % on long messages: a contract and a loop forget `xmm` registers. When a second routine loses time with it: `inv` lines that can name them, which needs an agent test |
| A block that writes into a part of a region which its contract also follows step by step can be too much for the solver: `sha256_first_sha` was proven in half a minute once the table of constants was a region of its own, and not in 6 with the table inside `work` (D165) | The caller can pass two parts of one region as two regions. When an agent is seen to lose time with it: a line about it in SPEC.md |
| A caller whose callee has a sequence that is worked out from another sequence may need a hint: `sha256_step_sha` has four lines `give work[0] == near[0] => ...`, and without them those claims stay `E-UNKNOWN`. Its check takes 2 minutes (D163) | When a second routine needs such a hint: find out why the two sequences are not matched |
| The order of `give` lines can decide whether a long block is proven: with the schedule before the rounds `sha256_turn_sha` takes half a minute, the other way round there was no answer after 5 (D163) | When an agent is seen to lose time with it. Each line may use the ones above it, so put first what the others are worked out from |
| A contract line cannot name an `xmm` register. So a block passes its state to another one through memory, and a block for SHA-256 reads the 64 constants from there (D158) | When a routine loses much time with it |
| A block names one CPU feature, `cpu avx2` or `cpu sha`, never both (D158) | When a routine needs both |
| There is no constant data, so a table is written into memory by code (D157). For 64 numbers that takes at most 25 to 30 ns per call | When a routine needs a larger table |
| A mistake in the rounds of SHA-256 that is wrong only for one of 2^32 numbers is refused as `E-UNKNOWN` after about 5 minutes, without an example (D156) | When an agent is seen to lose time with it. Mistakes that a test run shows take 2 to 50 s |
| Contracts have no rotation. `(x & 0xffffffff) * 0x100000001 >> 32 - m & 0xffffffff` says it, and the checker knows this form (D144) | A word for it if agents get it wrong in a test |
| An element of a sequence more than 8 steps on is not worked out (D53). A `forall` about all elements between is, by induction (D138), if it follows from the elements just before | Accepted: say what holds all along the way |
| `exists` stands alone on a line or after `=>`, not under a `forall` and with no `forall` inside. The solver finds the element only among the indices that the code used (D97) | Accepted: both cover the uses we know, "the buffers differ" and "a zero is there". Deeper nesting is where solvers stop giving answers |
| `div` takes 64-bit numbers with `rdx` = 0, so it cannot divide a longer number, and contracts have no division of wide numbers (D99). Dividing by a constant through a multiplication, as compilers do, is not proven: neither solver manages it in 40 s | When a routine needs one of them |
| Contracts with products of very wide numbers can run for minutes without an answer: `a[0..32] * a[0..32]` compared with one element had none after 100 s, and one solver process took 7.8 GB (D136). The result is "unknown", never a pass | When a routine needs products of more than 8 elements, or a memory limit for the solvers |
| Three `forall`s in one line on 16 elements: a weak contract may be reported without its two results (D137) | When it comes up: try the first few places again if all places give nothing |
| No `<<` in contracts (D53) | Not planned: shifts in code are by constants, so `x * 8` says it, and one form is enough |
| Ring buffers are proven in several forms, not in all (D56, D103). Of 36 earlier attempts by agents to read from one, 2 still run out of budget, 7 before. Writing is proven in two forms, one by index into the buffer and one by index into the source (`ring_write_by_source.tn`); a form with a choice inside the index is not. Proofs take 3 to 25 s | Faster questions, with the hard blocks below |
| A contract that fixes a position through new values, such as `forall i in r + 1..len + 1: a[i] > v`, is not shown to allow one result, although the same rule with `old a[i]` is (D44) | Accepted for now: the error says so |
| No recursion (D36), no local arrays or arguments on the stack (D37) | Not planned for v0.1: pass scratch space as a region |
| A right but hard block takes 5 to 12 s to check, and a wrong one up to 14 s in what we measured, before D79 and D80 up to 40 s (D52, D57, D77) | 6. The three real routines take under 1 s |
| Each way into a loop is followed on its own, so work grows with the number of paths (D19) | 6, if real routines hit the limit |
| A register known on only one possible path counts as junk (D20) | Accepted: set the register first |
| A pointer kept from before `free` leads to the new owner's memory once the same block is handed out again, and the `live` line is true there (D91). Only `give` lines about contents can notice | Accepted for now: owned pieces (D87 c) when real code needs them |
| A `live` line reads bookkeeping that the caller holds too, so code that writes the bookkeeping itself can make the line true (D91). C code is only told in the header's comment | Accepted: such code must show it in its own `give` lines |
| A piece of memory from an allocator is still part of the whole region (D87). A loop that writes one piece must say in `inv` what stays the same in the others, or call a block for it | Accepted for now: owned pieces when real code needs them. The measure is a caller with five or more pieces |
| `arena_alloc` and the pool take the heap itself, so a heap with secrets in it cannot be passed to them, and a pointer would count as secret (D87) | When crypto code needs an allocator |
| `heap_alloc` looks for room from the start of the heap each time. With 1000 blocks in use, taking one and giving one back takes about 0.45 µs, `malloc` 15 ns. Next to the same method in plain Rust it takes 0.65 to 1.6 times as long (D96, one Intel CPU) | Lists of free blocks by size, when a program needs many blocks |
| `exists` cannot say "there is a block of `n` free units", since that needs a `forall` inside. So `heap_alloc` says what it finds with a sequence, and a caller who must know the exact place has to name each byte of `map` that it relies on (D96, D97) | When a second program needs it |
| No overlapping copies (D4) | Not planned for v0.1 |
| A rank may not reach 2^64 - 1, so `list_push` and `list_insert_after` need that as a condition, and a caller who adds in a loop has to show it (D168, D169) | True for 2^64 additions, but not proven from the contract alone. Needs a number of nodes that the proof counts |
| A block cannot hand a ghost on in another register, so one that has two lists can use blocks for one list only on the one in `ghost0` (D169) | A `ghost` line that swaps two. When a program needs it |
| The mutation test leaves out a changed copy of the code if a `ghost` line in it has no meaning, for instance because the changed code leads its index out of range. Such a copy counts as neither caught nor missed (D169) | Seen by reading the code, not tested. At L2 the check that every result is fixed still finds weak contracts |
| What makes a list a list is seven lines in each header, and seven more where it changes (D168), since a `def` cannot have a `forall` | A name for a group of lines |
| With the fields of a node side by side in one array, removing a node from a list was not proven (D168) | Separate arrays, as SPEC.md section 18 says |
| A table of more than 256 elements that `need` lines describe is `E-UNKNOWN`: no input that fits is looked for (D172). So a checksum takes 4 bits at a time from 16 small tables, not 8 bits from 8 large ones, which would be about a third faster | When a routine needs it: a higher limit, if finding an input stays quick |
| Sums of bits are compared only for one element of a sequence, with at most eight steps, and not with products of two unknown bits, as in AES or GHASH (D172) | When a routine needs it |
| Test runs rarely draw a whole list at random: 10 inputs fit `list_has` (D168) | The proof does not need them. When an agent is seen to lose time without an example |
| Without AVX2, long searches take 2.5 to 3.6 times as long as the best Rust functions on Intel and 2.5 to 5.9 times on AMD, which use 32-byte registers. With `programs/bytes_avx2.tn` it is 0.9 to 1.2 times for a byte and 1.0 to 1.5 times for a comparison (D112, Intel). At 16 KiB on [AMD](evidence/speed/README.md#avx2-on-amd-2026-12-30-utc) the ratios are 1.33–1.76 and 1.00–1.58 respectively | AVX2 implemented for both. Revisit alignment if long searches matter to a caller. `find_crlf` and `insert_byte` with 32-byte registers: when a program needs them |
| Copies and fills of about 500 to 2500 bytes take up to 1.8 times as long as in Rust with 32-byte registers, and up to 2.5 times without (D84, D112). At 16 KB they are equal on the Intel and the AMD CPU we measured | Alignment matters below the AVX2 cutoff. At 2000 bytes on the Ryzen 5 7600X both versions use `rep` and fill takes 1.42–1.58 times as long as Rust. Measure the cutoff again before changing it |
| Eight or more `rep` copies in a row, each reading what the one before wrote, are slow to prove: 2 s for 8 and 15 s for 9. The time goes to the solver | Accepted: write the copies as a loop, which is proven in 0.3 s (D74) |
| A mistake in a long computation that no test run meets, such as a wrong round of SHA-256 for one of 2^32 numbers, is not accepted, but the answer can take 3 to 19 minutes, and for 4 of 12 such versions of `sha256_block_sha` (`tests/programs/sha_block.tn`) there was none after 15 (D156, D158) | Found in review. Accepted for now: a mistake that a run meets is refused in seconds. When it comes up often, give up as soon as one middle result of the claim has no partner |
| A block cannot see how a pointer is aligned, which wide copies need for full speed: up to 1.6 times slower at 1000 bytes if the destination is not at a multiple of 32 (D70, D112) | When a program needs it: the caller could state the alignment in the header, or a block could learn the lowest bits of an address |
| Writing 24 or more bytes on each pass is proven only without gaps between them (D67) | When a routine leaves gaps |
| After `tenon serve` has seen a block, 5 of 19 edits of ordinary hard blocks still took 1.1 to 5.1 s, because an edit near the start changes most questions. Of 16 edits of vector code, 11 now take 1.0 s or less, the others 1.5 to 10.2 s. The first check of a block is not faster (D81) | Later, when a real routine needs it. Of 180 edits of ordinary programs, 146 take less than 1 s. One solver process for many questions of the server would make that 149 and was not adopted (D125). Most others have their verdict within 1 s and then look for repairs; looking less loses some (D126). Asking about each loaded byte with few facts first was tried and made checks 37 to 51 % slower |
| The first check of the library's `insert_byte` takes 40 to 60 s and of `reverse_bytes` 15 to 25 s, and so may an edit of them (D100) | Not planned: they are finished routines, and calling them costs nothing extra |
| A missing AVX2 search offset still takes about 3.5 s to reject on Ryzen (D118). Correct searches and comparisons take about 4 s each. The original D112 failures have no saved inputs | Accepted for now. D124 measured where the time goes: mostly the solver, a third of it reading text that repeats. Shorter text would save 20 to 25 % of two routines |
| Refusing wrong code that copies or fills 64 or 128 bytes per pass takes 2 to 55 s in what we measured, before D124 up to 200 s (D77, D90, D106). A search with a wrong jump took 66 s | Faster questions, with the hard blocks. Repairs are compared with a small budget since D124 |
| A repair is not found if it needs more than 3 million solver steps for a question and the block itself ran out of the whole budget, or if another edit was left open before it (D124). Not seen in 384 programs | Accepted: `repairs` never claims to be complete |
| `secret` rests on the CPU: newer Intel CPUs promise equal timing only in a mode that the operating system sets, and speculation and power use are not covered. All instructions that may touch a secret are on Intel's list, read on 2026-12-29 (D95). AMD publishes no such list that we could find | Accepted, and in every report that relies on it. Compare again when Intel changes its list |
| `wipe` does not cover regions: a scratch region may keep secrets, and only `give` can say what it holds at the end. Nor does it cover what the operating system copies when it interrupts a block (D95) | Accepted: `give forall i in 0..n: tmp[i] == 0` says it for a region |

## Not measured well enough

| Gap | Plan |
|---|---|
| The serial driver ran on an emulated PC (QEMU), never on a real serial port. `in` and `out` were not compared with the model on a real CPU by our tests, since a program needs special rights for them. The reviewer ran 19 random drivers on a real CPU with each of the two caught by a signal handler, and all 2,280 runs kept their contracts (D162) | When a machine with a serial port is at hand |
| GitHub picks the CPU of each online run, so one change may be tested on Intel only or AMD only (D14) | Accepted: over many runs both come up, and each log names its CPU |
| Tenon and Zero were too close to rank on success when Zero proves only memory safety: 45 and 42 of 48 (D45) | Accepted: measured on eight tasks that Tenon was not tuned on. Larger tasks come with the real routines |
| Error reports do not always lead to a repair: of 18 full-comparison runs refused at first, 11 were right within two more tries, 4 within five, and 3 never (D45). Of 11 such runs in December's second test all became right, 8 within two more tries, the slowest after 6 (D109) | Reduced: two of the three slow ones met a refusal of a true line, which D109 mends for simple loops. Again when agents are next measured |
| Reading cost was measured with one agent per model and language, and writing is estimated from characters (D43) | 6, if tokens are compared again: exact counts with `bench/run.py` |
| Every benchmark counted tokens as one total per agent, without input, output or price | 6, if tokens are compared again: use `bench/run.py` where the command line can sign in |
| Six agents found all 24 planted faults in contracts of up to 20 lines, mostly by reading (D109). Each fault was one changed line in a contract that was right before, and the agents knew that there may be faults. Whether they notice what an author never thought of is not measured | Accepted: such faults cannot be planted. Real routines are also compared with other code (`tests/routines.c`) |
| Benchmark agents had a shell and the session's tools. Commands were recorded, not blocked (D41, D45) | 6, if agents are measured again: `bench/run.py` gives an agent only the benchmark tools |
| Agents have written programs with calls from nothing and repaired one (16 of 16 right, D109), but in all agent tests only one used `known` (D39, D43) | Accepted: they got there without it |
| A wrong edit of `parse_u64` is answered after 2 to 4 s, and one after 9 s, not under 1 (D57, `evidence/milestone5/`). Each counterexample takes the solver half a second. Speed was measured on one machine | 6: cheaper questions for claims that turn out false |
| `same` in the mutation report means no difference was seen, not that there is none (D24) | Accepted: the strength proof covers it when it succeeds |
| Zero's prover was tried by agents once per task and model, with a guide by us; we could not prove two of the tasks either (D46) | Accepted for the decision on Zero. Repeat when Zero's prover leaves its experimental state |
| Tenon's and Zero's references in the full comparison were both written by us, after the pilots showed how much their length matters (D43, D45) | Accepted: both got the same care, and both are in the repository |
| The four pilot tasks used to shorten Tenon's reference are Tenon's own choice, so it may fit some kinds of task better (D44) | Partly met by eight new tasks (D45) |
| The formats were compared on programs of one block. A stored graph may save more on large programs (D47) | 6: measure again on the first real routines |
| Agents sometimes call a session tool after they finish: about ten haiku runs, mostly a refused message (D45) | 6: `bench/run.py`, which offers only the benchmark's tools |

## Closed

| Gap | Closed by |
|---|---|
| The ranks of `programs/list.tn` were in memory (D168), so inserting in the middle took 38 to 55 µs with 100,000 nodes, in Rust 3 to 4 ns | D171, a ghost region (D169): 0.98 to 1.00 of Rust's time, `evidence/lists/README.md`. Tests: `tests/list.rs`, `c_uses_a_list_without_ranks` |
| A condition that is said of several things had to be written out each time | D130, `def name(x) = ...`. Test: `a_use_means_its_text` |
| A contract line with 25 or more `+`, `-`, `*` in one sum took minutes or never ended, and so did a chain of `def`s that each use the one before twice | D130. Tests: `long_sums_are_read_at_once`, `a_line_has_a_largest_size` |
| The rule for how long the body of an HTTP request is was up to the caller, and so was finding every header that matters for it | D134, then `http_headers` (D139), which also checks the value of `Host`. Tests: `mistakes_in_the_headers_are_refused`, `heads` in `tests/http.c` |
| A contract in which each element of a region builds on the ones before it, for any length, was refused | D132, by induction. Test: `a_list_of_any_length_must_be_fixed` |
| A contract with several results in memory, each defined by the one before, was refused with `E-UNKNOWN` | D127, for regions of up to 16 elements. Test: `elements_that_build_on_each_other_are_fixed` |
| The online check for signed reviews took its judge from the branch that a pull request aims at. A planted branch with a judge that accepts everything gave a green check, which by GitHub's rules stays when the pull request is aimed at `main` later (D51, D86). It took the right to push. Replayed, not tried on GitHub | D123: `main` is always the judge, and no other aim passes. Test: `tests/trust-job.py` |
| An unfinished boundary case was counted as a mandatory small input after the first D118 correction | D118. Test `search_probe_can_be_unfinished` retains L2 on a proven loop |
| Solver proposals could move a boundary test past the unfinished-run cutoff in the first D118 proposal | D118 correction. Test `search_before_unfinished_draws` with seed 5 |
| AVX2 searches skipped a byte or loaded the wrong vector without a failed test. Both took about six seconds to reject | D118. Test `avx2_search_boundary_faults` shows both wrong returns and invariant failures |
| A faulty AVX2 mask passed all 227 tests and took about 14 s to reject | D117. Test `missing_avx2_comparison_operand` exposes all four omissions with concrete differences |
| Two faulty AVX2 stores exhausted the invariant proof budget despite a failing return | D116. Test `wide_store_counterexamples` shows the invariant failures and checks the repairs |
| No agent that knew only the reference had written code with `ptr` (D87) | D109: 16 of 16 right, with an arena and a pool, two of them after 4 and 7 tries |
| A true `give` line about `d[i]` was refused, with a wrong example, when the loop's `inv` said `forall i in 0..n: d[p + i] == 1` | D109, for simple loops. Harder ones are still refused, and the message now says how to write the line. Test: `elements_counted_from_elsewhere` |
| With `TENON_CHECK`, a name such as `stderr` or `abort` in a contract hid what the default `TENON_FAIL` uses (D104) | `c_name` renames them. Test: `c_callers_can_be_checked` |
| A pull request could be merged although the check for signed reviews failed or was removed (D51) | GitHub refuses it since 2026-12-29: a rule for `main` requires the checks `trust` and `commits`, with no exceptions. It is switched off for the one merge that brings a new issuer key, where `trust` fails on purpose |
| `need` lines that fix the contents of a table were refused with `E-UNKNOWN`, because no input to try them on was found (D91) | The solver names up to ten (D105), for tables of up to 256 elements. Test: `tables_with_given_contents` |
| Inserting into a sorted array of 64-bit elements ran out of solver budget (D56) | D103, in about 1 s. Test: `a_sorted_insert_is_proven_for_every_element_size` |
| A callee that sees the caller's memory in smaller elements was refused (D35) | D103. Test: `promises_about_bytes_are_used_for_whole_elements` |
| A block that calls `pool_alloc` and then `pool_free` could not show that `link` is as before (D91) | D103, in 0.3 s. Test: `a_block_taken_and_given_back_leaves_no_trace` |
| Writing 24 or more bytes on each pass was proven for regions of bytes only (D67) | D89, D103. Test: `several_words_are_moved_and_compared_on_each_pass` |
| Comparing 16 or more bytes on each pass with 8-byte loads ran out of budget (D69) | Proven for 16 bytes in 4 s and for 32 in 7 s. The same test |
| Writing into a ring buffer was proven in one form of its contract only (D56) | D103: a second one, by index into the source. Test: `rings_are_written_and_read_in_more_than_one_form` |
| Contracts could not say "some element", and had no division, remainder or wide products (D53). So "the buffers differ" and 256-bit multiplication could not be specified | `exists` (D97), wide `*` (D98), `/`, `%` and the instruction `div` (D99). Tests: `exists_is_shown_and_used`, `wide_products_are_proven`, `division_is_checked`, `both_readings_agree` |
| A pool block seemed to be taken and given back in 1.3 times the time of the same code in Rust (D87) | It is as fast (D101). Measurement: `evidence/speed/pool.rs` |
| A copy of 64 bytes per pass with `inv rcx <= n - 64` and `jbe` was refused with `E-UNKNOWN` (D83) | D89. Test: `long_copies` |
| A block with `secret` left secret values in its `clobber` registers and old stack space (D54) | `wipe` (D95). Tests: `wipe_leaves_nothing_behind`, `callees_may_wipe_and_reveal` |
| `secret` could not make anything public again, so a routine that may reveal a result by a jump was refused (D54) | `reveal`, with approval (D95). Test: `callees_may_wipe_and_reveal` |
| `tools/check-commits.py` could be made to skip commits by a replace ref or a graft file in the local repository (D86) | Both scripts tell git to ignore them (D93). Test: `tests/check-commits.sh` |
| We had not compared our instructions with Intel's list for secrets (D54, D71) | D95. `rep stosb` of a secret byte is refused now. Test: `rejected` in `tests/rep.rs` |
| The comparison of runs with the walk did not notice a pointer, or a number, put into a register that nobody had touched, if the walk overlooked it | D140. Test: `runs_that_move_pointers_stay_within_the_walk`, with seven planted bugs |
| 8 of 240 planted bugs no longer matched the code, so they tested nothing | Matched to the code of today. Test: `planted_bugs_still_fit`, which fails online as soon as one does not fit (D92) |
| All speeds against Rust were measured on Intel, so limits such as 1024 bytes for `rep` could have been wrong on AMD (D84) | Measured on a Ryzen 5 7600X (`evidence/speed/README.md`). The limit fits |
| The instruction model was tested on one CPU type (D14) | Online runs on three AMD and four Intel server CPUs, counted in D14. Tests: `tests/hardware.rs`, `tests/vectors.rs`, `tests/rep.rs` |
| There was no allocator with blocks of any size (D87) | `programs/heap.tn` (D96). Tests: `tests/heap.rs`, `tests/heap.c` |
| Memory could be used after it was given back, and only a contract about contents could notice (D87) | `live` lines (D91), in all three blocks of `programs/alloc.tn` that need one. Tests: `accepted`, `rejected`, `headers` in `tests/live.rs`, `allocators_are_proven_and_used` in `tests/pointers.rs` |
| The comment in the C header did not say what a `ptr` argument must be (D87) | It does |
| No block could return a pointer or take one back, so no allocator could be written for C (D13) | `ptr REGION` (D87), `programs/alloc.tn`. Tests: `accepted`, `rejected`, `allocators_are_proven_and_used`, `c_calls_the_allocators` in `tests/pointers.rs` |
| Contracts could not describe checksums, running totals, bit operations or numbers over 64 bits | D53. Tests: `real_routines_are_proven`, `both_readings_agree`, `sequences_describe_loops` |
| Nothing checked that timing is independent of secrets (D32) | `secret` (D54). Tests: `secrets_stay_out_of_jumps_and_addresses`, `secrets_cross_calls_only_where_the_callee_agrees` |
| One solver decided L2 (D10) | `build` asks Bitwuzla too (D49). Test: `both_solvers_must_agree` |
| On a busy machine `tenon build` refused a correct program, because Bitwuzla had 30 s by the clock, and named the wrong reason (D49) | D135. Test: `a_solver_that_has_to_wait_is_not_given_up` |
| A step of a sequence could use only the element just before, so the rounds of a cipher could not be specified | D143, D144. Tests: `a_step_may_use_its_own_earlier_elements`, `steps_back_miss_no_case` |
| A run stopped at the first false line of a loop, so the report did not say which other lines and results one mistake makes wrong | D145. Test: `a_run_shows_every_false_line` |
| A state could not be followed through a sequence over a stretch that a called block describes, only over 8 steps | D138, by induction. Test: `a_state_is_followed_over_a_stretch` |
| Two sequences that take the same steps at different places, as the words of one block and those of the whole message, could not be shown equal, and eight rounds of SHA-256 in one pass of a loop were too much for the solver | D156. Tests: `two_sequences_go_the_same_way`, `a_block_of_a_hash_is_proven` |
| A weak contract about a short region was refused without an example of two results | D137. Test: `two_results_are_shown_for_any_short_region` |
| A chain of `def`s that each multiply the wide number before by itself took over 40 s to check | D136. Test: `a_wide_number_has_a_largest_length` |
| Beside other builds the proof of `reverse_bytes` could end with `E-UNKNOWN` | D135, tried beside 28 busy programs (D137) |
| The test that counts questions about repairs depended on the number of processors | It runs on one (D137). Test: `questions_about_repairs_are_counted` |
| Code could not be called from C | `build` (D49). Tests: `c_calls_proven_code`, `what_c_can_call` |
| A region of 2^64 - 1 bytes counted as possible, so an end index beside `MAX` was refused (D45) | D50. Tests: `regions_have_a_real_size`, `calls_keep_the_limit` |
| A `forall` up to `MAX` was refused with `E-INTERNAL` (D47) | D50. Test: `long_ranges_are_skipped_not_undefined` |
| Contracts could not describe checksums, so the benchmark left them out, which favoured Tenon (D42, D45) | `seq` (D53), `programs/crc32.tn`. A new comparison would have to include one |
| Writing into a ring buffer was never proven (D45) | D56. Test: `writing_a_ring_buffer_is_proven` |
| `programs/` held no real program (D48) | Three routines, proven by both solvers and called from C (`evidence/milestone5/`) |
| A move between overlapping ranges, and a result returned through memory beside a changed buffer, were not proven (D45) | D52, D53. Test: `moves_and_results_in_memory_are_proven` |
| Copying out of a ring buffer was refused with `E-UNKNOWN` (D45) | D52. Test: `reading_a_ring_buffer_is_proven` |
| A lost issuer key would have meant starting all logs again (D33) | D51. Test: `a_lost_issuer_can_be_replaced` |
| `tenon.trust` could be replaced together with a log, and a program could be merged without a log (D27, D33) | `tools/check-trust.py` in CI (D51). Test: `tests/check-trust.sh` |
| One agent could change trusted code alone (D30) | Signed review (D51), judged by the code from before the change. Tests: `trusted_code_needs_another_agent`, `tests/check-trust.sh` |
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
