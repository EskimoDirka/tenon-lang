"""Throwaway: mutation test by concrete execution on small inputs."""
import re,itertools,copy,random
from chk import parse,SUB,tyreg
D=__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'samples','');M64=2**64-1
class Bad(Exception): pass
def pyx(e,defs):
    for d,v in defs.items(): e=re.sub(r'\b'+d+r'\b','('+v+')',e)
    m=re.match(r'(?:(.*?) => )?forall (\w+) in (.*?)\.\.(.*?): (.*)$',e)
    def c(x):
        x=re.sub(r'old (\w+)\[',r'old_\1[',x);x=x.replace('&&',' and ').replace('||',' or ');x=re.sub(r'!(?!=)',' not ',x);return x.replace('MAX',str(M64))
    if m: s=f'all({c(m[5])} for {m[2]} in range({c(m[3])},{c(m[4])}))';return f'(not ({c(m[1])})) or {s}' if m[1] else s
    if ' => ' in e: a,b=e.split(' => ',1);return f'(not ({c(a)})) or ({c(b)})'
    return c(e)
def run(b,g,mem,fuel=200):
    reg={};old={k:bytes(v) for k,v in mem.items()}
    for r,n,ty in b.ins: reg[SUB[r][0]]=('p',n,0) if tyreg(ty) else g[n]
    pc=0;f={}
    def ea(o):
        p=None;off=0
        for t in re.search(r'\[(.*)\]',o)[1].split(' + '):
            v=int(t) if t.isdigit() else rd(t,64)
            if isinstance(v,tuple): p=v[1];off+=v[2]
            else: off+=v
        off&=M64
        if p is None or off>=len(mem[p]): raise Bad('bounds')
        return p,off
    def rd(o,w):
        if re.match(r'-?\d+$',o): return int(o)&(2**w-1)
        if '[' in o: p,x=ea(o);return mem[p][x]
        q,rw=SUB[o]
        if q not in reg: raise Bad('junk')
        v=reg[q];return v if isinstance(v,tuple) else v&(2**rw-1)
    while True:
        fuel-=1
        if fuel<0: raise Bad('hang')
        c=b.code[pc];pc+=1
        if c[0]!='ins': continue
        m,a=c[1],c[2]
        if m=='ret': return reg,old
        if m[0]=='j':
            t={'jmp':1,'je':f.get('z'),'jne':not f.get('z'),'jb':f.get('c'),'jae':not f.get('c'),'jbe':f.get('c') or f.get('z'),'ja':not(f.get('c') or f.get('z'))}[m]
            if t: pc=b.labels[a[0][1:]]
            continue
        w=8 if '[' in a[0] else SUB[a[0]][1]
        if m in('mov','movzx'):
            v=rd(a[1],w)
            if '[' in a[0]:
                p,x=ea(a[0])
                if not mutable[p]: raise Bad('ro')
                mem[p][x]=v&255;continue
        else:
            x,y=rd(a[0],w) if not(m=='xor' and a[0]==a[1]) else 0,rd(a[1],w) if not(m=='xor' and a[0]==a[1]) else 0
            if isinstance(x,tuple): v=(x[0],x[1],(x[2]+y)&M64)
            else:
                k=2**w-1;v={'add':x+y,'sub':x-y,'cmp':x-y,'and':x&y,'test':x&y,'xor':x^y}[m];f={'z':v&k==0,'c':v>k or v<0};v&=k
            if m in('cmp','test'): continue
        q=SUB[a[0]][0]
        if w==8: v=(reg.get(q,0)&~255)|v
        reg[q]=v
def mutants(b):
    J=['je','jne','jb','jae','jbe','ja'];out=[]
    for i,c in enumerate(b.code):
        if c[0]!='ins': continue
        m,a=c[1],c[2]
        def put(new,why):
            n=copy.deepcopy(b);n.code[i:i+1]=new;n.labels={x[1]:k for k,x in enumerate(n.code) if x[0] in('loop','label')};out.append((why,n))
        if m!='ret': put([],f'delete `{m} {", ".join(a)}`')
        if m in J:
            for j in J:
                if j!=m: put([['ins',j,a,0]],f'{m}->{j}')
        if m in('add','sub','mov') and a[1].isdigit():
            for d in(1,-1): put([['ins',m,[a[0],str(int(a[1])+d)],0]],f'const{d:+d} in `{m} {", ".join(a)}`')
        if m=='add': put([['ins','sub',a,0]],'add->sub')
        if m=='cmp': put([['ins','cmp',a[::-1],0]],'swap cmp')
        if m=='movzx' : put([c,['ins','xor',['eax','1'],0]],'flip a data bit')
        if m=='ret':
            for p,ty in ((r,ty) for r,n,ty in b.ins if tyreg(ty) and tyreg(ty)[1]):
                for x in [g for g,_,t in b.ins if not tyreg(t)]: put([['ins','mov',[f'byte [{p} + {x}]','90'],0],c],f'EXTRA: stray write at [{p}+{x}] before ret')
    return out
def test(b,orig):
    differs=False;killed=None;rng=random.Random(7)
    sc=[(r,n) for r,n,t in b.ins if not tyreg(t)]
    for vals in itertools.product(range(5),repeat=len(sc)):
        g={n:v for (_,n),v in zip(sc,vals)}
        try:
            if not all(eval(pyx(e,b.defs),{},dict(g)) for e in b.need): continue
        except Exception: continue
        for _ in range(2):
            mem={n:bytearray(rng.randrange(256) for _ in range(eval(tyreg(t)[2],{},g))) for _,n,t in b.ins if tyreg(t)}
            m0={k:bytearray(v) for k,v in mem.items()};r0,_o=run(orig,g,m0)
            try: reg,old=run(b,g,mem)
            except Bad as e: return 'killed by safety/termination: '+str(e)
            env=dict(g);env.update({k:v for k,v in mem.items()});env.update({'old_'+k:v for k,v in old.items()})
            if any(SUB[r][0] not in reg for r,_,_ in b.outs): return "killed by safety/termination: junk out"
            for r,n,_t in b.outs: env[n]=reg[SUB[r][0]]
            if mem!=m0 or any(reg.get(SUB[r][0])!=r0.get(SUB[r][0]) for r,_,_ in b.outs): differs=True
            for e in b.give:
                try: ok=eval(pyx(e,b.defs),dict(env),{})
                except IndexError: ok=False
                if not ok: return 'killed by contract'
    return 'SURVIVES, behaviour differs' if differs else 'equivalent on tested inputs'
import collections
for f in ['copy','find_byte','copy_into_weak','copy_into_strong']:
    b=parse(D+f+'.tn');mutable={n:bool(tyreg(t)[1]) for _,n,t in b.ins if tyreg(t)}
    base=test(b,b);res=[]
    # give mutants register-name exprs for r8/rdx (map ghost->reg)
    g2r={n:r for r,n,t in b.ins if not tyreg(t)}
    for why,m in mutants(b):
        for c in m.code:
            if c[0]=='ins': c[2]=[re.sub(r'\+ (\w+)\]',lambda k:'+ '+g2r.get(k[1],k[1])+']',o) for o in c[2]]
        res.append((why,test(m,b)))
    print(f,'| original:',base,'|',dict(collections.Counter(r.split(':')[0] for _,r in res)))
    for w,r in res:
        if r.startswith('SURV'): print('    ',w,'->',r)
