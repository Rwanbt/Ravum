"""G4.1 probes: state type x CLI mode. Run: RAVUM=... G41_WORK=... python3 matrix.py"""

import subprocess, os, sys, threading, queue, time, shutil, json
BIN=os.environ['RAVUM']          # path to the release ravum-lang binary
ROOT=os.environ['G41_WORK']      # scratch directory, outside /tmp if it is small
# name: (decls, type, init-expression)
T={
 'scalars':('', '(i8,u64,i128,f32,f64,bool,char)', "(-1,2,-3,1.5,-0.0,true,'é')"),
 'struct':('struct P { a: i64, b: f64 }','P','P { a: 1, b: 2.5 }'),
 'enum':('enum E { U, T(i64,String), S { x: i64 } }','E','E::T(4, String::from("q"))'),
 'tuple':('','(i64,String)','(1, String::from("t"))'),
 'array':('','[i64;3]','[1,2,3]'),
 'string':('','String','String::from("a\\"b;{}")'),
 'vec-scalar':('','Vec<i64>','mk()'),
 'vec-string':('','Vec<String>','mk()'),
 'vec-struct':('struct P { a: i64, s: String }','Vec<P>','mk()'),
 'option':('','Option<String>','Option::Some(String::from("o"))'),
 'result':('','Result<i64,String>','Result::Err(String::from("e"))'),
 'nested':('struct P { v: Vec<Option<(i64,[String;2])>> }','P','mk()'),
 'map':('','Map<String,i64>','mk()'),
 'arena':('','Arena<i64>','mk()'),
 'generic':('struct G<T> { x: T }','G<i64>','G { x: 1 }'),
 'ref-static':('',"&'static str",'"lit"'),
 'recursive':('struct N { k: Vec<N>, v: i64 }','N','N { k: Vec::new(), v: 3 }'),
 'channel':('','Channel<i64>','Channel::bounded(1)'),
 'tcp-listener':('','Option<TcpListener>','Option::None'),
 'join-handle':('','Option<JoinHandle<i64>>','Option::None'),
 'large-array':('','[i64;5000]','[7; 5000]'),
}
MK={
 'vec-scalar':'let mut v: Vec<i64> = Vec::new(); v.push(1); v.push(2); v',
 'vec-string':'let mut v: Vec<String> = Vec::new(); v.push(String::from("x")); v.push(String::from("")); v',
 'vec-struct':'let mut v: Vec<P> = Vec::new(); v.push(P { a: 1, s: String::from("s") }); v',
 'nested':'let mut v: Vec<Option<(i64,[String;2])>> = Vec::new(); v.push(Option::None); v.push(Option::Some((1,[String::from("a"),String::from("b")]))); P { v: v }',
 'map':'let mut m: Map<String,i64> = Map::new(); let _o = m.insert(String::from("k"), 1); m',
 'arena':'let mut a: Arena<i64> = Arena::new(); let _i = a.insert(5); a',
}
def prog(name, ver='v1', extra=False, mode='step'):
  d,ty,init=T[name]
  mk=('fn mk() -> %s effects(alloc) { %s }\n'%(ty,MK[name])) if name in MK else ''
  eff='effects(alloc)'
  if mode=='step':
    s='use std::io;\n'+d+'\n'
    if extra: s+='struct Before { v: %s, n: i64 }\nstruct State { v: %s, n: i64, extra: i64 }\n'%(ty,ty)
    else: s+='struct State { v: %s, n: i64 }\n'%ty
    s+=mk
    s+='fn init() -> State %s { State { v: %s, n: 0%s } }\n'%(eff,init,', extra: 9' if extra else '')
    if extra: s+='fn migrate(old: Before) -> State effects(alloc) { State { v: old.v, n: old.n, extra: 9 } }\n'
    s+='fn step(state: State, line: String) -> State effects(io, alloc) { io::println("%s"); State { v: state.v, n: state.n + 1%s } }\n'%(ver,', extra: state.extra' if extra else '')
    s+='fn main() -> () effects() { }\n'
    return s
os.makedirs(ROOT,exist_ok=True)
def pkg(dirn, files):
  p=ROOT+'/'+dirn; shutil.rmtree(p,ignore_errors=True); os.makedirs(p+'/src')
  open(p+'/ravum.toml','w').write('[package]\nname = "p_%s"\nversion = "0.1.0"\nedition = "core-1.0"\n'%dirn.replace('-','_'))
  for k,v in files.items(): open(p+'/src/'+k,'w').write(v)
  return p
def check(p,*a):
  r=subprocess.run([BIN,'check',*a,p],capture_output=True,text=True,timeout=120)
  return r.returncode, ' | '.join(l for l in (r.stdout+r.stderr).splitlines() if l.startswith('error'))[:300]
