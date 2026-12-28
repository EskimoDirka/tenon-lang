"""Throwaway feasibility check for the Tenon v0.1 samples. NOT the Tenon compiler.
Path-enumerating VC generator over 64-bit bitvectors, one array per region."""
import re,sys,time,itertools,os
from z3 import *
B=lambda v:BitVecVal(v,64)
MAX=2**64-1
SUB={}
for i,(q,d,w,b) in enumerate([('rax','eax','ax','al'),('rcx','ecx','cx','cl'),('rdx','edx','dx','dl'),('rbx','ebx','bx','bl'),('rsi','esi','si','sil'),('rdi','edi','di','dil'),('rsp','esp','sp','spl'),('rbp','ebp','bp','bpl')]+[(f'r{k}',f'r{k}d',f'r{k}w',f'r{k}b') for k in range(8,16)]):
    SUB[q]=(q,64);SUB[d]=(q,32);SUB[w]=(q,16);SUB[b]=(q,8)
class Rej(Exception):
    def __init__(s,code,msg,cex=None): super().__init__(msg); s.code=code; s.msg=msg; s.cex=cex
class Block: pass
def parse(path):
    b=Block(); b.ins=[];b.outs=[];b.clob=[];b.need=[];b.give=[];b.defs={};b.code=[];b.stack=0;body=False
    for ln,l in enumerate(open(path),1):
        t=l.strip()
        if not t: continue
        if t=='{': body=True;continue
        if t=='}': break
        if not body:
            k,_,r=t.partition(' ')
            if k=='block': b.name=r
            elif k=='in' or k=='out':
                reg,rest=r.split(' = ');nm,ty=rest.split(': ',1);(b.ins if k=='in' else b.outs).append((reg,nm,ty))
            elif k=='clobber': b.clob=r.split(', ')
            elif k=='stack': b.stack=int(r)
            elif k=='need': b.need.append(r)
            elif k=='give': b.give.append(r)
            elif k=='def': n,e=r.split(' = ',1); b.defs[n]=e
        else:
            if t.startswith('loop @'): b.code.append(['loop',t[6:],[],None,ln])
            elif t.startswith('inv '): b.code[-1][2].append(t[4:])
            elif t.startswith('dec '): b.code[-1][3]=t[4:]
            elif t.startswith('@'): b.code.append(['label',t[1:-1],ln])
            else:
                m,_,r=t.partition(' '); b.code.append(['ins',m,re.split(r', (?![^\[]*\])',r) if r else [],ln])
    b.labels={c[1]:i for i,c in enumerate(b.code) if c[0] in('loop','label')}
    return b
TOK=re.compile(r'\s*(=>|&&|\|\||==|!=|<=|>=|\.\.|[-+*!<>()\[\]:]|\w+)')
class Q:  # forall var in lo..hi: body(var)
    def __init__(s,lo,hi,f): s.lo,s.hi,s.f=lo,hi,f
