"""Reproduce D116. Run from the repo root with two release binaries."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

LIBRARY = Path("programs/bytes_avx2.tn")
FAULTS = {
    "missed-store": ("fill_bytes", "vmovdqu ymmword [rdi + rcx + 64], ymm0", "vmovdqu ymmword [rdi + rcx + 32], ymm0"),
    "wrong-store": ("copy_bytes", "vmovdqu ymmword [rdi + rcx + 64], ymm2", "vmovdqu ymmword [rdi + rcx + 64], ymm1"),
    "skip-byte": ("find_byte", "add rax, 128", "add rax, 129"),
    "wrong-load": ("find_byte", "vmovdqu ymm3, ymmword [rdi + rax + 64]", "vmovdqu ymm3, ymmword [rdi + rax + 32]"),
    "wrong-mask": ("find_difference", "vpand ymm3, ymm4, ymm6", "vpand ymm3, ymm4, ymm4"),
}


def plant(directory):
    blocks = LIBRARY.read_text().split("\n\n")
    for name, (block, old, new) in FAULTS.items():
        source, = (s for s in blocks if s.startswith(f"block {block}_avx2\n"))
        assert source.count(old) == 1, name
        (directory / f"{name}.tn").write_text(source.rstrip().replace(old, new) + "\n")


def check(binary, name, directory, candidate):
    args = [directory / f"{name}.tn"] if name in FAULTS else [LIBRARY, name]
    env = dict(os.environ, TENON_Z3=str(Path("tools/z3").resolve()))
    start = time.monotonic()
    result = subprocess.run([binary, "check", *args, "--stats"], env=env, capture_output=True)
    seconds = time.monotonic() - start
    assert result.returncode == int(name in FAULTS), result.stderr
    report = json.loads(result.stdout)
    stats = report.pop("stats")
    print(name, binary, round(seconds, 3), stats["queries"], flush=True)
    assert report["ok"] == (name not in FAULTS)
    if name.endswith("-store"):
        errors = report["blocks"][0]["errors"]
        first = errors.pop(0)
        assert [e["code"] for e in errors] == ["E-GIVE"]
        if candidate:
            assert first["code"] == "E-INV"
            assert first["example"]["kind"] == "run" and first["example"]["in"]["n"] == 257
            repair, = first["repairs"]
            assert repair["checked"] and len(repair["edits"]) == 2
        else:
            assert first["code"] == "E-UNKNOWN"
    return report


def main(base, candidate):
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        plant(directory)
        cases = ["missed-store", "wrong-store", "fill_bytes_avx2", "copy_bytes_avx2",
                 "skip-byte", "wrong-load", "wrong-mask"]
        for order in [(base, candidate), (candidate, base), (base, candidate)]:
            for name in cases:
                a, b = (check(binary, name, directory, binary == candidate) for binary in order)
                assert a == b, name


if __name__ == "__main__":
    main(*sys.argv[1:])
