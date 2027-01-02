from run import *
from audit import norm,execute
def build():
    script=Path('ref.sh').read_text().replace('ref.cpp','change.cpp').replace('ref-$mode','change')
    sp.run(['bash','-c',script,'_','release'],check=True)
def audit():
    for k in ('one','each','insert','rauw','meta','split'):
        files=[]
        for worker in ('change','kit-edits','proof-edits'):
            f=P/(worker+'-audit.ll')
            sp.run([P/worker,f],input=f'{k} 16 1 0\n',text=True,check=True,stdout=sp.DEVNULL)
            files.append((norm(f),execute(f)))
        print(k,'canonical',len(set(a for a,b in files))==1,'execution',files[0][1],flush=True)
        assert len(set(b[0] for b in files))==1 and len(set(tuple(b[1]) for b in files))==1
def time_edits():
    c=[]
    more('one each rauw insert meta split',[16,256],1,14,to=c)
    more('rauw each',[1024],1,4,to=c)
    measure('direct','change','kit-edits',c)
    measure('verifiedarg','change','proof-edits',c)
if __name__=='__main__':
 for x in sys.argv[1:]:globals()[x]()
