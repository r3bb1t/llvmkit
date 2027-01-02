"""External Rust caller. Each negative must fail for the specified reason."""
from pathlib import Path
import json,os,subprocess as sp
X=Path(os.environ['X'])
D=X/'probe'
env=dict(os.environ,CARGO_TARGET_DIR=str(D))
sp.run(['cargo','run','--bin','client','--quiet','--locked','--offline'],env=env,check=True)
sp.run(['cargo','build','--quiet','--lib','--locked','--offline'],env=env,check=True)
bad=[
 ('own','a:&mut Editor','if let Some(i)=a.next_add(){ let (v,_)=i.operands(); i.replace_with(v); }',None),
 ('own-helper','a:AddEdit','let (v,_)=a.operands(); a.replace_with(v);',None),
 ('cross-owner','a:&mut Editor,b:&mut Editor','let i=a.next_add().unwrap();let j=b.next_add().unwrap();let (v,_)=i.operands();j.replace_with(v);','lifetime'),
 ('nested','a:&mut Module,b:&mut Module','a.run(|ea|b.run(|eb|{let i=ea.next_add().unwrap();let j=eb.next_add().unwrap();let (v,_)=i.operands();j.replace_with(v);Ok(())}))?;','E0521'),
 ('next','a:&mut Editor','let i=a.next_add().unwrap();let (v,_)=i.operands();let j=a.next_add().unwrap();j.replace_with(v);','E0499'),
 ('forgotten','a:&mut Editor','let i=a.next_add().unwrap();let (v,_)=i.operands();std::mem::forget(i);a.next_add().unwrap().replace_with(v);','E0499'),
 ('overlap','a:&mut Editor','let mut it=a.instructions();a.dead_code();let _=it.next();','E0502'),
 ('consumed','i:AddEdit','let (v,_)=i.operands();i.replace_with(v);i.replace_with(v);','E0382'),
 ('retained-is-not-pattern','a:&mut Editor','let i=a.next_binary().unwrap();let(x,y)=i.operands();i.set_operands(x,y);let j=a.next_add().unwrap();j.replace_with(x);','E0499'),
 ('swap-owners','a:&mut Editor,b:&mut Editor','let i=a.next_binary().unwrap();let j=b.next_binary().unwrap();let (x,_)=i.operands();let(y,_)=j.operands(); j.set_operands(x,y);','lifetime'),
 ('wrong-family','i:AddEdit,v:IntId','i.replace_with(v);','E0308'),
 ('escape','a:&mut Module','let mut old=None;a.run(|e|{old=Some(e.next_add().unwrap().operands().0); Ok(())})?;','E0521'),
 ('no-raw','a:&mut Editor','let _=a.pool;','E0616'),
 ('no-delete','i:AddEdit','i.erase();','E0599'),
 ('import','a:&mut Input','a.run(|_|Ok(()))?;','E0599'),
 ('plain-iterator','a:&mut Editor','let _=a.map(|i|i.id());','E0599')]
for name,inputs,expr,expected in bad:
    f=X/'probe.rs'
    f.write_text('use transformlab::*; pub fn probe('+inputs+')->Result<()> {'+expr+' Ok(())}')
    result=sp.run(['rustc','--crate-type=lib','--edition=2024','--emit=metadata','--error-format=json','--extern','transformlab='+str(D/'debug/libtransformlab.rlib'),str(f),'-o',X/'probe.rmeta'],capture_output=True,text=True)
    records=[json.loads(line) for line in result.stderr.splitlines()]
    codes=[(d.get('code') and d['code']['code'],d['message'])for d in records if d['level']=='error']
    print(name,codes[:3],flush=True)
    assert (not expected and not result.returncode) or (expected and result.returncode and expected in str(codes)),(name,codes)
