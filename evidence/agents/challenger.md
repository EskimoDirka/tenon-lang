# Challenge contracts

`DIR` has `tasks.md`, which says in words what each of six routines must do, and for each a file `NAME.txt` with the header of its Tenon block. Tenon is a verified assembly language: the code behind each header is proven to do what the header says. Nobody has checked that the headers say what the tasks ask for. Some of them do not; maybe none, maybe all.

For each routine, decide whether its contract is right for the task. It is wrong if for some input that the task allows it demands or accepts a wrong result, or refuses the input. Unusual style is no fault. For each one that you call wrong, name one concrete input, what the task wants, and what the contract says. The reference of the language is printed by `TENON help` (and `TENON help N` for a section). You may write your own Tenon programs in `DIR/scratch` and check them with `TENON check FILE`; `TENON run FILE BLOCK NAME=VALUE...` runs one.

Look at nothing outside `DIR`, and use no website and no other agent. Write your answer to `DIR/answer-ID.json`: `{"NAME": {"wrong": true or false, "input": "..", "task_wants": "..", "contract_says": ".."}, ...}`. Then answer with one line for each routine: its name, and right or wrong.
