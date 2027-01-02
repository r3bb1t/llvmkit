"""Falsify the interval deletion result with actual two-way occurrences."""
from reuse import *
import measure
def sets(t):
    return [(case(k,n),16 if n<32768 else 4) for k in ('prune','middle') for n in (256,4096,32768)]
def program():
    s=reuse()
    a=s.index('    let t1 = tick();')
    b=s.index('    let t2 = tick();',a)
    # Locate the chosen deletion before the clock on both sides.
    s=s[:a]+"""
    assert_eq!(groups,1);
    let (body,x,y)=app.first_mut().ok_or(Corrupt)?;
    body.visit(|mut b|{
        let a=b.resolve(*x)?;let c=b.resolve(*y)?;
        for _ in 0..n{b.add(a,c)?;}
        Ok(())
    })?;
    let mut at=2;
    if s=="middle"{for _ in 0..n/2{at=body.pool.read(at)?.links[1]}}
    let t1=tick();
    for _ in 0..if s=="middle"{1}else{n/2}{
        let id=body.id(at)?;
        let next=body.view(id)?.links[1];
        let stamp=body.snapshot()?;
        body.change(stamp,id,None)?;
        if s=="prune"{at=body.pool.read(next)?.links[1]}
    }
""" +s[b:]
    # An unused third argument in the edit harness occupies numeric slot two.
    return s.replace('i{w} %1) {{','i{w} %1, ptr %2) {{').replace('nums[i] = next;\n                next += 1;', 'nums[i]=next;next+=1;if next==2{next+=1;}')
if __name__=='__main__':
    if 'build' in sys.argv:
        sys.path.insert(0,'.')
        from audit import paired
        for mode in ('release','native'):
            build('unlink-'+mode,program(),mode,ir=False,extra=[k for f in flags['full'].split() for k in ('--cfg',f)])
            for (_,s,n,_,_),_ in sets('unlink'):
                paired('late-'+mode,'unlink-'+mode,s,n)
    if 'time' in sys.argv:
        os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
        measure.sets=sets
        for mode in ('native','release'):measure.run('unlink',mode,'late-'+mode,'unlink-'+mode)
