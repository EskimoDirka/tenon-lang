# Tenon

A typed, verified x86-64 assembly language written by agents, for agents. Status: milestone 3 of the v0.1 plan; 41 instructions, calls and stack use.

- [SPEC.md](SPEC.md): the language reference and source of truth
- [DECISIONS.md](DECISIONS.md): what was chosen, why, and what is trusted
- [GAPS.md](GAPS.md): known gaps, each with its fix or the reason it is accepted

```sh
tools/get-z3.sh                 # once: fetch the pinned solver
cargo build --release
target/release/tenon check samples/copy.tn
target/release/tenon run samples/copy.tn copy n=5 src=text:hello
cargo test                      # needs an x86-64 Linux machine and objdump
```

`samples/` has programs to accept and to reject. `evidence/` keeps the design-stage scripts (throwaway, not the checker) and the programs that agents wrote.
