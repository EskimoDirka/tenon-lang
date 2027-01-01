"""Compare `programs/sha256.tn` with the Rust crate `sha2` 0.11.3. Run from the repository root after `cargo build --release`.

usage: python3 bench/sha256/run.py [ROUNDS]   random messages to compare, 100,000 if not given; then times seven lengths,
first against the crate as it is, which uses the CPU's SHA instructions where it has them, then against its plain Rust"""
import os
from pathlib import Path
import subprocess
import sys

out = Path("target/sha256").resolve()
out.mkdir(parents=True, exist_ok=True)
subprocess.run(["target/release/tenon", "build", "programs/sha256.tn", out / "sha256"], check=True, stdout=subprocess.DEVNULL)
for kind, flags in (("as it is", ""), ("plain", '--cfg sha2_backend="soft"')):
    env = {**os.environ, "TENON_S": str(out / "sha256.s"), "RUSTFLAGS": flags}
    where = out / kind.split()[0]
    subprocess.run(["cargo", "build", "--release", "-q", "--locked", "--manifest-path", "bench/sha256/Cargo.toml", "--target-dir", where], env=env, check=True)
    print(f"the crate, {kind}:", flush=True)
    for args in (["same", *(sys.argv[1:] or ["100000"])], ["time"]):
        subprocess.run([where / "release/sha256-bench", *args], check=True)