class S:
  def __init__(s,p):
    s.p=subprocess.Popen([BIN,'watch','--reload',p],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    s.q=queue.Queue(); s.log=[]
    for st in (s.p.stdout,s.p.stderr):
      threading.Thread(target=lambda st=st:[s.q.put(l.rstrip('\n')) for l in st],daemon=True).start()
  def wait(s,pred,t=90):
    end=time.time()+t
    while time.time()<end:
      try: l=s.q.get(timeout=0.2)
      except queue.Empty:
        if s.p.poll() is not None and s.q.empty(): break
        continue
      s.log.append(l)
      if pred(l): return l
    raise RuntimeError('timeout: '+' | '.join(s.log[-6:])[:500])
  def send(s,x): s.p.stdin.write(x+'\n'); s.p.stdin.flush()
  def close(s):
    s.p.stdin.close(); l=s.wait(lambda l:'final state' in l); s.p.wait(10); return l.split('final state ',1)[1]
def edit(p,src): time.sleep(0.05); open(p+'/src/main.rv','w').write(src)
def session(name,v2,label):
  p=pkg(name+'-'+label,{'main.rv':prog(name)}); s=S(p)
  try:
    s.send('a'); s.wait(lambda l:l=='v1')
    if v2 is None: s.send('b'); s.wait(lambda l:l=='v1')
    else:
      edit(p,v2); l=s.wait(lambda l:'applied' in l or 'refused' in l or 'kept' in l or 'error' in l)
      s.send('b'); s.wait(lambda x:x in('v1','v2'))
    return s.close(), [x for x in s.log if x.startswith('reload') or x.startswith('[ravum')]
  finally:
    s.p.kill()

T['i32-f32-bool-arrays']=('struct F { a: [f32;4], b: bool, c: i32, d: u32 }','F','F { a: [0.0;4], b: true, c: 1, d: 2 }')
T['i64-field']=('','i64','1')
T['i128x3000']=('','[i128;3000]','[7; 3000]')
T['enum-scalar']=('enum E { U, T(i64,i64), S { x: i64 } }','E','E::T(4, 5)')
T['option-scalar']=('','Option<i64>','Option::Some(3)')
T['result-scalar']=('','Result<i64,i32>','Result::Err(3)')
T['array-of-struct']=('struct P { a: i64 }','[P;2]','[P { a: 1 }, P { a: 2 }]')
def run(*a,**k): return subprocess.run([BIN,*a],capture_output=True,text=True,timeout=300,**k)
def errs(r,n=2): return [l for l in r.stderr.splitlines() if l.startswith('error')][:n]

print('== build (native publication), check --reload, watch --reload')
for n in [x for x in T if x!='i128x3000']:
  p=pkg(n,{'main.rv':prog(n)}); b=run('build',p); c=check(p,'--reload')
  res={'build':(b.returncode,errs(b,1)),'reload':c}
  if c[0]==0:
    try:
      a,_=session(n,None,'base'); e,log=session(n,prog(n,'v2'),'edit')
      res['edit']=('same final state' if a==e else 'DIFF', log[-4:-1], len(e))
      m,log=session(n,prog(n,'v2',extra=True),'mig')
      res['migrate']=('state preserved' if m.replace('9;}','}',1)==a else 'DIFF', [l for l in log if 'applied' in l or 'refused' in l][:2])
    except Exception as ex: res['session']='FAIL '+str(ex)[:300]
  print(n,json.dumps(res),flush=True)

print('== single types under watch --reload (scalars, tuple arity)')
def one(ty,init):
  T['x']=('',ty,init); p=pkg('x',{'main.rv':prog('x')}); c=check(p,'--reload')
  r=run('watch','--reload',p,input='a\n')
  print(ty,'check',c[0],'watch',r.returncode,[l for l in r.stderr.splitlines() if l.startswith('error') or 'final state' in l][:2],flush=True)
for ty,init in [('i8','-1'),('u64','2'),('i128','-3'),('u128','3'),('isize','1'),('usize','1'),('f32','1.5'),('f64','2.5'),('bool','true'),('char',"'é'"),('()','()'),('Vec<char>','Vec::new()'),('Option<char>',"Option::Some('z')")]:
  one(ty,init)
for k in (1,2,6,7,13):
  c=',' if k==1 else ''
  one('(%s%s)'%(','.join(['i64']*k),c),'(%s%s)'%(','.join(['1']*k),c))
del T['x']

print('== resources')
for ty,init in [('Option<Sender<i64>>','Option::None'),('Option<Receiver<i64>>','Option::None'),('Option<TcpStream>','Option::None'),('Option<CHandle>','Option::None'),('Option<HttpRequest>','Option::None'),('Option<Channel<i64>>','Option::None'),('&str','"lit"'),('&i64','&1')]:
  s='use std::sync;\nstruct State { v: %s }\nfn init() -> State effects() { State { v: %s } }\nfn step(state: State, line: String) -> State effects() { state }\nfn main() -> () effects() { }\n'%(ty,init)
  print(ty,check(pkg('r',{'main.rv':s}),'--reload'),flush=True)

print('== 13-tuple in a struct field, no reload involved')
for k in (12,13):
  s='struct S { v: (%s) }\nfn main() -> () effects() { let _s: S = S { v: (%s) }; }\n'%(','.join(['i64']*k),','.join(['1']*k))
  p=pkg('s%d'%k,{'main.rv':s}); b=run('build',p); print(k,'check',check(p)[0],'build',b.returncode,errs(b),flush=True)

print('== DSP block state (check --dsp-block, build --emit dsp-block)')
S_=list(T.items())+[(t,('','' if False else t,i)) for t,i in [('i32','1'),('u32','1'),('f64','0.0'),('bool','true'),('u8','1'),('[f32;4]','[0.0;4]'),('[f32;20000]','[0.0;20000]')]]
for n,(d,ty,init) in S_:
  mk=('fn mk() -> %s effects(alloc) { %s }\n'%(ty,MK[n])) if n in MK else ''
  s=d+'\nstruct State { v: %s, n: i32 }\n'%ty+mk+'fn init() -> State effects(%s) { State { v: %s, n: 0 } }\n'%('alloc',init)+'fn process_sample(state: &mut State, input: f32) -> f32 effects() { state.n = state.n.wrapping_add(1); input }\n'
  p=pkg('dsp',{'lib.rv':s}); c=check(p,'--dsp-block')
  b=run('build','--emit','dsp-block',p).returncode if c[0]==0 else None
  print('DSP',n,c[0],c[1][:160],'build',b,flush=True)

print('== watch --backend jit, heap state (CLI wording)')
s='struct State { v: String }\nfn init() -> State effects(alloc) { State { v: String::from("a") } }\nfn process_sample(state: &mut State, input: f32) -> f32 effects() { input }\n'
r=run('watch','--backend','jit','--max-rebuilds','0',pkg('jitcli',{'lib.rv':s})); print(r.returncode,r.stdout+r.stderr)

print('== state above 16 MiB across a reload')
s='use std::io;\nstruct State { v: String, n: i64 }\nfn init() -> State effects(alloc) { State { v: String::new(), n: 0 } }\nfn step(state: State, line: String) -> State effects(io, alloc) { io::println("v1"); let mut v: String = state.v; v.push_str(&line); State { v: v, n: state.n + 1 } }\nfn main() -> () effects() { }\n'
p=pkg('big',{'main.rv':s}); x=S(p)
try:
  for i in range(3): x.send('z'*9000000); x.wait(lambda l:l=='v1',120)
  edit(p,s.replace('"v1"','"v2"')); print(x.wait(lambda l:'applied' in l or 'refused' in l,120))
  x.send(''); x.wait(lambda l:l in ('v1','v2'),120); f=x.close(); print('final state bytes',len(f),'tail',f[-10:])
finally: x.p.kill()

# Sources for the library probe (jit_interp_probe.rs).
os.makedirs(ROOT+'/jit',exist_ok=True)
def jitprog(n,k,shape,migrate=False):
  d,ty,init=T[n]
  mk=('fn mk() -> %s effects(alloc) { %s }\n'%(ty,MK[n])) if n in MK else ''
  s=d+'\n'
  if migrate: s+='struct Before { v: %s, n: i32 }\nstruct State { v: %s, n: i32, extra: i32 }\n'%(ty,ty)
  else: s+='struct State { v: %s, n: i32 }\n'%ty
  s+=mk+'fn init() -> State effects(alloc) { State { v: %s, n: 0%s } }\n'%(init,', extra: 9' if migrate else '')
  if migrate: s+='fn migrate(old: Before) -> State effects(alloc) { State { v: old.v, n: old.n, extra: 9 } }\n'
  if shape=='dsp': s+='fn process_sample(state: &mut State, input: f32) -> f32 effects() { state.n = state.n + 1; (state.n as f32) + input * %s }\n'%k
  else: s+='fn run(state: &mut State, op: u64, key: u64, value: f32) -> () effects() { state.n = state.n + 1 + %s; }\n'%k
  return s
for n in T:
  for shape in ('dsp','ui'):
    for v,k in (('v1','1.0' if shape=='dsp' else '0'),('v2','2.0' if shape=='dsp' else '0 + 0'),('v3','2.0' if shape=='dsp' else '0')):
      open(ROOT+'/jit/%s.%s.%s.rv'%(n,shape,v),'w').write(jitprog(n,k,shape,v=='v3'))
