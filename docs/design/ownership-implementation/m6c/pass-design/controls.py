"""Owned compiler and independent LLVM execution controls. No production dependencies."""
from pathlib import Path
import subprocess as sp,os,json
U=Path(os.environ['U'])
D=U/'probe'
env=dict(os.environ,CARGO_TARGET_DIR=str(D),ORACLE=str(U))
def run(*a,**kw):
    return sp.run(a,env=env,check=True,**kw)
for opts in ([],['--release']):
    env['RUSTFLAGS']='-Coverflow-checks=yes'
    run('cargo','test','--offline','--locked','--lib',*opts)
    run('cargo','run','--offline','--locked','--quiet',*opts)
bad=[
 ('read-only','v:View','v.simplify_cfg();','E0599'),
 ('local-only','mut v:Local','v.simplify_cfg();','E0599'),
 ('no-module','v:&mut Editor,g:Global','v.set_initializer(g,0);','E0599'),
 ('no-bypass','v:&mut Editor','let _=v.g;','E0616'),
 ('no-forgery','v:Int','let _=Left{site:v,stamp:1};','E0451'),
 ('no-double-loan','v:&mut Verified,f:Function','let a=v.edit(f)?;let b=v.edit(f)?;let _=a.view();','E0499'),
 ('no-overlap','v:&mut Verified,f:Function','let a=v.view();v.edit(f)?;a.shape(f)?;','E0502'),
 ('consumed','mut v:Block,x:Int','v.ret(x)?;v.int_add(x,x)?;','E0382'),
 ('roles','v:&mut Local,x:Int','v.replace_left(x,x)?;','E0308'),
 ('no-transition','v:&mut Session','v.run(((),(),()))?;','E0599'),
 ('positive','v:&mut Local,x:Int,s:Left','v.replace_left(s,x)?;',None)]
for name,inputs,expr,expected in bad:
    f=U/'reject.rs'
    f.write_text('use editlab::*; pub fn probe('+inputs+')->Result<()> {'+expr+' Ok(())}')
    result=sp.run(['rustc','--crate-type=lib','--edition=2024','--emit=metadata','--error-format=json','--extern','editlab='+str(D/'debug/libeditlab.rlib'),str(f),'-o',U/'reject.rmeta'],capture_output=True,text=True)
    records=[json.loads(line) for line in result.stderr.splitlines()]
    codes=[(d['code']['code'],d['message']) for d in records if d.get('code') and d['level']=='error']
    assert (not expected and not result.returncode) or (expected and expected in dict(codes)),(name,codes)
    print(name,codes)
for n in (0,1,-1,7,17,115,-2**63,2**63-1):
    for phase in ('before','after','changed','rebuilt'):
        f=U/f'{phase}_{n}.ll'
        run('opt-22','-passes=verify','-disable-output',f)
        run('verify-uselistorder-22',f,stdout=sp.DEVNULL)
        code=sp.run(['lli-22',f]).returncode
        expected=((9+n)*2)%256 if phase in ('before','after') else 40
        assert code==expected,(n,phase,expected,code)
        print(phase,n,code)

for name in ['pinned','split','moved']:
    f=U/(name+'.ll')
    run('opt-22','-passes=verify','-disable-output',f)
    run('verify-uselistorder-22',f,stdout=sp.DEVNULL)
    assert sp.run(['lli-22',f]).returncode==9
    print(name,9)
invalid=(U/'moved.ll').read_text().replace('blockaddress(@f1','blockaddress(@f0',1)
z=sp.run(['opt-22','-passes=verify','-disable-output','-'],text=True,input=invalid,capture_output=True)
assert z.returncode==1 and 'blockaddress' in z.stderr,z
print('unmaintained address refused',z.stderr.splitlines()[0])
