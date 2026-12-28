import sys,json;sys.path.insert(0,__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'..'))
import chk
f=sys.argv[1]
try:
    b=chk.parse(f);l,e=chk.check(b,{});print('level',l,'|',(e.code,e.msg,e.cex) if e else 'no errors')
    print('integrity',chk.integrity(b,{}))
except Exception as x: print('CHECKER CRASH (not a verdict):',type(x).__name__,x)