class Ex:
    """env: name->BV; mems: name->(array,len,elemsz); old mems"""
    def __init__(s,src,env,mem,old,defs):
        s.t=TOK.findall(src);s.i=0;s.env=env;s.mem=mem;s.old=old;s.defs=defs;s.wd=[];s.guard=[]
    def pk(s): return s.t[s.i] if s.i<len(s.t) else None
    def nx(s): s.i+=1; return s.t[s.i-1]
    def need(s,c): s.wd.append(Implies(And(*s.guard),c) if s.guard else c)
    def top(s): # returns list of (guards, prop or Q)
        a=s.imp(); return a
    def imp(s):
        if s.pk()=='forall': return s.fa()
        a=s.orr()
        if s.pk()=='=>':
            s.nx(); s.guard.append(a); r=s.imp(); s.guard.pop()
            if isinstance(r,Q): f=r.f; return Q(r.lo,r.hi,lambda i,f=f,a=a:Implies(a,f(i)))
            return Implies(a,r)
        return a
    def fa(s):
        s.nx();v=s.nx();assert s.nx()=='in';lo=s.arith();assert s.nx()=='..';hi=s.arith();assert s.nx()==':'
        start=s.i;env=s.env;
        def f(k):
            e=Ex('',dict(env,**{v:k}),s.mem,s.old,s.defs);e.t=s.t;e.i=start;r=e.imp();s.end=e.i;return r
        k=FreshConst(BitVecSort(64));e=Ex('',dict(env,**{v:k}),s.mem,s.old,s.defs);e.t=s.t;e.i=start;e.guard=s.guard+[ULE(lo,k),ULT(k,hi)];e.imp();s.wd+=e.wd;s.i=e.i
        return Q(lo,hi,f)
    def orr(s):
        a=s.andd()
        while s.pk()=='||':
            s.nx();s.guard.append(Not(a));b=s.andd();s.guard.pop();a=Or(a,b)
        return a
    def andd(s):
        a=s.cmp();n=0
        while s.pk()=='&&':
            s.nx();s.guard.append(a);n+=1;a=And(a,s.cmp())
        for _ in range(n): s.guard.pop()
        return a
    def cmp(s):
        if s.pk()=='!': s.nx(); return Not(s.cmp())
        a=s.arith();o=s.pk()
        ops={'==':lambda x,y:x==y,'!=':lambda x,y:x!=y,'<':ULT,'<=':ULE,'>':UGT,'>=':UGE}
        if o in ops: s.nx();return ops[o](a,s.arith())
        return a
    def arith(s):
        a=s.mul()
        while s.pk() in('+','-'):
            o=s.nx();b=s.mul()
            if o=='+': s.need(ULE(a,a+b));a=a+b
            else: s.need(ULE(b,a));a=a-b
        return a
    def mul(s):
        a=s.atom()
        while s.pk()=='*': s.nx();b=s.atom();s.need(BVMulNoOverflow(a,b,False));a=a*b
        return a
    def atom(s):
        t=s.nx();mem=s.mem
        if t=='(': r=s.imp();assert s.nx()==')';return r
        if t=='old': mem=s.old;t=s.nx()
        if t=='MAX': return B(MAX)
        if t.isdigit(): return B(int(t))
        if s.pk()=='[':
            s.nx();i=s.arith();assert s.nx()==']';arr,ln=mem[t];s.need(ULT(i,ln));return ZeroExt(56,Select(arr,i))
        if t in s.defs:
            e=Ex(s.defs[t],s.env,s.old,s.old,s.defs);e.guard=list(s.guard);r=e.imp();s.wd+=e.wd;return r
        return s.env[t]
stats=[]
def solve(asm,goal,insts):
    """asm: list of prop/Q ; goal prop/Q. QF by deterministic instantiation."""
    s=Solver();s.set('rlimit',50_000_000)
    ks=list(insts)
    if isinstance(goal,Q):
        k=FreshConst(BitVecSort(64),'k');ng=And(ULE(goal.lo,k),ULT(k,goal.hi),Not(goal.f(k)));ks=[k]+ks
    else: ng=Not(goal)
    for a in asm:
        if isinstance(a,Q):
            for t in ks: s.add(Implies(And(ULE(a.lo,t),ULT(t,a.hi)),a.f(t)))
        else: s.add(a)
    s.add(ng);t0=time.time();r=s.check();dt=time.time()-t0
    stats.append((dt,s.to_smt2(),str(r)))
    return r,(s.model() if r==sat else None)
