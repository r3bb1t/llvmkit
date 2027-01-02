"""Independent, full-width expected results, no checksum collision at process exit."""
from audit import *
LIMIT=1<<64
def value(k,a,b,n):
    if k=='many':return 5+a+2*b
    if k=='join':return a+b
    if k=='calls':return a
    if k=='fan':return n*a+b
    if k in ('cold','flow','chain'):return a+n*b
    raise ValueError(k)
def exact(raw,k,n):
    raw=raw.replace('declare i64 @echo(i64)','define i64 @echo(i64 %v) { ret i64 %v }')
    count=raw.count('define i64 @f')
    assert count==(n if k in ('many','mixed','join') else 1)
    check=['define i32 @main(){']
    acc='false'
    i=0
    for j in range(count):
        kind=['many','join','calls','chain'][j%4] if k=='mixed' else k
        size=4 if k=='mixed' else n
        for a,b in [(0,0),(9,4),(-1,7),(2**63-1,2),(-2**63,-5),(17,-(1<<58))]:
            ans=value(kind,a,b,size)%LIMIT
            check.extend([f'%v{i}=call i64 @f{j}(i64 {a}, i64 {b})',f'%d{i}=icmp ne i64 %v{i}, {ans}',f'%s{i}=or i1 {acc}, %d{i}'])
            acc=f'%s{i}';i+=1
    check.extend([f'%out=zext i1 {acc} to i32','ret i32 %out','}'])
    sp.run(['lli-22','-'],text=True,input=raw+'\n'+'\n'.join(check)+'\n',check=True)
    return i
for k in kinds:
    n=17
    for worker in ('matched-core','tx-final-fixed-splice-reverse','tx-final-flat-splice-reverse'):
        f,h,_=emit(worker,'run_'+k,n,8)
        result=[exact(path.read_text(),k,n) for path in (Path(str(f)+'.before'),f)]
        print(worker,k,*result,flush=True)
for k in kinds:
    n=2048
    for w in ('matched-core','tx-final-fixed-splice-reverse','tx-final-flat-splice-reverse'):
        f,h,_=emit(w,'run_'+k,n,1)
        hashes=[hashlib.sha256(canonical(p).encode()).hexdigest() for p in (Path(str(f)+'.before'),f)]
        if w=='matched-core':reference=h,hashes
        else:assert reference==(h,hashes)
    print(k,n,*h,*hashes,flush=True)
