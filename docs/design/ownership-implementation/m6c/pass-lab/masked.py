"""Second DemandedBits fixture with narrow live demand. Check each node individually."""
from run import *
def inputs():
    for n in [8,64,256]:
        a=['define i64 @f0(i64 %x, i64 %y) {','entry:']
        last='%y'
        for i in range(n):
            a.extend([f'%t{i} = xor i64 {last}, %x',f'%a{i} = and i64 %t{i}, 255'])
            last=f'%a{i}'
        a.extend([f'%end = and i64 {last}, 7','ret i64 %end','}'])
        (P/'inputs'/f'masked{n}.ll').write_text('\n'.join(a)+'\n')
def check():
    for n in (8,64,256):
        for kind in ('demand','known'):
            results=[]
            for w in ['ref','kit','all']:
                p=sp.run([P/(w+'-answers')],text=True,input=f'{kind}_masked {n} 1 0\n',capture_output=True,check=True)
                values=list(map(int,p.stderr.split()))
                print(kind,n,w,len(values),values[:3],values[-2:],flush=True)
                results.append(values)
            assert results[0]==results[1]==results[2]
            mask=2**64-1
            assert results[0]==([7]*n+[mask] if kind=='demand' else [mask-255]*n+[mask-7])
def timing():
    c=[]
    more('demand_masked known_masked',[8,64,256],2,10,to=c)
    measure('masks','ref-native','kit-native',c)
if __name__=='__main__':
    for name in sys.argv[1:]:globals()[name]()
