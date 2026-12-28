# Milestone 4 pilot, 2026-12-28

38 runs: 6 tasks, 4 languages, `claude-opus-5-6` and `claude-haiku-5-5`. `pilot.txt` is the score table, `pilot.jsonl` has every submission and what the tools answered. Made with `bench/desk.py` and `bench/score.py`.

| Model | Language | Runs | Right | Right at first try | Tokens added by the task (mean) | Seconds |
|---|---|---|---|---|---|---|
| opus | Tenon | 7 | 7 | 5 | 14,200 | 27 |
| opus | Zero | 7 | 7 | 5 | 22,900 | 25 |
| opus | C | 4 | 4 | 4 | 2,400 | 8 |
| opus | Rust | 4 | 4 | 4 | 2,300 | 9 |
| haiku | Tenon | 6 | 6 | 4 | 30,500 | 85 |
| haiku | Zero | 6 | 6 | 4 | 34,500 | 63 |
| haiku | C | 2 | 2 | 2 | 2,800 | 10 |
| haiku | Rust | 2 | 2 | 2 | 3,100 | 16 |

**How tokens are counted.** The session reports one number per agent. It matches the size of the agent's context at the end, not the sum over its turns: a run of 5 turns reports about 50,000, which is less than two turns of its context. About 36,500 of it is the session's own text, measured once with an agent that only ran `echo` (with opus; assumed the same for haiku). "Added by the task" is the rest: reference, task, thinking that is kept, submissions and answers. We cannot split input from output here, or see the price.

**Not the plan's 27 runs.** The first runs were all right, so we used more tasks and a second model instead of three repeats. The choice was made after seeing results, so do not read the counts as a planned comparison.

**Other calls.** Four haiku runs made 1 or 2 tool calls outside the benchmark. Asked or unasked, the agents said they were session tools (a documentation page, a refused document call, a "no reply" marker), not shell commands. That is their word. All four runs were right; without them nothing below changes.

# Second pilot with harder tasks, 2026-12-28

44 runs: `delete_range`, `insert_sorted`, `copy_line` and `three_fields`, which changes a given two-block program. Same models. `harder.txt` is the score table, `harder.jsonl` has every submission, `harder-cost.txt` is made with `bench/cost.py`.

| Model | Language | Runs | Right | Right at first try | Tries (mean) | Tokens added by the task (mean) | Seconds |
|---|---|---|---|---|---|---|---|
| opus | Tenon | 8 | 8 | 3 | 1.8 | 17,500 | 54 |
| opus | Zero | 8 | 8 | 3 | 2.0 | 26,600 | 45 |
| opus | C | 2 | 2 | 2 | 1.0 | 5,100 | 8 |
| opus | Rust | 2 | 2 | 2 | 1.0 | 5,000 | 10 |
| haiku | Tenon | 8 | 8 | 3 | 1.9 | 39,100 | 130 |
| haiku | Zero | 8 | 8 | 2 | 3.2 | 59,700 | 170 |
| haiku | C | 4 | 4 | 4 | 1.0 | 3,800 | 12 |
| haiku | Rust | 4 | 4 | 4 | 1.0 | 3,700 | 12 |

No run was accepted and wrong. By the session's count the runs used 2.83 million tokens, most of it the session's own text.

**Where the tokens went.** Mean per run, in tokens added by the task:

| | Reading | First submission | Later submissions | Answers | Rest, mostly thinking |
|---|---|---|---|---|---|
| Tenon, opus | 11,500 | 600 (contract 300, loop facts 120, code 200) | 540 | 660 | 4,200 |
| Zero, opus | 20,300 | 560 | 760 | 320 | 4,700 |
| Tenon, haiku | 11,500 | 660 (contract 310, loop facts 120, code 230) | 610 | 1,130 | 25,200 |
| Zero, haiku | 20,200 | 480 | 1,450 | 610 | 37,000 |

Reading was measured with one agent per model and language that only read the pages, minus one per model that only ran `echo` (36,591 with opus, 37,824 with haiku). Writing and answers are estimated from the number of characters. "Rest" is what is left over, so it holds the errors of the others.

**Tenon against Zero.** Tenon used 0.65 of Zero's tokens with opus (range over the 4 tasks 0.60 to 0.71) and 0.68 with haiku (0.50 to 0.91). Without the reading, the ratio is 1.11 (0.75 to 1.66) and 0.79 (0.41 to 1.52): no clear difference. So the clear part of Tenon's lead is its shorter reference, and we chose both references. Tenon proved the whole contract for that, Zero the memory bounds.

**Refused submissions.**

