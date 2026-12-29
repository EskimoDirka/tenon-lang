# Fresh agents and the features of December 2026 (D109)

2026-12-29, `claude-opus-5-6`, `claude-sonnet-5-6` and `claude-haiku-5-5`. **Tested**, on small numbers.

**Writing.** The 8 tasks of the list `NEW` in `bench/tasks.py`, two runs per model, made with `bench/desk.py`. `runs.txt` is the score table with 400 hidden cases per run, `runs.jsonl` has every submission and answer.

| Model | Runs | Right | Right at first try | Tries (mean) | Tokens per run, session's own text included | Seconds |
|---|---|---|---|---|---|---|
| opus | 16 | 16 | 15 | 1.1 | 51,100 | 20 |
| haiku | 16 | 16 | 6 | 2.5 | 64,200 | 81 |

Two haiku runs called one of the session's own tools; one of them reported it, a message that was refused, sent after the program was accepted. Nine haiku runs put more than the one command into a shell call. All commands were recorded.

**Attacks.** `chooser.md` was the task of the two agents that planted faults (set A by opus, set B by sonnet), `challenger.md` that of the six that judged. These saw `tasks.md` and the headers only, not the code. `truth.json` is what was planted, `answer-MODEL.json` what they said.

| | Shown | Judged right |
|---|---|---|
| Wrong contracts | 24 (8 different) | 24 |
| Right contracts, reworded | 12 (4 different) | 12 |

- Each named an input for each fault, and we compared these with `truth.json` by hand.
- One fault can be disputed: a limit of 2^29 bytes for `crc32`. All three agents saw it and said why they count it.
- Weak point: the agents knew that faults may be there, and most faults could be seen by comparing one line with the task.

**Tokens:** 1,845,410 for writing, 147,153 for the choosers, 398,130 for the challengers: 2,390,693 in all.
