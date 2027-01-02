"""Second challenge to the indirection layer. No erasure or reclamation cost is excluded."""
from fast import *
import re
def reuse(tests=False):
    s=tight()+('\n'+Path('control.rs').read_text() if tests else '')
    s=s.replace('struct Row {','struct Row {serial: K,').replace('struct Id {','struct Id {serial: K,')
    a=s.index('struct Pool {')
    b=s.index('    fn edge(',a)
    s=s[:a]+"""
struct Pool{
    data:Table<Row>,free:Vec<K>,serial:K
}
impl Pool{
 #[inline]fn len(&self)->usize{self.data.len()}
 #[inline]fn read(&self,i:K)->Result<&Row>{self.data.get(i as usize)}
 #[inline]fn write(&mut self,i:K)->Result<&mut Row>{self.data.at(i as usize)}
 #[inline]fn plan(&mut self)->Result<K>{
   self.serial.checked_add(1).ok_or(Storage)?;
   if let Some(i)=self.free.last(){return Ok(*i)}
   let i=pack(self.len())?;
   if i>K::MAX/2{return Err(Storage)}
   self.data.prepare()?;Ok(i)
 }
 #[inline]fn install(&mut self,i:K,mut row:Row)->Result<()>{
    self.serial=self.serial.checked_add(1).ok_or(Storage)?;
    row.serial=self.serial;
    if self.free.pop().is_some(){*self.write(i)?=row;Ok(())}
    else{self.data.append(row)}
 }
"""+s[b:]
    a=s.index('    fn id(&self, slot: K)')
    b=s.index('    fn view(',a)
    s=s[:a]+"""fn id(&self,slot:K)->Result<Id>{
        Ok(Id{function:self.owner,slot,serial:self.pool.read(slot)?.serial})
    }
"""+s[b:]
    s=s.replace('if row.op == Code::Gone','if row.serial!=id.serial||row.op == Code::Gone')
    s=s.replace('new.slot >= i','new.serial >= id.serial')
    s=s.replace('let p = self.pool.loc.get_mut(i as usize).ok_or(Corrupt)?;\n                self.pool.free.push(std::mem::replace(p, K::MAX));','self.pool.free.push(i);')
    assert '.loc.' not in s
    s=s.replace("x: Num<'p>) -> Id {","x: Num<'p>) -> Result<Id> {")
    s=re.sub(r'\.(?:id|keep)\((?:\w+|pack\(i\)\?)\)',lambda m:m.group()+'?',s).replace('self.g.id(x.slot)?','self.g.id(x.slot)')
    # Test-only sequential oracles use publication serial, never physical ordering.
    s=s.replace('fn inspect(','''fn chronology(g:&Body)->Result<Vec<usize>>{
        let mut v=Vec::new();
        for i in 0..g.pool.len(){v.push((g.pool.read(pack(i)?)?.serial,i))}
        if !v.is_sorted(){v.sort_unstable()}
        Ok(v.into_iter().map(|(_,i)|i).collect())
    }
    fn inspect(''')
    s=s.replace('for i in 0..g.pool.len() {','for i in chronology(g)? {',3)
    s=s.replace('k < earlier','(g.pool.read(k/2)?.serial,k&1)<(g.pool.read(earlier/2)?.serial,earlier&1)')
    s=s.replace('d < id ||','g.pool.read(d)?.serial<r.serial ||')
    s=s.replace('let extra = g.pool.read(id + 1)?;', 'let extra=g.pool.read(r.links[1])?;')
    return s
if __name__=='__main__':
    sys.path.insert(0,'.')
    from audit import paired
    for name in ['slot','chunk']:
        opts=[k for i in flags['cache' if name=='chunk' else 'full'].split() for k in ('--cfg',i)]
        build(name+'-tests',reuse(True)+Path('reuse-test.rs').read_text(),ir=False,extra=opts+['--test','-Coverflow-checks=yes'])
        sp.run([W/(name+'-tests')],check=True)
        for mode in ('native','checked','release') if name=='slot' else ('native',):
            build(name+'-'+mode,reuse(),mode,ir=False,extra=opts)
            for s in ('high','bounded','repeat','fold','literal'):
                paired('llvm-native',name+'-'+mode,s,4096)
            for s in ('churn','mixed','bind','notes','callback','narrow'):
                paired('full-native',name+'-'+mode,s,256)
