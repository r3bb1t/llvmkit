"""Within-driver pairs. Extra sample field keeps the original callback count."""
import run
class Pipeline(run.Worker):
    def __init__(self,name,cpu):
        binary,self.role=name.split('/')
        super().__init__(binary,cpu)
    def call(self,key,n,r):
        a,b,shape=key.split('_')
        task=a if self.role=='A' else b
        out=super().call(task+'_'+shape,n,r)
        # Match only after checking independently expected callbacks for both workers.
        assert out[1]==(n if task=='instrument' else 0)
        out[2]=out[1]
        out[1]=0
        return out
if __name__=='__main__':
    run.Worker=Pipeline
    for name in ['kit-native','ref-native']:
        c=[]
        run.more('noop_instrument_many noop_long_many module_noop_many',[1,32,128],1,14,to=c)
        if name=='kit-native':
            run.more('noop_typed_many',[1,32,128],1,14,to=c)
            run.more('pipe_static_clean',[16,128],1,10,to=c)
            run.more('pipe_static_many',[4,16],1,8,to=c)
        run.measure(name.split('-')[0]+'pm',name+'/A',name+'/B',c)