class St: pass
def tyreg(ty): return re.match(r'&(mut )?\[u8; (.*)\]$',ty)
class V:
    def __init__(s,b,lib,level):
        s.b,s.lib,s.level=b,lib,level;s.nvc=0
        s.ghost={};s.reg0={};s.mem0={};s.hyp=[];s.W=set()
        for r,n,ty in b.ins:
            q,w=SUB[r]
            if not tyreg(ty): s.ghost[n]=BitVec(n,64); 
            if not tyreg(ty) and w<64: s.hyp.append(ULT(s.ghost[n],B(1<<w)))
        s.region={}
        for r,n,ty in b.ins:
            m=tyreg(ty);q,w=SUB[r]
            if m:
                ln=s.ghost.get(m[2]) if not m[2].isdigit() else B(int(m[2]))
                s.region[n]=(ln,bool(m[1]));s.mem0[n]=(Array('m_'+n,BitVecSort(64),BitVecSort(8)),ln);s.reg0[q]=('ptr',n,B(0),64)
            else: s.reg0[q]=('int',s.ghost[n] if w==64 else Concat(FreshConst(BitVecSort(64-w),'junk'),Extract(w-1,0,s.ghost[n])),w)
        for e in b.need: s.hyp.append(s.ex(e,s.ghost,s.mem0,s.hyp,'need'))
    def vc(s,asm,goal,ins,code,msg):
        s.nvc+=1;r,m=solve(asm,goal,ins)
        if r==unsat: return
        c={k:m.eval(v,model_completion=True).as_long() for k,v in s.ghost.items()} if m else None
        raise Rej(code if r==sat else 'UNKNOWN',msg,c)
    def ex(s,e,env,mem,asm,what,ins=()):
        x=Ex(e,env,mem,s.mem0,s.b.defs);r=x.imp();assert x.i==len(x.t),(e,x.t[x.i:])
        for w in x.wd: s.vc(asm,w,ins,'C-UNDEF',f'{what} `{e}` can be undefined (overflow or index out of range)')
        return r
    def functional(s,e): return bool(re.search(r'\w\[',e)) or any(re.search(r'\b'+d+r'\b',e) and '[' in v for d,v in s.b.defs.items())
    def run(s):
        s.explore(0,dict(s.reg0),dict(s.mem0),list(s.hyp),[],None,{})
        done=set();
        while len(done)<len(s.loops_seen):
            for i in list(s.loops_seen):
                if i in done: continue
                done.add(i);s.fromloop(i)
        used=s.W-{SUB[r][0] for r,_,_ in s.b.outs}
        dec={SUB[c][0] for c in s.b.clob if c!='flags'}
        if used-dec: raise Rej('E-CLOBBER',f'writes {sorted(used-dec)} but does not declare it')
        if dec-used: raise Rej('E-CLOBBER-EXTRA',f'declares {sorted(dec-used)} but never writes it')
        return s.nvc
    loops_seen=None
    def lwr(s,i): # registers/regions written in the loop starting at i: conservatively up to last back edge
        end=max(j for j,c in enumerate(s.b.code) if c[0]=='ins' and c[1][0]=='j' and c[2][0]=='@'+s.b.code[i][1])
        R=set();M=set()
        for c in s.b.code[i:end+1]:
            if c[0]!='ins':continue
            if c[1]=='call': raise NotImplementedError
            if c[1] in('mov','movzx','add','sub','xor','lea','and'):
                if '[' in c[2][0]: M.add(SUB[re.search(r'\[(\w+)',c[2][0])[1]][0])
                else: R.add(SUB[c[2][0]][0])
        return R,M
    def fromloop(s,i):
        reg0,mem0=s.loops_seen[i];R,M=s.lwr(i);reg=dict(reg0);mem=dict(mem0);asm=list(s.hyp)
        for r in R: reg[r]=('int',FreshConst(BitVecSort(64),r),64) if reg0.get(r,('junk',))[0]=='int' else (reg0[r] if r in reg0 else ('junk',))
        for r in reg0:
            if r not in R and reg0[r][0]=='int': pass
        for m in M:
            n=reg0[m][1];mem[n]=(FreshConst(ArraySort(BitVecSort(64),BitVecSort(8)),'h_'+n),mem0[n][1])
        # values computed before the loop and unchanged by it stay known (same term)
        env=s.env(reg)
        for e in s.b.code[i][2]:
            if s.level==0 and s.functional(e): continue
            asm.append(s.ex(e,env,mem,asm,'inv'))
        d=s.ex(s.b.code[i][3],env,mem,asm,'dec')
        s.explore(i+1,reg,mem,asm,[],(i,d),{})
    def env(s,reg):
        e=dict(s.ghost)
        for r,v in reg.items():
            if v[0]=='int': e[r]=v[1]
        return e
    def explore(s,pc,reg,mem,asm,ins,cur,fl):
        if s.loops_seen is None: s.loops_seen={}
        code=s.b.code
        while True:
            c=code[pc]
            if c[0]=='label': pc+=1;continue
            if c[0]=='loop': return s.atloop(pc,reg,mem,asm,ins,cur)
            _,m,a,ln=c;at=f'line {ln}: {m} {", ".join(a)}'
            if m=='ret':
                env=s.env(reg)
                for r,n,ty in s.b.outs:
                    q,_w=SUB[r]
                    if reg.get(q,('junk',))[0]!='int': raise Rej('E-OUT',f'{r} not set')
                    env[n]=reg[q][1]
                if s.level>=2:
                    for e in s.b.give: s.vc(asm,s.ex(e,env,mem,asm,'give',ins),ins,'E-GIVE',f'`{e}` fails at {at}')
                return
            if m=='jmp': pc=code_t(s,a[0]);continue
            if m[0]=='j':
                cond=s.cond(m,fl,at);t=s.b.labels[a[0][1:]]
                s.go(t,pc,reg,mem,asm+[cond],ins,cur,fl)
                asm=asm+[Not(cond)];pc+=1;continue
            if m=='call': 
                reg,mem,asm,ins=s.call(a[0],reg,mem,asm,ins,at);fl={};pc+=1;continue
            if m in('mov','movzx','lea'):
                v=s.rd(a[1],reg,mem,asm,ins,at,SUB[a[0]][1] if '[' not in a[0] else 8)
                if '[' in a[0]: mem=s.wr(a[0],v,reg,mem,asm,ins,at)
                else: s.set(reg,a[0],v)
            elif m in('add','sub','xor','and','cmp','test'):
                w=SUB[a[0]][1] if '[' not in a[0] else 8
                if m=='xor' and a[0]==a[1]: x=y=BitVecVal(0,w)
                else:
                    x=s.rd(a[0],reg,mem,asm,ins,at,w);y=s.rd(a[1],reg,mem,asm,ins,at,w)
                if isinstance(x,tuple) and m=='add': s.set(reg,a[0],('ptr',x[1],x[2]+y,64));fl={}
                else:
                    if isinstance(x,tuple) or isinstance(y,tuple): raise Rej('E-PTR',at)
                    z={'add':x+y,'sub':x-y,'xor':x^y,'and':x&y,'cmp':x-y,'test':x&y}[m]
                    cf={'add':ULT(x+y,x),'sub':ULT(x,y),'cmp':ULT(x,y)}.get(m,BoolVal(False))
                    fl={'zf':z==0,'cf':cf}
                    if m not in('cmp','test'): s.set(reg,a[0],z)
            else: raise Rej('E-INSTR',f'{m} is not in the allowlist')
            pc+=1
    def cond(s,m,fl,at):
        if not fl: raise Rej('E-FLAG',at)
        z,c=fl['zf'],fl['cf'];return {'je':z,'jne':Not(z),'jb':c,'jae':Not(c),'jbe':Or(c,z),'ja':And(Not(c),Not(z))}[m]
    def go(s,t,pc,reg,mem,asm,ins,cur,fl):
        if t<=pc and s.b.code[t][0]!='loop': raise Rej('E-BACK','backward jump to a plain label')
        s.explore(t,dict(reg),dict(mem),asm,ins,cur,fl)
    def atloop(s,i,reg,mem,asm,ins,cur):
        env=s.env(reg);c=s.b.code[i];have=list(asm)
        for e in c[2]:
            if s.level==0 and s.functional(e): continue
            g=s.ex(e,env,mem,have,'inv',ins);s.vc(have,g,ins,'E-INV',f'`{e}` not '+('preserved' if cur and cur[0]==i else 'true on entry'));have.append(g)
        if cur and cur[0]==i:
            if s.level>=2:
                d=s.ex(c[3],env,mem,have,'dec',ins);s.vc(have,ULT(d,cur[1]),ins,'E-DEC','measure does not shrink')
        elif i not in s.loops_seen: s.loops_seen[i]=(dict(reg),dict(mem))
        else:  # every other way in must agree on whatever the loop does not write, or the base state is unsound
            r0,m0=s.loops_seen[i];R,M=s.lwr(i);wm={r0[m][1] for m in M}
            same=lambda x,y:x is not None and y is not None and len(x)==len(y) and all(p.eq(q) if hasattr(p,'eq') else p==q for p,q in zip(x,y))
            for r in set(r0)|set(reg):
                if r not in R and not same(r0.get(r),reg.get(r)): r0[r]=('junk',)
            for n in m0:
                if n not in wm and not m0[n][0].eq(mem[n][0]): raise NotImplementedError('join of memory')
    def ea(s,o,reg):
        x=re.search(r'\[(.*)\]',o)[1].split(' + ');off=B(0);p=None
        for t in x:
            if t.isdigit(): off=off+int(t);continue
            v=reg.get(t,('junk',))
            if v[0]=='ptr': p=v[1];off=off+v[2]
            elif v[0]=='int': off=off+v[1]
            else: raise Rej('E-JUNK',t)
        if p is None: raise Rej('E-PTR',f'{o} has no pointer')
        return p,simplify(off)
    def acc(s,o,reg,mem,asm,ins,at,write):
        p,off=s.ea(o,reg);ln,mut=s.region[p]
        if write and not mut: raise Rej('E-WRITE',f'{p} is read-only: {at}')
        s.vc(asm,ULT(off,ln),ins,'E-BOUNDS',f'{"write" if write else "read"} past {p} at {at}');ins.append(off);return p,off
    def rd(s,o,reg,mem,asm,ins,at,w):
        if re.match(r'-?\d+$',o): return BitVecVal(int(o),w)
        if '[' in o:
            p,off=s.acc(o,reg,mem,asm,ins,at,False);v=Select(mem[p][0],off);return v if w==8 else ZeroExt(w-8,v)
        q,rw=SUB[o];v=reg.get(q,('junk',))
        if v[0]=='junk' or v[-1]<rw: raise Rej('E-JUNK',f'{o} has no known value: {at}')
        return v if v[0]=='ptr' else (v[1] if rw==64 else Extract(rw-1,0,v[1]))
    def wr(s,o,v,reg,mem,asm,ins,at):
        p,off=s.acc(o,reg,mem,asm,ins,at,True);s.W.add('mem');s.W.discard('mem')
        return dict(mem,**{p:(Store(mem[p][0],off,v),mem[p][1])})
    def set(s,reg,o,v):
        q,w=SUB[o];s.W.add(q)
        if isinstance(v,tuple): reg[q]=v;return
        if w==32: v=ZeroExt(32,v)
        elif w==8: v=Concat(Extract(63,8,reg[q][1]),v)
        reg[q]=('int',simplify(v),64)
    def call(s,n,reg,mem,asm,ins,at):
        c=s.lib[n];env={};view={};asm=list(asm);ins=list(ins)
        for r,g,ty in c.ins:
            v=reg.get(SUB[r][0],('junk',))
            if not tyreg(ty): 
                if v[0]!='int': raise Rej('E-CALL',f'{r} for {n}')
                env[g]=v[1]
        for r,g,ty in c.ins:
            m=tyreg(ty)
            if m:
                v=reg[SUB[r][0]];ln=env[m[2]];p,off=v[1],v[2];L,mut=s.region[p]
                if m[1] and not mut: raise Rej('E-WRITE',at)
                s.vc(asm,And(ULE(ln,L),ULE(off,L-ln)),ins,'E-CALL',f'{n} needs {ln} bytes in {p} at offset {off}: {at}')
                view[g]=(p,off,ln,bool(m[1]))
        ps=[v[0] for v in view.values()];assert len(set(ps))==len(ps)
        old=dict(mem);mem=dict(mem)
        for g,(p,off,ln,mut) in view.items():
            if mut:
                h=FreshConst(ArraySort(BitVecSort(64),BitVecSort(8)),'c_'+p);o=mem[p][0]
                asm.append(Q(B(0),off,lambda k,h=h,o=o:Select(h,k)==Select(o,k)));asm.append(Q(off+ln,s.region[p][0],lambda k,h=h,o=o:Select(h,k)==Select(o,k)));mem[p]=(h,mem[p][1])
        class Sh:  # shifted view
            pass
        k0=BitVec('k0!',64)
        sh=lambda M:{g:(Lambda([k0],Select(M[p][0],k0+off)),ln) for g,(p,off,ln,_) in view.items()}
        # instantiate callee's give at shifted indices through beta-reduction
        for e in c.give:
            x=Ex(e,env,sh(mem),sh(old),c.defs);g=x.imp()
            if isinstance(g,Q): f=g.f;asm.append(Q(g.lo,g.hi,lambda k,f=f:simplify(f(k))))
            else: asm.append(simplify(g))
        for q in c.clob:
            if q=='flags':continue
            reg[SUB[q][0]]=('junk',);s.W.add(SUB[q][0])
        return reg,mem,asm,ins
