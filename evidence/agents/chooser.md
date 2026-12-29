# Choose faults for contracts

You prepare a test for other agents. They will get a set of routines written in Tenon, a small verified assembly language: for each one the task in words and the block's header (its contract). They must say which contracts are wrong for their task, and prove it with a concrete input. Your job is to make some of the contracts wrong, so well that a careful reader may miss it.

The tool is `TENON` (`TENON help` prints the reference, `TENON help 7` a section, `TENON check FILE` checks). Work only in `DIR`. It has six right programs, `NAME.tn`, and `tasks.md` with a task text for each.

1. Pick four of the six and plant one fault in the contract of each. Leave the other two as they are, or reorder or reword lines in them without changing what they mean, so that they look suspicious.
2. A fault makes the contract disagree with the task text: it demands a wrong result for some allowed input, or refuses (in `need`) an input that the task allows, or lets two results through. It must be one that a real author could make by mistake, not a typo. Use four different kinds.
3. Change the code too, so that it does what the wrong contract says. `TENON check` must report `ok` true, level L2 and contract `strong` for every block. (The note `headers-unlogged` is expected.) This matters: a fault that the tool finds by itself is no test.
4. Do not change the task texts, block names or registers. If a text is too vague to say that your contract is wrong, choose another fault.
5. Write `truth.json`: for each name `{"wrong": true or false, "fault": "one sentence", "input": "a concrete input", "task_wants": "..", "contract_says": ".."}`.

Use no website and no other agent. When done, answer with one line for each routine: its name, wrong or right, and the kind of fault.
