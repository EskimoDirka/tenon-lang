"""Time of a one-block check, read and edit as the file grows. Run from the repository root."""
import pathlib, subprocess, tempfile, time, json, statistics, os
T="target/release/tenon"; COPY=pathlib.Path("samples/copy.tn").read_text().strip()
def tn(*a,text=None):
    s=time.monotonic(); o=subprocess.run([T,*map(str,a)],input=text,capture_output=True,text=True); return time.monotonic()-s,json.loads(o.stdout)
def prog(c): return "\n\n".join(COPY.replace("block copy",f"block copy_{i:05}").replace("  give ",f"  need n <= {1000+i}\n  give ") for i in range(c))+"\n"
for c in (1,1000,10000,40000):
    with tempfile.TemporaryDirectory() as d:
        f=pathlib.Path(d)/"p.tn"; f.write_text(prog(c)); src=f.read_text()
        r=[]; rd=[]; ed=[]
        for _ in range(3 if c<40000 else 1):
            t,rep=tn("check",f,"copy_00000"); r.append(t)
            t,old=tn("read",f,"copy_00000"); rd.append(t)
            old=old["blocks"][0]
            new=old["text"].replace("  xor ecx, ecx\n  test rdx, rdx\n","  test rdx, rdx\n  mov ecx, 0\n")
            t,rep=tn("edit",f,"copy_00000","--as","timer","--base",old["rev"],text=new); assert rep.get("applied"),rep; ed.append(t)
            f.write_text(src); [p.unlink() for p in pathlib.Path(d).glob("*.log")]
        print(c, "blocks", src.count("\n"), "lines: named check %.2f read %.2f edit %.2f"%tuple(map(statistics.median,(r,rd,ed))),flush=True)
