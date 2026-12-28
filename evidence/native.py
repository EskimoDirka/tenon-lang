"""Throwaway: assemble samples with nasm, run next to a PROT_NONE guard page."""
import re,subprocess,ctypes,mmap,os,random
from chk import parse
D=__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'samples','')
def asm(names):
    o='bits 64\ndefault rel\n'
    for f in names:
        b=parse(D+f+'.tn');o+=f'global {b.name}\n{b.name}:\n'
        for c in b.code:
            if c[0]!='ins': o+=f'.{c[1]}:\n'
            else: o+='  '+c[1]+' '+', '.join(c[2]).replace('@','.')+'\n'
    return o
def build(names,out):
    open(out+'.asm','w').write(asm(names));subprocess.check_call(['nasm','-felf64',out+'.asm','-o',out+'.o']);subprocess.check_call(['gcc','-shared','-o',out+'.so',out+'.o','-z','noexecstack'])
    return ctypes.CDLL(out+'.so')
L=build(['copy','find_byte','read_msg','copy_over','copy_into_wipes'],__import__('tempfile').mkdtemp()+'/n')
libc=ctypes.CDLL(None);libc.mmap.restype=ctypes.c_void_p;libc.mmap.argtypes=[ctypes.c_void_p,ctypes.c_size_t]+[ctypes.c_int]*3+[ctypes.c_long]
libc.mprotect.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_int]
def guarded():
    p=libc.mmap(None,8192,3,0x22,-1,0);assert libc.mprotect(p+4096,4096,0)==0;return p+4096
A,B=guarded(),guarded();P=ctypes.c_void_p;U=ctypes.c_uint64
rng=random.Random(1);n_ok=0
for f in('copy','find_byte','read_msg'): getattr(L,f).restype=U
for n in list(range(0,70))+[255,256,1000,4096]:
    s=bytes(rng.randrange(256) for _ in range(n));ctypes.memmove(B-n,s,n)
    L.copy(P(A-n),P(B-n),U(n));assert ctypes.string_at(A-n,n)==s
    w=rng.randrange(256);r=L.find_byte(P(B-n),U(n),ctypes.c_uint8(w));assert r==(s.index(w) if w in s else n)
    for cap in(0,1,17,300):
        ctypes.memset(A-cap,0xEE,cap);r=L.read_msg(P(A-cap),P(B-n),U(n),U(cap))
        ok=n>0 and s[0]<n and s[0]<=cap
        assert r==(s[0] if ok else 2**64-1);assert ctypes.string_at(A-cap,cap)==((s[1:1+s[0]]+b'\xEE'*(cap-s[0])) if ok else b'\xEE'*cap)
    n_ok+=6
print('native ok calls',n_ok)
pid=os.fork()
if pid==0:
    n=16;L.copy_over(P(A-n),P(B-n),U(n));os._exit(0)
print('copy_over exit signal',os.waitpid(pid,0)[1]&127)
