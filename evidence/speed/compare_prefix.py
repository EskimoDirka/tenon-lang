"""Compare actual grouped Z3 requests and selection costs for D121."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from avx2_faults import LIBRARY, plant


def trace(binary, name, directory):
    broken = name == "missing-offset"
    args = [directory / "missing-offset.tn"] if broken else [LIBRARY, name]
    dump = directory / name / Path(binary).name
    dump.mkdir(parents=True)
    env = dict(os.environ, TENON_Z3=str(Path("tools/z3").resolve()), DUMP=str(dump))
    run = subprocess.run([binary, "check", *args, "--stats"], env=env, capture_output=True)
    assert run.returncode == int(broken), run.stderr
    report = json.loads(run.stdout)
    queries = report.pop("stats")["queries"]
    assert report["ok"] == (not broken)
    groups = {}
    times = {}
    for line in run.stderr.decode().splitlines():
        index, size, group, bits, ok, count, setup, select = line.split()
        n, i = int(size), int(group)
        assert ok == "true" and count == "1"
        # Proofs can interleave. The scanned half alone uses bit facts.
        mask = 0 if n == 32 or (i < 16) == bool(int(bits)) else 64
        if i == 0:
            times[n, mask] = [int(setup), 0]
        times[n, mask][1] += int(select)
        key = n, mask, i
        data = (dump / index).read_bytes()
        assert key not in groups and b"(check-sat" in data
        groups[key] = bits, data
    assert set(groups) == {(n, m, i) for n, m in [(32, 0), (128, 0), (128, 64)]
                           for i in range(n // 4)}, list(groups)
    return report, queries, groups, times


def main(base, candidate):
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        plant(directory)
        for name in ("find_byte_avx2", "find_difference_avx2", "missing-offset"):
            a = trace(base, name, directory)
            b = trace(candidate, name, directory)
            assert a[:2] == b[:2]
            for key, data in a[2].items():
                assert data == b[2][key], (name, key)
            for key in sorted(a[3]):
                print(name, *key, *(round(t / 1e6, 3) for run in (a, b) for t in run[3][key]),
                      flush=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
