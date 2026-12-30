"""Summarize three avx2_faults.py --trace pairs per control (D120)."""
from collections import defaultdict
from pathlib import Path
from statistics import median
import sys

cases = ["find_byte_avx2", "find_difference_avx2", "missing-offset"]


def read(path):
    groups = {}
    headers = []
    for line in path.read_text().splitlines():
        tag, *fields = line.split()
        if tag != "lane":
            assert tag in cases
            headers.append((tag, fields[-1]))
            continue
        mask, offset, bits, ok, queries, select, build, wait = fields
        mask, offset = int(mask), int(offset)
        inside = mask <= offset < mask + 64
        assert int(bits) == (128 if inside else 0)
        assert ok == "true" and queries == "1"
        key = headers[-1][0], mask, offset
        assert key not in groups
        groups[key] = tuple(int(t) / 1e6 for t in (select, build, wait))
    assert headers == [(name, q) for name, q in zip(cases, ("864", "880", "702")) for _ in range(2)]
    assert set(groups) == {(name, m, i) for name in cases for m in (0, 64) for i in range(0, 128, 4)}
    return groups


def main(paths):
    assert len(paths) == 3
    rounds = [read(Path(path)) for path in paths]
    regions = defaultdict(list)
    print("control,mask_start,group_start,select_ms,build_ms,wait_ms")
    for key in sorted(rounds[0]):
        name, mask, offset = key
        times = tuple(map(median, zip(*(r[key] for r in rounds))))
        print(name, mask, offset, *(round(t, 3) for t in times), sep=",")
        regions[name, mask, offset // 64].append(times)
    for key, rows in regions.items():
        print("median", *key, *(round(median(col), 3) for col in zip(*rows)), file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1:])
