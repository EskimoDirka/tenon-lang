# Tenon

A typed, verified x86-64 assembly language written by agents, for agents. Status: milestone 4 of the v0.1 plan is measured (`evidence/milestone4/`), and Tenon goes on after its comparison with Zero (D48); 41 instructions, calls and stack use.

The name: a tenon is the part of a wood joint cut to fit its slot exactly, so the joint holds without nails. That suits a language where code has to fit its contract before it builds.

- [REFERENCE.md](REFERENCE.md): the short reference that agents start with, printed by `tenon help`
- [SPEC.md](SPEC.md): every rule, and the source of truth
- [DECISIONS.md](DECISIONS.md): what was chosen, why, and what is trusted
- [GAPS.md](GAPS.md): known gaps, each with its fix or the reason it is accepted
- [bench/](bench/README.md): the agent benchmark, and [its results](evidence/milestone4/README.md)

```sh
tools/get-z3.sh                 # once: fetch the pinned solver
cargo build --release
target/release/tenon check samples/copy.tn
target/release/tenon run samples/copy.tn copy n=5 src=text:hello
cargo test                      # needs an x86-64 Linux machine and objdump
```

`samples/` has programs to accept and to reject. `evidence/` keeps the design-stage scripts (throwaway, not the checker) and the programs that agents wrote.