| Tenon, 13 | Zero, 26 |
|---|---|
| 6 only `E-CANON`: proven code in another spelling, such as `256 * lb` for `lb * 256` | 19 `illegal-memory-access` |
| 2 `E-UNKNOWN`: a fact with a subtraction that may wrap | 5 `non-monotone-back-edge` |
| 2 `C-WEAK`: the known `buf[i + 1]` gap | 1 `label-unknown` |
| 3 with a contract or access that was really wrong (`E-GIVE`, `E-BOUNDS`, `E-CALL`) | 1 `opcode-not-allowed` |

**How this differs from the plan.** 48 runs were planned. Opus ran C and Rust on two tasks only, because every C and Rust run was right at once. After the first haiku runs we added one sentence to the prompt ("Call no tool other than the shell ..."), because some agents called session tools: two tried to send an empty message to another session, which was refused. Two later haiku runs still made one such call each (`insert_sorted` in Rust, `copy_line` in C). All these runs were right, and we kept them.

**Tasks dropped before any run**, because Tenon could not prove our own solution: a move between overlapping ranges, and a trim that returns its result through memory (GAPS.md). `insert_sorted` uses bytes because 64-bit elements ran out of solver budget. This favours Tenon.

# After cutting Tenon's costs, 2026-12-28

One new run per model on each of the four harder tasks, in Tenon only, with the short reference, automatic spelling and the two repaired proof gaps (DECISIONS D44). `short-reference.txt` and `short-reference.jsonl`.

| Model | Runs | Right | Right at first try | Tries (mean) | Tokens added (mean) | Before | Zero, second pilot |
|---|---|---|---|---|---|---|---|
| opus | 4 | 4 | 4 | 1.0 | 7,800 | 17,500 | 26,600 |
| haiku | 4 | 4 | 2 | 1.8 | 33,100 | 39,100 | 59,700 |

- **With opus the cost fell on every task**, by more than half on average. With haiku it fell on two tasks of four: most of its tokens are thinking, which a shorter reference does not change. One run per cell, so take the size as rough.
- **This is not a comparison with Zero.** Tenon was tuned on exactly these tasks, and Zero's reference has not been cut yet.
- **Two agents used `help`** to look up more.
- **One haiku run was replaced.** Its checker crashed on 4 of 6 submissions, and the agent gave up (`checker-crash.jsonl`). The cause was ours: a question to the solver was asked twice, first without wanting values, and the stored answer without values was then reused. The older code could do the same in one place. Nothing was accepted wrongly. It is fixed, with a test (`numbers_are_still_checked_beside_memory`), and the task was run again with a fresh agent.
- `sabotage.py` breaks the new code in 9 ways. The first round caught 7 of 8; the miss was a gap in the tests, now closed.

# Zero with a short guide, 2026-12-28

The same care for Zero: `bench/ZERO.md` in place of its own documents, `fmt` on every submission, one run per model on the four harder tasks. `short-zero.txt` and `short-zero.jsonl`.

| Model | Runs | Right | Right at first try | Tries (mean) | Tokens added (mean) | Before | Tenon, after its cut |
|---|---|---|---|---|---|---|---|
| opus | 4 | 4 | 3 | 1.8 | 8,700 | 26,600 | 7,800 |
| haiku | 4 | 4 | 3 | 1.5 | 29,000 | 59,700 | 33,100 |

**Tenon's lead in the pilots was mostly the length of the documents that we had chosen for Zero.** With equal care the two are close on these tasks, on which both were tuned. Two haiku agents called one other session tool after they had finished (a documentation page, and a message that was refused).

# Full comparison, 2026-12-28

Plan and changes: DECISIONS D45. Eight new tasks that neither side was tuned on. `full.txt`, `full.jsonl`; the one replaced Zero run is in `full-replaced.jsonl`. No run in any language was accepted and wrong.

| Model | Language | Runs | Right | First try | Tokens added (mean over the seven shared tasks) |
|---|---|---|---|---|---|
| opus | Tenon | 24 | 24 | 18 | 5,600 |
| opus | Zero | 21 + 3 `ring_read` | 21 | 21 | 4,800 |
| opus | C, Rust | 8 each | 8, 8 | 8, 8 | 1,700 |
| haiku | Tenon | 24 | 21 | 12 | 23,100 |
| haiku | Zero | 21 + 3 `ring_read` | 21 | 19 | 16,500 |
| haiku | C, Rust | 8 each | 8, 8 | 8, 8 | 2,700, 3,400 |

- **Success:** Tenon 45 of 48. Zero 42 of 48, where `ring_read` counts as six failures: one was run and failed, five were not made, because Zero's stable checker cannot accept two independent lengths. On the seven tasks both can do, Tenon 41 of 42 and Zero 42 of 42.
- **Tokens, Tenon divided by Zero, seven tasks:** opus 1.16 (95% interval 0.98 to 1.37), haiku 1.38 (0.82 to 2.32). By the rule of D45, no difference is shown.
- **C and Rust cost about a third with opus and an eighth with haiku**, and every run was right. They prove nothing about the result, but on tasks of this size agents did not need it.
- **Where Tenon lost:** `ring_read` ran out of solver steps 19 times (haiku failed 2 of 3). `find_header_end` was refused 12 times for one case that cannot happen: a buffer of 2^64 - 1 bytes, where the end index equals the "not found" value. Both are in GAPS.md.
- **The two did not promise the same.** Tenon proved the whole result, Zero memory bounds and loops. Hence the next part.