def code_t(s,l): return s.b.labels[l[1:]]
def integrity(b,lib):
    """vacuity of need; determinacy of give: two outcomes from one input."""
    v=V(b,lib,2);s=Solver();s.add(*[h for h in v.hyp if not isinstance(h,Q)]);out={'vacuous':s.check()!=sat}
    def world(t):
        env=dict(v.ghost);mem={}
        for n,(ln,mut) in v.region.items(): mem[n]=(Array(f'{n}_{t}',BitVecSort(64),BitVecSort(8)),ln) if mut else v.mem0[n]
        for r,n,ty in b.outs: env[n]=BitVec(f'{n}_{t}',64)
        gs=[Ex(e,env,mem,v.mem0,b.defs).imp() for e in b.give];return env,mem,gs
    e1,m1,g1=world('A');e2,m2,g2=world('B');asm=v.hyp+g1+g2;bad=None
    goals=[('out '+n,e1[n]==e2[n]) for _,n,_ in b.outs]+[('mem '+n,Q(B(0),ln,lambda k,n=n:Select(m1[n][0],k)==Select(m2[n][0],k))) for n,(ln,mut) in v.region.items() if mut]
    ins=[e1[n] for _,n,_ in b.outs]+[e2[n] for _,n,_ in b.outs]+[B(0)]
    for nm,g in goals:
        r,m=solve(asm,g,ins)
        if r!=unsat: bad=(nm,str(r),{k:m.eval(x,model_completion=True).as_long() for k,x in v.ghost.items()} if m else None);break
    out['undetermined']=bad;return out
def check(b,lib):
    lvl=None
    for L in(0,2):
        try: n=V(b,lib,L).run();lvl=L
        except Rej as e: return lvl,e
    return lvl,None
if __name__=='__main__':
    D=__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'samples','');lib={'copy':parse(D+'copy.tn')}
    for f in sys.argv[1:]:
        b=parse(D+f+'.tn');stats.clear();t=time.time();lvl,e=check(b,lib);dt=time.time()-t
        print(f'{f:20s}', 'ACCEPT L%s'%lvl if e is None else f'REJECT {e.code} (level reached: {lvl}) {e.msg} cex={e.cex}',f'| {len(stats)} queries, solver {sum(x[0] for x in stats)*1000:.0f} ms, total {dt*1000:.0f} ms')
        print(' '*20,integrity(b,lib))
