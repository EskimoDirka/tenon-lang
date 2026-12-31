"""Compare `programs/http.tn` with Rust's `httparse` 1.10.1. Run from the repository root after `cargo build --release`.

usage: python3 bench/http/run.py [ROUNDS]   damaged requests to compare, 3 million if not given; then times three requests"""
import os
from pathlib import Path
import subprocess
import sys

out = Path("target/http").resolve()
out.mkdir(parents=True, exist_ok=True)
subprocess.run(["target/release/tenon", "build", "programs/http.tn", out / "http"], check=True, stdout=subprocess.DEVNULL)
env = {**os.environ, "HTTP_S": str(out / "http.s")}
subprocess.run(["cargo", "build", "--release", "-q", "--locked", "--manifest-path", "bench/http/Cargo.toml", "--target-dir", out], env=env, check=True)
for args in (["same", *(sys.argv[1:] or ["3000000"])], ["time"]):
    subprocess.run([out / "release/http", *args], check=True)
