"""How many solver questions change after an edit. Run from the repository root.

TENON_LOGGED names a checker built from a copy of the repository in which `Solver::sat`
in src/solve.rs also prints `Q HASH MILLISECONDS VERDICT` to standard error for each
question it asks, where HASH is a hash of the whole question text.
"""
import subprocess,os,re,pathlib,concurrent.futures as cf
def q(text,tag):
    p=pathlib.Path(f"/tmp/ru_{tag}.tn"); p.write_text(text)
    r=subprocess.run([os.environ["TENON_LOGGED"],"check",p],capture_output=True,text=True)
    return [(a,int(b)) for _,a,b,_ in (l.split() for l in r.stderr.splitlines() if l.startswith("Q"))], '"level":"L2"' in r.stdout
D="bench/solutions/tenon/"
def last(t,a,b): i=t.rindex(a); return t[:i]+b+t[i+len(a):]
# Edits that change what the code computes on the way, not only its spelling.
def need(t,a,b,lst=False):
    assert a in t,a
    return last(t,a,b) if lst else t.replace(a,b,1)
E=[("delete_range",lambda t:need(t,"  mov byte [rdi + rcx], 0\n","  mov byte [rdi + rcx], 1\n"),"break the fill"),
   ("delete_range",lambda t:need(t,"  movzx r10d, byte [r9 + rcx]\n","  movzx r10d, byte [rdi + rcx]\n"),"break the move"),
   ("copy_line",lambda t:need(t,"  mov byte [rdi + rcx], 0\n","  mov byte [rdi + rcx], 1\n"),"break the fill"),
   ("delete_range",lambda t:need(t,"  inv rcx < len\n","  inv rcx <= len - 1\n"),"reword an inv")]
def job(k):
    n,f,w=E[k]; t=open(D+n+".tn").read(); u=f(t)
    a,_=q(t,f"{k}a"); b,ok=q(u,f"{k}b"); s={x for x,_ in a}
    return f"{n} {w}: L2={ok} {len(b)} questions {sum(m for _,m in b)} ms; new {sum(x not in s for x,_ in b)}, {sum(m for x,m in b if x not in s)} ms, longest new {max([m for x,m in b if x not in s]or[0])}"
with cf.ThreadPoolExecutor(2) as p:
    for r in p.map(job,range(len(E))): print(r)
