#!/usr/bin/env python3
# T15 measurement (docs/archive/reports/T15-QUALIFICATION-2026-12-23.md): cold start and
# edit-to-output, rustc route vs Cranelift JIT. T15_CORPORA holds one package
# per name in NAMES: synth100/synth800 (the program written by
# `jit_build_time` in differential.rs, plus a ravum.toml), ledger (apps/ledger
# of origin/ravum-app-ledger), the others copied from apps/ and examples-dogfood/.
import os,sys,time,shutil,subprocess,threading,random,queue,json,re
B=os.path.abspath(os.environ.get('RAVUM_BIN','target/release/ravum-lang'))
R=os.path.abspath(os.environ.get('T15_CORPORA','/var/tmp/t15-qual/bench'))
random.seed(1)
NAMES=['synth100','synth800','ledger','todo','log-report','calc','matrix','workers']
def prepare(n):
    w=R+'/w-'+n; shutil.rmtree(w,ignore_errors=True); shutil.copytree(R+'/'+n,w,ignore=shutil.ignore_patterns('.ravum'))
    p=w+'/src/main.rv'; s=open(p).read()
    if not re.search(r'^use std::io;',s,re.M): s='use std::io;\n'+s
    m=re.search(r'^(pub )?fn main\(.*\{\s*$',s,re.M)
    assert m,n
    head,tail=s[:m.end()],s[m.end():]
    return w,p,(lambda k: head+'\n    io::println("MARK%d");'%k+tail)
def lines(proc,q):
    for l in iter(proc.stdout.readline,b''):
        q.put((time.perf_counter(),l.decode(errors='replace')))
def wait(q,needle,log,limit=60):
    end=time.time()+limit
    while True:
        t,l=q.get(timeout=max(0.1,end-time.time())); log.append(l)
        if l.strip()==needle: return t
def start(args):
    proc=subprocess.Popen([B]+args,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,stdin=subprocess.DEVNULL,start_new_session=True)
    q=queue.Queue(); threading.Thread(target=lines,args=(proc,q),daemon=True).start()
    return proc,q
def stop(proc):
    try: os.killpg(proc.pid,9)
    except ProcessLookupError: pass
    proc.wait()
def pct(v):
    v=sorted(v); import math
    return (v[len(v)//2] if len(v)%2 else (v[len(v)//2-1]+v[len(v)//2])/2), v[math.ceil(.95*len(v))-1], v[0], v[-1]
out={}
for n in NAMES:
    for backend in ['rustc','jit']:
        w,p,text=prepare(n)
        # cold: fresh process, no cache, to the program's first marker
        cold=[]
        for k in range(10):
            shutil.rmtree(w+'/.ravum',ignore_errors=True)
            open(p,'w').write(text(k))
            args=['run',w] if backend=='rustc' else ['watch','--backend','jit',w]
            t0=time.perf_counter(); proc,q=start(args); log=[]
            try: cold.append((wait(q,'MARK%d'%k,log)-t0)*1000)
            except queue.Empty: print('FAIL cold',n,backend,''.join(log[-30:])); raise
            finally: stop(proc)
        res={'cold':pct(cold),'load':os.getloadavg()[0]}
        # edit without polling (rustc only): rerun with a warm cache
        if backend=='rustc':
            rerun=[]
            for k in range(100,120):
                open(p,'w').write(text(k)); t0=time.perf_counter(); proc,q=start(['run',w]); log=[]
                rerun.append((wait(q,'MARK%d'%k,log)-t0)*1000); stop(proc)
            res['rerun']=pct(rerun)
        # edit -> output inside the live watch loop
        open(p,'w').write(text(999))
        args=['watch','--run',w] if backend=='rustc' else ['watch','--backend','jit',w]
        proc,q=start(args); log=[]; wait(q,'MARK999',log); edits=[]; inner=[]
        for k in range(200,221):
            time.sleep(0.3+random.random()*0.25)
            while not q.empty(): q.get()
            tmp=w+'/edit.tmp'; open(tmp,'w').write(text(k)); log=[]
            t0=time.perf_counter(); os.replace(tmp,p)
            try: edits.append((wait(q,'MARK%d'%k,log)-t0)*1000)
            except queue.Empty: print('FAIL edit',n,backend,''.join(log[-30:])); raise
            inner.append(''.join(log))
        stop(proc)
        res['watch']=pct(edits[1:]); res['sample']=inner[-1][:600]
        out[n+'/'+backend]=res
        print(n,backend,{a:(tuple(round(x,1) for x in b) if a in('cold','rerun','watch') else b) for a,b in res.items() if a!='sample'},flush=True)
        if n in('ledger','synth800'): print(res['sample'],flush=True)
print('p50,p95,min,max ms')
