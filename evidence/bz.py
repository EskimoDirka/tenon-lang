import chk,bitwuzla as bw,time
D=__import__('os').path.join(__import__('os').path.dirname(__import__('os').path.abspath(__file__)),'samples','');lib={'copy':chk.parse(D+'copy.tn')}
for f in ['copy','find_byte','read_msg','copy_into_strong']:
    chk.stats.clear();chk.check(chk.parse(D+f+'.tn'),lib);tz=tb=0;bad=0;mx=0;unk=0
    for dt,smt,r in chk.stats:
        tz+=dt;tm=bw.TermManager();o=bw.Options();o.set(bw.Option.PRODUCE_MODELS,True);t=time.time()
        try: p=bw.Parser(tm,o);p.parse(smt.replace('(check-sat)',''),True,False);q=p.bitwuzla();t=time.time();x=str(q.check_sat()).lower();d=time.time()-t;tb+=d;mx=max(mx,d);bad+=not x.endswith(r)
        except Exception as e: unk+=1;err=str(e)[:160]
    print(f,len(chk.stats),'queries | z3 %.0f ms | bitwuzla %.0f ms (max %.0f) | disagree %d | unparsed %d'%(tz*1e3,tb*1e3,mx*1e3,bad,unk),err if unk else '')
