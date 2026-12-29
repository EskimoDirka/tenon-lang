# Tenon

A typed, verified x86-64 assembly language written by agents, for agents. Status: milestone 5 of the v0.1 plan. Three real routines in `programs/` are proven by two solvers and called from C (`evidence/milestone5/`). 41 instructions, calls and stack use. Milestone 4 compared Tenon with Zero, C and Rust (`evidence/milestone4/`).

The name: a tenon is the part of a wood joint cut to fit its slot exactly, so the joint holds without nails. That suits a language where code has to fit its contract before it builds.

- [REFERENCE.md](REFERENCE.md): the short reference that agents start with, printed by `tenon help`
- [SPEC.md](SPEC.md): every rule, and the source of truth
- [DECISIONS.md](DECISIONS.md): what was chosen, why, and what is trusted
- [GAPS.md](GAPS.md): known gaps, each with its fix or the reason it is accepted
- [bench/](bench/README.md): the agent benchmark, and [its results](evidence/milestone4/README.md)

```sh
tools/get-z3.sh                 # once: fetch the pinned solver
tools/get-bitwuzla.sh           # once: the second one, for `build`
cargo build --release
target/release/tenon check samples/copy.tn
target/release/tenon run samples/copy.tn copy n=5 src=text:hello
target/release/tenon build samples/copy.tn /tmp/copy   # writes copy.s and copy.h for C
cargo test                      # needs an x86-64 Linux machine, a C compiler and binutils
```

`programs/` has the real routines with their signed logs. `programs/bytes.tn` is a library to copy from: fast blocks that copy, fill, search and compare bytes. `samples/` has programs to accept and to reject. `evidence/` keeps the design-stage scripts (throwaway, not the checker) and the programs that agents wrote.
