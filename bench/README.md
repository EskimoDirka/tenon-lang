# Agent benchmark

Do agents write correct code more often, or with fewer tokens, in Tenon than in Zero, C or Rust? The answer decides whether Tenon goes on (DECISIONS D1).

**One run:** a fresh agent gets one task in one language, with the language's reference, a start file and two examples. It may `submit` 8 times, `run` its last submission on inputs of its choice, and ask the `helper` where a language has one. A submission is **accepted** when the language's own tools pass it and the examples come out right. An accepted run is **right** when 400 random cases and the edge cases, which the agent never sees, also come out right. "Accepted but wrong" is the number that matters most.

| Language | What must pass before a submission is accepted |
|---|---|
| Tenon | `tenon check` at L2 with a contract that allows one result, and the given header lines unchanged |
| Zero | `verify-leaf` (memory bounds and loops), its stable path (DECISIONS D42) |
| Zero with a proof (`zero-proof`) | Zero's experimental prover, with a statement of the result that the agent writes (DECISIONS D46) |
| Tenon as JSON or as a graph (`tenon-json`, `tenon-graph`) | The same as Tenon; only the form differs (DECISIONS D47) |
| C | gcc with warnings as errors, address and undefined-behaviour checks on the examples |
| Rust | rustc without `unsafe` |

These are not equal: Tenon proves the whole contract, the others prove less or nothing. The agent does more work in Tenon for that.

| File | Use |
|---|---|
| `tasks.py` | The 38 tasks, each with a Python model that defines the right answer. `HARDER` lists the four of the second pilot, `FULL` the eight of the full comparison, `WIDTH16` and `WIDTH32` those with vector instructions (D111) |
| `ZERO.md` | Our short guide to Zero, as Tenon has `REFERENCE.md`. Every rule in it was tried on Zero's checker |
| `ZERO_PROOF.md` | The same for Zero's prover |
| `zero-exprs.ts` | Reads the statements with Zero's own parser |
| `forms.py` | Turns the JSON and graph forms into text, and line numbers back into places |
| `langs.py` | How each language is explained, checked and built |
| `native.py` | Runs code in a child process beside unmapped pages and compares it with the model |
| `server.py` | The only tools an agent has |
| `run.py` | Runs agents with `claude -p`. Spends tokens. The agent has no shell, files or web |
| `desk.py` | The same tools for agents that have a shell, where `claude -p` cannot sign in. Records every command |
| `score.py` | Scores finished runs with the hidden cases |
| `ratio.py` | Compares the tokens of two languages, with a 95% interval over tasks |
| `spec_strength.py` | Tests whether the statements that Zero proved allow only the right result |
| `cost.py` | Splits the tokens of scored runs into reading, writing and the rest, and counts why submissions were refused |
| `selftest.py` | Checks the scoring with right answers, wrong answers, and code with one bit changed. Spends no tokens. Tenon takes about 5 minutes, the others seconds, so run the languages side by side |

Zero is not part of this repository: clone `vercel-labs/zerolang` and set `ZERO_HOME`. We used commit `0460d25` (version 0.20.0). Its catalog of finished routines is blocked, because it holds answers to some of the tasks. For `zero-proof`, also set `BITWUZLA_DIR` to a folder with Bitwuzla 0.11.1.

```sh
python3 bench/selftest.py tenon c
python3 bench/run.py OUT --langs tenon,zero --tasks add192 --model claude-opus-5-6 --repeats 3
python3 bench/score.py OUT
```
