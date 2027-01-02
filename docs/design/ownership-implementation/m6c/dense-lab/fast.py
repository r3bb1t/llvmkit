from make import *
def tight(join=True,prefix=True):
    s=source()
    if join:
        start=s.index('        self.pool.install(')
        end=s.index('        self.pending = false;',start)
        before=s[start:s.index('        if op.arity() > 0',start)]
        s=s[:start]+"""
        let mut inputs=[Edge::default();2];
        if op.arity()>0{
            inputs[0]=self.pool.prepend(i*2,x)?;
            #[cfg(test)] if self.inject{panic!("injected after first link")}
            if op.arity()==2{
                if x==y{
                    inputs[0].prev=i*2+1;
                    inputs[1]=Edge{def:x,prev:0,next:i*2};
                    self.pool.write(x)?.head=i*2+1;
                }else{ inputs[1]=self.pool.prepend(i*2+1,y)?; }
            }
        }
        """+before.replace('Row {','Row {inputs,')+s[end:]
    if prefix:
        s=s.replace('constants: HashMap<i64, K>,','constants: Prefix,').replace('payload: HashMap<K, i64>,','')
        s=s.replace('Some(*self.g.payload.get(&id.slot).ok_or(Corrupt)?)','Some(row.constant())')
        start=s.index('        g.constants.try_reserve')
        end=s.index('        Ok(Self::num(i, Some(c)))',start)
        s=s[:start]+"""
        let near=g.constants.plan(c)?;
        let i=g.emit(Code::Const,0,0)?;
        g.pending=true;
        let r=g.pool.write(i)?;
        r.inputs[0].def=(c as u64&0xffff_ffff)as u32;
        r.inputs[1].def=((c as u64)>>32)as u32;
        if near{*g.constants.dense.get_mut(usize::try_from(c).map_err(|_|Corrupt)?).ok_or(Corrupt)?=i}
        else{g.constants.sparse.insert(c,i);}
        g.pending=false;
        """+s[end:]
        s=s.replace('&g.payload[&id]','&r.constant()').replace('if let Some(c) = g.payload.get(&d) {','if let Ok(r)=g.pool.read(d)&&r.op==Code::Const { let c=r.constant();')
    s+='\n'+Path('tight.rs').read_text()
    assert 'self.pool.prepend' in s or not join
    assert 'payload' not in s.split('// Stage A2')[0] or not prefix
    return s
if __name__=='__main__':
    for name in ['fuse','prefix','tight','leaf']:
        flags0=flags['cache' if name=='leaf' else 'full']
        opts=[k for i in flags0.split() for k in ('--cfg',i)]
        src=tight(name!='prefix',name!='fuse')
        build(name+'-tests',src+Path('control.rs').read_text(),ir=False,extra=opts+['--test','-Coverflow-checks=yes'])
        sp.run([W/(name+'-tests')],check=True)
        build(name+'-native',src,'native',ir=False,extra=opts)
        sys.path.insert(0,'.')
        from audit import paired
        for mode in ('high','bounded','repeat','fold','literal'):
            paired('llvm-native',name+'-native',mode,4096)
        for mode in ('churn','mixed','bind','notes','callback','narrow'):
            paired('full-native',name+'-native',mode,256)