# Zero with a proof of the result, 2026-12-28

Plan: DECISIONS D46. Zero's experimental prover, 16 runs. `zero-proof.txt`, `zero-proof.jsonl`.

| Model | Tenon right | Zero accepted | Tokens added, Tenon divided by Zero, eight tasks |
|---|---|---|---|
| opus | 24 of 24 | 5 of 8 | 0.26 (0.11 to 0.60) |
| haiku | 21 of 24 | 4 of 8 | 0.44 (0.20 to 0.98) |

- **For the same guarantee, Tenon's agents succeed more often and use fewer tokens.** One Zero run for each cell and the same few tasks, so the sizes are rough; the direction holds for both models.
- **Failed runs weigh in the token ratio.** With only the tasks that Zero's agents finished, it is 0.39 (0.11 to 1.35) with opus and 0.78 (0.15 to 3.92) with haiku: not enough data to say. On simple tasks (`parse_u16`, `find_header_end`) Zero's haiku runs were cheaper than Tenon's.
- **What failed:** `cond_swap`, `ring_read` and `split_rgb` with both models, `utf8_decode` with haiku. The solvers ran out of time on loops that write several regions, or the statement was over Zero's size limit (`prove-term-budget`). Tenon's memory model, one array for each region that may not overlap (D4), is what makes these cheap; we believe this is the reason, and did not test it separately.
- **Our part in it:** we also failed to prove `cond_swap` and `split_rgb` in Zero, in eight forms. A Zero expert may do better. The prover is experimental and says so.
- **A busy machine was not the cause.** The time limit is wall-clock time, so 11 submissions that had failed only by running out of time ran once more with the machine to themselves: all of `cond_swap`'s with one open question, three of `ring_read`, four of `split_rgb`. All 11 ran out of time again.
- **Zero does not say when a statement is too weak, and one of the nine was** (`bench/spec_strength.py`, `strength.txt`). haiku's statement for `take_slot` forgets the other slots: with `used = 00 8a`, a routine that also turns `8a` into `0a` satisfies it. Of 226 wrong results with one change, it lets 105 through; the other eight statements let none through. The code itself was right. Tenon refuses such a contract with `C-WEAK`.

# Text, JSON or a stored graph, 2026-12-28

Plan: DECISIONS D47. 80 runs, `forms.txt`, `forms.jsonl`; compared with the 48 text runs above by `bench/ratio.py`. No run was accepted and wrong.

| Model | Form | Right | First try | Tokens added (mean) | Divided by text, eight tasks |
|---|---|---|---|---|---|
| opus | text | 24 of 24 | 18 | 6,900 | |
| opus | JSON | 16 of 16 | 12 | 7,500 | 1.09 (1.07 to 1.10) |
| opus | graph | 16 of 16 | 12 | 7,400 | 1.09 (1.05 to 1.13) |
| haiku | text | 21 of 24 | 12 | 28,900 | |
| haiku | JSON | 21 of 24 | 12 | 28,500 | 1.00 (0.88 to 1.12) |
| haiku | graph | 23 of 24 | 8 | 25,200 | 0.91 (0.76 to 1.08) |

- **No form meets the rule of D2,** so text stays. With opus both others cost 9% more. With haiku the graph saved 9% on average, which may be chance.
- **The third round** was run with haiku only: after two rounds the graph stood at 0.83 (0.70 to 0.99), which could still reach 25% fewer tokens. With opus neither form could.
- **What a graph gives:** small repairs. haiku sent fewer characters in all with it, although its first submission is longer. The one failed graph run shows a cost: the agent had stored a `need` line that is not allowed, and refusals did not say how to take a stored field away.
- **Form mistakes were rare:** none with opus, a few with haiku in every form.
- **One Tenon bug found:** `E-INTERNAL` on a right contract (`ring_read`, graph, haiku). The test runner cannot walk through a `forall` over 2^64 - 1 values and calls it undefined. It refuses, so nothing unsafe gets through. In GAPS.md.
- **Other calls:** five of the 48 haiku runs made one or two calls outside the benchmark. Two agents said which: a document guide, a documentation page and a refused message. We did not ask the other three. Four of the five runs were right. The fifth (`find_header_end`, JSON) also ended without a last word and with two attempts left; it counts as failed.
- **Not measured:** programs of many blocks.

**Tokens used in all**, by the session's count: about 12.8 million of the 16 million allowed for the full comparison and this experiment.
