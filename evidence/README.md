# Evidence for the v0.1 design

Throwaway scripts used to test the design before any compiler existed. They are not the Tenon compiler, have not been reviewed, and must not be used to decide whether a program is safe.

Needs Python 3 with `z3-solver` and `bitwuzla`, plus `nasm` and `gcc` on x86-64 Linux.

- `python3 chk.py copy find_byte read_msg copy_over copy_over_inv read_msg_trusting copy_into_weak copy_into_strong copy_into_wipes`: check the samples
- `python3 mut.py`: mutation testing
- `python3 bz.py`: compare Z3 with Bitwuzla
- `python3 native.py`: run the samples beside a protected page (`copy_over` is meant to crash)
- `python3 extra.py`: further rejection cases (writes `samples/t.tn`)
- `milestone0/`: the reference given to five fresh agents, and their answers. `python3 milestone0/run.py FILE` checks one; `PYTHONPATH=. python3 milestone0/nat.py` runs all five
- `zero_memcpy_weak_spec.json`: the weakened specification that Zero 0.20.0 still reported as proved
- `results.txt`: output of the first four scripts on 2026-12-28

## Milestone 2

- `milestone2/REFERENCE.md`, `tasks.md`: what the two challenger agents saw. The two editing agents saw only the reference
- `milestone2/contracts.tn`, `planted.json`: the eight programs behind the contracts, and what is wrong with five of them
- `milestone2/challenger1`, `challenger2`: their attack programs and the logs with their confirmed challenges
- `milestone2/prog.tn`, `prog.tn.log`: the file that two agents edited at once
- `milestone2/sabotage.py`: breaks Tenon on purpose to test the tests

## Milestone 3

- `milestone3/sabotage.py`: breaks the code for calls, stack use and the new instructions on purpose to test the tests
- `focus/`: time of a whole-file check and of a one-block edit

## Gaps

- `gaps/sabotage.py`: breaks the translation for the solvers and the rewriting of terms, to test `tests/walk.rs` and `tests/rules.rs` (D92), and the changes of D93 to D95
- Every `sabotage.py` plants its bugs by the text it replaces. `tests/planted.py` checks that each still matches exactly one place

## Pointers into a region

- `pointers/sabotage.py`: breaks the code for `ptr` on purpose to test the tests (26 of 26 noticed on 2026-12-29, 5 of them only after tests were added, 2 of those after a review found the crash)
- [bits/](bits/README.md): sums of bits, as in checksums (D172)
- `live/sabotage.py`: the same for `live` lines (24 of 24 noticed on 2026-12-29, 7 of them only after the tests also asked the solver alone, without runs)
- `heap/speed.rs`: times `heap_alloc` and `heap_free` next to the same method in Rust and to `malloc`
