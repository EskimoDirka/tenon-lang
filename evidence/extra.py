import chk
from z3 import *
D=__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'samples','');lib={'copy':chk.parse(D+'copy.tn')}
def t(name,src):
    open(D+'t.tn','w').write(src);b=chk.parse(D+'t.tn');l,e=chk.check(b,lib);print(name,'level',l,(e.code,e.msg,e.cex) if e else 'ok',chk.integrity(b,lib))
c=open(D+'copy.tn').read()
# determined but wrong contract (reverse? constant): body fills with zero
t('wrong-but-determined (writes zeros)',c.replace('dst[i] == src[i]','dst[i] == 0').replace('mov byte [rdi + rcx], al','mov byte [rdi + rcx], 0').replace('  movzx eax, byte [rsi + rcx]\n','').replace('clobber rax, rcx','clobber rcx'))
t('contradictory need',c.replace('  give','  need n < 4 && n > 9\n  give'))
t('undeclared clobber',c.replace('clobber rax, rcx, flags','clobber rcx, flags'))
t('write to src',c.replace('byte [rdi + rcx], al','byte [rsi + rcx], al'))
t('no guard for n=0',c.replace('  test rdx, rdx\n  je @done\n',''))
t('hangs',c.replace('  add rcx, 1\n','').replace('clobber rax, rcx','clobber rax, rcx'))
t('overflowing contract',c.replace('forall i in 0..n: dst','forall i in 0..n + 1: dst',1))
# smallest counterexample for copy_over: minimise n
b=chk.parse(D+'copy_over.tn');v=chk.V(b,lib,0)
for lim in(1,2,4,8):
    v=chk.V(b,lib,0);v.hyp.append(ULE(v.ghost['n'],lim))
    try: v.run();print('n<=',lim,'no cex')
    except chk.Rej as e: print('n<=',lim,e.code,e.msg,e.cex);break
b=chk.parse(D+'read_msg_trusting.tn')
for lim in range(1,5):
    v=chk.V(b,lib,0);v.hyp+=[ULE(v.ghost['len'],lim),ULE(v.ghost['cap'],lim)]
    try: v.run();print('<=',lim,'no cex')
    except chk.Rej as e: print('<=',lim,e.code,e.cex);break
