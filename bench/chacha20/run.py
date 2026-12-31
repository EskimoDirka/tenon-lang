"""Compare `programs/chacha20.tn` with the Rust crate `chacha20` 0.9.1. Run from the repository root after `cargo build --release`.

usage: python3 bench/chacha20/run.py [ROUNDS]   random messages to compare, 100,000 if not given; then times six lengths,
first against the crate as it is, which uses AVX2 where the CPU has it, then against its plain Rust version"""
import os
from pathlib import Path
import subprocess
import sys

out = Path("target/chacha20").resolve()
out.mkdir(parents=True, exist_ok=True)
subprocess.run(["target/release/tenon", "build", "programs/chacha20.tn", out / "chacha20"], check=True, stdout=subprocess.DEVNULL)
for kind, flags in (("as it is", ""), ("plain", "--cfg chacha20_force_soft")):
    env = {**os.environ, "CHACHA_S": str(out / "chacha20.s"), "RUSTFLAGS": flags}
    where = out / kind.split()[0]
    subprocess.run(["cargo", "build", "--release", "-q", "--locked", "--manifest-path", "bench/chacha20/Cargo.toml", "--target-dir", where], env=env, check=True)
    print(f"the crate {kind}:", flush=True)
    for args in (["same", *(sys.argv[1:] or ["100000"])], ["time"]):
        subprocess.run([where / "release/chacha20-bench", *args], check=True)
