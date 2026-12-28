"""Break Tenon on purpose, one line at a time, in a copy under /tmp, and see whether the tests notice."""
import subprocess,os,re
from pathlib import Path
src=str(Path(__file__).resolve().parents[2]);d='/tmp/sab'
subprocess.run(['cp','-r',src,d]) if not os.path.exists(d) else None
S=[('src/model.rs','let of_sub = |a, r| neg(and(xor(a, b), xor(a, r)));','let of_sub = |a, r| neg(and(xor(a, b), xor(b, r)));','hardware'),
('src/model.rs','Cond::Be => disj(get(f.cf), get(f.zf))','Cond::Be => get(f.cf)','hardware'),
('src/model.rs','32 => zx(64, v),','','hardware'),
('src/encode.rs','if low8 {\n        rex |= 0x40;','if false {\n        rex |= 0x40;','encoder'),
('src/encode.rs','0 if m.base & 7 != 5','0','encoder'),
('src/model.rs','conj(ule(s, bytes), ule(off, sub(bytes, s)))','ule(add(off, s), bytes)','programs'),
('src/symex.rs','st.regs[*r as usize] = forget(','let _ = forget(','programs'),
('src/symex.rs','st.mem[*r] = arr_var();','','programs'),
('src/symex.rs','Fact { mem: true, ..Fact::new(is) }','Fact { mem: false, ..Fact::new(is) }','programs'),
('src/term.rs','_ if a == b => bool(false),\n        _ => mk(N::Ult','_ if a == b => bool(true),\n        _ => mk(N::Ult','terms'),
('src/flow.rs','if i.op.sets_flags() => 0,','if i.op.sets_flags() => 15,','programs'),
('src/flow.rs','if inside(to) && to != h && !inside(from)','if false && inside(to) && to != h && !inside(from)','programs')]

for f,a,b,t in S:
    p=f'{d}/{f}';o=open(p).read();assert o.count(a)>=1,(f,a)
    open(p,'w').write(o.replace(a,b,1))
    r=subprocess.run(['cargo','test','--test',t],cwd=d,timeout=600,capture_output=True,text=True)
    x=r.stdout+r.stderr
    print('CAUGHT' if re.search(r'test result: FAILED',x) else ('COMPILE?' if 'could not compile' in x else 'MISSED'),t,'|',a[:50].replace('\n',' '),'|',[l for l in x.splitlines() if l.endswith('FAILED')][:3],flush=True)
    open(p,'w').write(o)
