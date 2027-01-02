"""Compare `programs/list.tn` with the same lists in Rust. Run from the repository root after `cargo build --release`.

usage: python3 bench/list/run.py [ROUNDS]   random steps to compare, 300,000 if not given; then times searches and changes"""
import os
from pathlib import Path
import subprocess
import sys

out = Path("target/list").resolve()
out.mkdir(parents=True, exist_ok=True)
subprocess.run(["target/release/tenon", "build", "programs/list.tn", out / "list"], check=True, stdout=subprocess.DEVNULL)
env = {**os.environ, "TENON_S": str(out / "list.s")}
subprocess.run(["cargo", "build", "--release", "-q", "--locked", "--manifest-path", "bench/list/Cargo.toml", "--target-dir", out], env=env, check=True)
for args in (["same", *(sys.argv[1:] or ["300000"])], ["time"]):
    subprocess.run([out / "release/list-bench", *args], check=True)
