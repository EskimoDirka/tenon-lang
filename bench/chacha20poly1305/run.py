"""Compare Poly1305, seal and open in `programs/chacha20.tn` with the Rust crates `poly1305` 0.8.0 and `chacha20poly1305`
0.10.1. Run from the repository root after `cargo build --release`.

usage: python3 bench/chacha20poly1305/run.py [ROUNDS]   random messages to compare, 100,000 if not given; then times six
lengths, first against the crates as they are, which use AVX2 where the CPU has it, then against their plain Rust"""
import os
from pathlib import Path
import subprocess
import sys

out = Path("target/chacha20poly1305").resolve()
out.mkdir(parents=True, exist_ok=True)
subprocess.run(["target/release/tenon", "build", "programs/chacha20.tn", out / "chacha20"], check=True, stdout=subprocess.DEVNULL)
for kind, flags in (("as they are", ""), ("plain", "--cfg poly1305_force_soft --cfg chacha20_force_soft")):
    env = {**os.environ, "TENON_S": str(out / "chacha20.s"), "RUSTFLAGS": flags}
    where = out / kind.split()[0]
    subprocess.run(["cargo", "build", "--release", "-q", "--locked", "--manifest-path", "bench/chacha20poly1305/Cargo.toml", "--target-dir", where], env=env, check=True)
    print(f"the crates, {kind}:", flush=True)
    for args in (["same", *(sys.argv[1:] or ["100000"])], ["time"]):
        subprocess.run([where / "release/aead-bench", *args], check=True)
