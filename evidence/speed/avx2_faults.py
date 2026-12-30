"""Reproduce D116 or D117 (--mask). Run from the repo root with two release binaries."""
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


def compare_masks(report, name, candidate):
    block = report["blocks"][0]
    if name == "find_difference_avx2":
        assert block["tests"].pop("passed") == (235 if candidate else 227)
    if name == "wrong-mask":
        assert block.pop("level") == ("L0" if candidate else "L1")
        assert (block.pop("mutants") is None) == candidate
        tests = block.pop("tests")
        assert tests["passed"] == (230 if candidate else 227)
        if candidate:
            failed = tests["failed"]
            assert failed["in"] == {"n": 128}
            assert failed["mem"] == {"a": "00" * 128, "b": "00" * 127 + "01"}
        block["errors"].sort(key=lambda e: e["line"])
        assert [e["code"] for e in block["errors"]] == ["E-GIVE", "E-INV"]
        for e, length in zip(block["errors"], [128, 256]):
            example = e.pop("example")
            assert example["kind"] == ("run" if candidate else "step")
            if candidate:
                assert example["in"] == {"n": length}


def check(binary, name, directory, candidate, mask):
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
    if mask:
        compare_masks(report, name, candidate)
    elif name.endswith("-store"):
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


def main(base, candidate, mode=None):
    assert mode in (None, "--mask")
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        plant(directory)
        cases = ["missed-store", "wrong-store", "fill_bytes_avx2", "copy_bytes_avx2",
                 "skip-byte", "wrong-load", "wrong-mask"]
        if mode:
            cases = ["wrong-mask", "find_difference_avx2", *cases[:-1]]
        for order in [(base, candidate), (candidate, base), (base, candidate)]:
            for name in cases:
                a, b = (check(binary, name, directory, binary == candidate, mode) for binary in order)
                assert a == b, name


if __name__ == "__main__":
    main(*sys.argv[1:])
