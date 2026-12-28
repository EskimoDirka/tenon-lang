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
