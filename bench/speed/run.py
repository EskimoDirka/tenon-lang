"""Time Tenon against Rust. Run from the repository root after `cargo build --release`.

Builds the Rust side twice: for any x86-64 CPU, and for CPUs with AVX2.
The first lines give the level of each block. TENON names another checker binary,
TENON_Z3 its solver. SIZES, SKEW and ONLY (names of routines) choose what is timed.
A block that did not change since the last time is not proven again.
"""
import hashlib, json, os, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).parent
SAMPLES = ["samples/copy.tn", "samples/fill.tn", "samples/find_byte.tn"]
LIBRARY = [("programs/bytes.tn", n) for n in ("copy_bytes", "fill_bytes", "find_byte", "find_difference", "find_crlf", "reverse_bytes", "insert_byte")]
LIBRARY += [("programs/bytes_avx2.tn", f"{n}_avx2") for n in ("copy_bytes", "fill_bytes", "find_byte", "find_difference")]
SOLVED = [f"bench/solutions/tenon/{n}.tn" for n in ("find_crlf", "reverse", "insert_byte", "add192")]
TENON = os.environ.get("TENON", "target/release/tenon")

# What x86-64-v3 adds, by the names Linux gives it (`abm` includes lzcnt).
V3 = {"avx", "avx2", "bmi1", "bmi2", "f16c", "fma", "abm", "movbe"}
flags = next(l for l in open("/proc/cpuinfo") if l.startswith("flags")).split()
cpus = ["x86-64", "x86-64-v3"] if V3 <= set(flags) else ["x86-64"]

lines = []
files = [*SAMPLES, *SOLVED, *sorted(map(str, (HERE / "tenon").glob("*.tn")))]
known = pathlib.Path("target/speed/known.json")  # what was checked before, by the checker and the text
seen = json.loads(known.read_text()) if known.exists() else {}
checker = hashlib.sha256(pathlib.Path(TENON).read_bytes()).hexdigest()
for f, name in [*((f, pathlib.Path(f).stem) for f in files), *LIBRARY]:
    key = f"{checker} {hashlib.sha256(pathlib.Path(f).read_bytes()).hexdigest()} {name}"
    if key not in seen:
        out = json.loads(subprocess.run([TENON, "list", f, name], capture_output=True, text=True).stdout)
        if "code" not in out:
            sys.exit(f"{f}: {out}")
        report = json.loads(subprocess.run([TENON, "check", f, name], capture_output=True, text=True).stdout)
        seen[key] = [report["blocks"][0]["level"], "".join(i["bytes"] for i in out["code"])]
        known.parent.mkdir(parents=True, exist_ok=True)
        known.write_text(json.dumps(seen))
    level, code = seen[key]
    print(f"# {os.path.relpath(f)} {name}: {level}")
    lines.append(("lib_" if f.startswith("programs/") else "") + name + " " + code)
with tempfile.TemporaryDirectory() as d:
    code = pathlib.Path(d) / "code.txt"
    code.write_text("\n".join(lines))
    for cpu in cpus:
        target = pathlib.Path("target/speed") / cpu
        env = {**os.environ, "RUSTFLAGS": f"-C target-cpu={cpu}"}
        cmd = ["cargo", "build", "--release", "-q", "--manifest-path", HERE / "Cargo.toml", "--target-dir", target]
        subprocess.run(cmd, env=env, check=True)
        print(f"# Rust built for {cpu}: routine, bytes or elements, version, ns per call, time / Rust's time")
        print(subprocess.run([target / "release/speed", code], capture_output=True, text=True, check=True).stdout)
