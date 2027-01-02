"""Falsification probes for constant prefix and tiny retained state."""
from reuse import *
from consumers import lift
import measure
os.environ['LK_ABLATION']='55'
def sets(t):
    return [(case(k,4096),16) for k in ('sparse','tinyset','negative')]
def gen():
    for name,src in [('hash',source()),('hybrid',reuse())]:
        src=src.replace('"fold" => {','"fold"|"sparse"|"tinyset"|"negative" => {').replace('b.literal((i + 1) as i64)?','b.literal(match s {"sparse"=>i as i64*65537+1048576,"tinyset"=>(i%8)as i64,"negative"=>-(i as i64)-20,_=>(i+1)as i64})?')
        build(name+'curve',src,'native',ir=False,extra=[k for f in flags['full'].split() for k in ('--cfg',f)])
    cpp=(here/'llvm.cpp').read_text().replace('s=="fold"','(s=="fold"||s=="sparse"||s=="tinyset"||s=="negative")')
    # llvm.cpp spells the input shape through a local string.
    if 's=="sparse"' not in cpp:
        cpp=cpp.replace('shape=="fold"','(shape=="fold"||shape=="sparse"||shape=="tinyset"||shape=="negative")')
    cpp=cpp.replace('b.getInt64(k+1),b.getInt64(7)','b.getInt64(s=="sparse"?k*65537+1048576:s=="tinyset"?k%8:s=="negative"?U(0)-k-20:k+1),b.getInt64(7)')
    (W/'curves.cpp').write_text(cpp)
    sp.run(['bash',here/'cpp.sh','native','curves'],cwd=W,check=True)
    sys.path.insert(0,'.')
    from audit import paired,verify
    for (_,s,n,_,_),_ in sets('constant'):
        for name in ['hashcurve','hybridcurve']:
            ir=paired('curves-native',name,s,n)
            expect={'sparse':(n-1)*65537+1048583,'negative':-(n-1)-13,'tinyset':14}[s]
            verify(ir,f'%r=call i64 @f0(i64 3,i64 7)\n%bad=icmp ne i64 %r,{expect}')
def alloc():
    for tag,f in [('prod',False),('indexed','index'),('tile','tile')]:
        src=lift().replace(' let count=drive(&mut session,false)?;',"""
 let mut count=0;
 let mut records=[(0usize,0usize,0usize,0usize,0usize);7];
 loop {
    let region=stats_alloc::Region::new(GLOBAL);
    if let Step::Lifted{module_size,..}=session.step()?{
      let d=region.change();
      records[count]=(module_size,d.allocations,d.deallocations,d.reallocations,d.bytes_allocated);
      count+=1;
    }else{break}
 }
 eprintln!("{:?}",records);
 """)+'\n#[global_allocator]\nstatic GLOBAL:&stats_alloc::StatsAlloc<std::alloc::System>=&stats_alloc::INSTRUMENTED_SYSTEM;\n'
        build(tag+'stepsalloc',src,fork=f,extra=['--extern','stats_alloc='+str(W/'libstats_alloc.rlib')])
        print(tag,sp.run([W/(tag+'stepsalloc')],text=True,input='step 1 1 1\n'*3,capture_output=True,check=True).stderr.strip())
def get():
    os.environ['SAMPLE_HOST']='evidence/placement.jsonl'
    measure.sets=sets
    for name in ('hashcurve','hybridcurve'):measure.run('constant','native','curves-native',name)
def sustained():
    import hashlib
    for n,s in [(100000,'loop'),(1000000,'linear')]:
        answers=[]
        for tag in ['base','tile']:
            path=N/(tag+'stress.ll')
            cmd=['taskset','-c','3',W/(tag+'loops'),path]
            row=sp.check_output(cmd,input=f'{s} {n} 1 1\n',text=True)
            digest=hashlib.sha256(path.read_bytes()).hexdigest()
            answers.append(digest)
            print(tag,n,s,digest,row.strip(),flush=True)
            sp.run(['opt-22','-passes=verify','-disable-output',path],check=True)
        assert answers[0]==answers[1]
if __name__=='__main__':
    for s in sys.argv[1:]:globals()[s]()
