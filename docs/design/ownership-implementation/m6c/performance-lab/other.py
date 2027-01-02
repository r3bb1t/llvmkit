"""Independent, pinned comparisons. No new project dependencies."""
from compile import *
from validate import check
import hashlib
def kit():
    files={'entity':'981b56af777f9a34ea6dcce93255125776d391410c2a68b75bed5941b714fa15',
        'bitset':'ac0790c83cfdab95709c5d0105fd888221e3af9049a7d7ec376ec901ab4e4dba',
        'codegen':'9a98aed2d262eda69310e84bae8e053ee4f17dbdd3347b8d9156aa618ba2de0a'}
    for part,digest in files.items():
        name='cranelift-'+part
        obj=name+'-0.125.4.crate'
        path=W/obj
        sp.run(['curl','-fsSL','https://static.crates.io/crates/'+name+'/'+obj,'-o',path],check=True)
        assert hashlib.sha256(path.read_bytes()).hexdigest()==digest
        sp.run(['tar','-xzf',path,'-C',W],check=True)
    opt=[]
    for part in ('bitset','entity'):
        name='cranelift_'+part
        lib=W/('lib'+name+'.rlib')
        sp.run(['rustc','--crate-name',name,'--edition=2024','--crate-type=rlib','-Cembed-bitcode=yes','-Ctarget-cpu=native','-O',W/f'cranelift-{part}-0.125.4/src/lib.rs',*opt,'-o',lib],check=True)
        opt+=['--extern',name+'='+str(lib)]
    src=Path('compact.rs').read_text()
    table="""
    #[derive(Copy,Clone,PartialEq,Eq)]
    struct Key(usize);
    impl cranelift_entity::EntityRef for Key{
        fn new(i:usize)->Self{Self(i)}
        fn index(self)->usize{self.0}
    }
    #[derive(Default)]
    struct Table<T>{data:cranelift_entity::PrimaryMap<Key,T>}
    impl<T> Table<T>{
        fn len(&self)->usize{self.data.len()}
        fn get(&self,i:usize)->Result<&T>{self.data.get(Key(i)).ok_or(Corrupt)}
        fn at(&mut self,i:usize)->Result<&mut T>{self.data.get_mut(Key(i)).ok_or(Corrupt)}
        fn prepare(&mut self)->Result<()>{
            let n=self.data.len().checked_add(1).ok_or(Storage)?;
            std::alloc::Layout::array::<T>(n).map_err(|_|Storage)?;
            self.data.reserve(1);
            Ok(())
        }
        fn append(&mut self,x:T)->Result<()>{self.data.push(x);Ok(())}
    }
    """
    foreign=src[:src.index('// Table always')]+table+src[src.index('// Links are'):]
    build('entity-native',foreign,'native',ir=False,extra=opt+['-L','dependency='+str(W)])
    # Second foil prevents fusing the caller into the storage write.
    build('opaque-native',src.replace('    fn publish(', '    #[inline(never)]\n    fn publish('),'native',ir=False)
    for name in ('entity-native','opaque-native'):check('llvm-native',name,'kernel')
def instrument():
    cpp=Path('llvm.cpp').read_text().replace('Stamp tick()', '__attribute__((noinline)) Stamp tick()')
    (W/'probe.cpp').write_text(cpp)
    sp.run(['bash',here/'cpp.sh','release','probe'],cwd=W,check=True)
    shutil=W/'diag/usr/libexec/valgrind'
    env=dict(os.environ,VALGRIND_LIB=str(shutil),LK_ABLATION='55')
    for exe in ['probe-release','rust-val','index-val']:
        for s,n in [('high',256),('high',4096),('high',16384),('bounded',4096),('independent',4096),('named',4096),('fold',4096)]:
            p=W/(exe+'-counts')
            name='tick*' if exe=='probe-release' else '*timer::tick*'
            flags=['--tool=callgrind','--dump-before='+name,'--callgrind-out-file='+str(p),'--cache-sim=yes','--branch-sim=yes','--D1=32768,8,64','--I1=32768,8,64','--LL=33554432,16,64']
            sp.run([W/'diag/usr/bin/valgrind',*flags,W/exe],input=f'{s} {n} 1 {n}\n',text=True,env=env,check=True,stdout=sp.DEVNULL,stderr=sp.DEVNULL)
            rows={}
            for i,phase in enumerate(PHASES,2):
                lines=Path(str(p)+'.'+str(i)).read_text().splitlines()
                events=next(l for l in lines if l.startswith('events:')).split()[1:]
                vals=next(l for l in lines if l.startswith('summary:')).split()[1:]
                rows[phase]=[int(x) for x in vals]+[0]*(len(events)-len(vals))
            print(json.dumps([exe,s,n,events,rows]),flush=True)
if __name__=='__main__':globals()[sys.argv[1]]()
