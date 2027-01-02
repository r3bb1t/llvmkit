"""Positive and negative controls for the restricted model. Inspect the checked publish leaf."""
from compile import *
from contextlib import redirect_stdout
import io,re
src=Path('compact.rs').read_text()
cases={
'accepted':('''fn accepted(g:&mut Graph)->Result<()> {
    let x=g.id(0);
    let id=g.visit(|mut b|{
        let p=b.resolve(x)?;
        let q=b.int_add(p,p)?;
        Ok(b.keep(q))
    })?;
    g.visit(|b|{let v=b.resolve(id)?; b.ret(v)})
}''',None),
'cross-visit':('''fn illegal(g:&mut Graph,h:&mut Graph)->Result<()> {
    let x=g.id(0);
    g.visit(|a|{let p=a.resolve(x)?;h.visit(|mut b|{b.int_add(p,p)?;Ok(())})})
}''','escapes'),
'after-return':('''fn illegal(g:&mut Graph)->Result<()> {
    let x=g.id(0);
    g.visit(|mut b|{let p=b.resolve(x)?;b.ret(p)?;b.int_add(p,p)?;Ok(())})
}''','E0382'),
'escape':('''fn illegal(g:&mut Graph)->Result<()> {
    let x=g.id(0);
    let _v=g.visit(|b|b.resolve(x))?;
    Ok(())
}''','lifetime'),
'alias':('''fn illegal(g:&mut Graph)->Result<()> {
    g.visit(|_|g.visit(|_|Ok(())))
}''','E05')}
for name,(fragment,expected) in cases.items():
    probe=W/'restricted.rs'
    probe.write_text((src+'\n'+fragment).replace('mod timer;',f'#[path="{here}/src/timer.rs"] mod timer;'))
    lib=dep('rustix')
    r=sp.run(['rustc','--edition=2024','--emit=metadata','--out-dir',W,'--extern','rustix='+str(lib),'-L','dependency='+str(lib.parent),probe],capture_output=True,text=True)
    print(name,r.returncode)
    if expected:
        print('\n'.join(l.rstrip() for l in r.stderr.splitlines() if l.startswith('error')))
        assert r.returncode and expected in r.stderr,r.stderr[:450]
    else:assert not r.returncode,r.stderr[:450]
build('unoptimized',src,ir=False,extra=['--test','-Copt-level=0','-Cdebug-assertions=yes','-Coverflow-checks=yes'])
sp.run([W/'unoptimized'],check=True)
flags=['--emit=llvm-ir']
build('leaf.ll',src.replace('    fn publish(', '    #[inline(never)]\n    fn publish('),'checked',ir=False,extra=flags)
raw=(W/'leaf.ll').read_text()
f=raw[raw.index('; probe::Graph::publish\n'):].split('\n}')[0]
assert 'define ' in f
print('LLVM IR checked publish ·',len(f.splitlines()),'lines')
for l in f.splitlines():
    if re.search(r'(call |invoke |panic|unwrap|overflow|bounds_check| br i1 )',l) and 'lifetime' not in l:print(l.strip()[:165])
