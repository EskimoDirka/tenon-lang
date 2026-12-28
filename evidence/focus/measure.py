"""Time a whole-file check against a one-block edit. Run from the repository root after `cargo build --release`.

Each block copies memory under a different `need`, so the solver cannot reuse an answer between blocks.
"""
import json, pathlib, statistics, subprocess, tempfile, time

TENON = "target/release/tenon"
COPY = pathlib.Path("samples/copy.tn").read_text().strip()


def tenon(*args, text=None):
    start = time.monotonic()
    out = subprocess.run([TENON, *map(str, args)], input=text, capture_output=True, text=True)
    return time.monotonic() - start, json.loads(out.stdout)


def program(count):
    blocks = [
        COPY.replace("block copy", f"block copy_{i:02}").replace("  give ", f"  need n <= {1000 + 7 * i}\n  give ")
        for i in range(count)
    ]
    return "\n\n".join(blocks) + "\n"


for count in (1, 10, 40):
    whole, edits = [], []
    for _ in range(3):
        with tempfile.TemporaryDirectory() as d:
            f = pathlib.Path(d) / "p.tn"
            f.write_text(program(count))
            t, report = tenon("check", f)
            assert [b["level"] for b in report["blocks"]] == ["L2"] * count
            whole.append(t)
            _, old = tenon("read", f, "copy_00")
            old = old["blocks"][0]
            new = old["text"].replace("  xor ecx, ecx\n  test rdx, rdx\n", "  test rdx, rdx\n  mov ecx, 0\n")
            assert new != old["text"]
            t, report = tenon("edit", f, "copy_00", "--as", "timer", "--base", old["rev"], text=new)
            assert report["applied"] and report["block"]["level"] == "L2"
            edits.append(t)
    print(f"{count:2} blocks: whole file {statistics.median(whole):.2f} s, one-block edit {statistics.median(edits):.2f} s")
