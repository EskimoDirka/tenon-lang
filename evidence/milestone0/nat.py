"""Throwaway: assemble samples with nasm, run next to a PROT_NONE guard page."""
import re,subprocess,ctypes,mmap,os,random
from chk import parse
D=os.path.join(os.path.dirname(os.path.abspath(__file__)),'')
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
L=[build([f'try{i}_a1'],__import__('tempfile').mkdtemp()+f'/n{i}') for i in range(1,6)]
libc=ctypes.CDLL(None);libc.mmap.restype=ctypes.c_void_p;libc.mmap.argtypes=[ctypes.c_void_p,ctypes.c_size_t]+[ctypes.c_int]*3+[ctypes.c_long]
libc.mprotect.argtypes=[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_int]
def guarded():
    p=libc.mmap(None,8192,3,0x22,-1,0);assert libc.mprotect(p+4096,4096,0)==0;return p+4096
A,B=guarded(),guarded();P=ctypes.c_void_p;U=ctypes.c_uint64
rng=random.Random(3);k=0
for lib in L:
    for n in list(range(70))+[255,4096]:
        s=bytes(rng.randrange(256) for _ in range(n));ctypes.memmove(B-n,s,n);lib.copy(P(A-n),P(B-n),U(n));assert ctypes.string_at(A-n,n)==s;k+=1
print('native ok',k)
