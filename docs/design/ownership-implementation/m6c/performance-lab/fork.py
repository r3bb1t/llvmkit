"""Only edit a newly created copy, with no symlinks or shared inodes."""
from pathlib import Path
import os,shutil,re,sys
layout_only='--layout' in sys.argv
here=Path(__file__).resolve().parent
repo=here.parents[4]
index='--index' in sys.argv
dest=Path(os.environ['W']).resolve()/('base-layout' if layout_only else 'index' if index else 'copy')
dest.mkdir(exist_ok=False)
for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(repo/f,dest/f)
for folder in ('crates','llvmkit'):
    shutil.copytree(repo/folder,dest/folder,ignore=shutil.ignore_patterns('target','.git'))
lab=dest/here.relative_to(repo)
lab.mkdir(parents=True)
for f in ['Cargo.toml','Cargo.lock']:shutil.copy2(here/f,lab/f)
shutil.copytree(here/'src',lab/'src')
src=dest/'crates/llvmkit-ir/src'
def change(name,old,new,number=1):
    p=src/name
    text=p.read_text()
    assert text.count(old)==number,(name,old,text.count(old))
    p.write_text(text.replace(old,new))
def add(name,s):
    with open(src/name,'a') as f:f.write('\n'+s+'\n')
def report(unit,items):
    path=unit+'.rs'
    text=(src/path).read_text()
    calls=[]
    for item in items:
        if item.startswith('@'):
            enum=item[1:]
            items2=re.findall(r'^    \w+\(([^,\n]+)\),',text.split('enum '+enum+' {')[1].split('\n}')[0],re.M)
        else: items2=[item]
        for ty in dict.fromkeys(items2):
            calls.append(f'println!("{ty} {{}} {{}}",size_of::<{ty}>(),align_of::<{ty}>());')
    if unit=='value':
        for name in ['ty','kind','debug_loc','use_list','name']:
            calls.append(f'println!("offset {name} {{}}",std::mem::offset_of!(ValueData,{name}));')
    add(path,'pub(crate) fn layout_probe(){'+''.join(calls)+'}')
units={'instruction':['InstructionData','InstructionKindData','@InstructionKindData'],'value':['ValueData','ValueKindData','ValueUse','ValueSlot','@ValueKindData'],'use_list':['UseList'],'keyed_list':['Link<crate::value::ValueSlot>'],'llvm_context':['UseListStorage']}
for unit,items in units.items():report(unit,items)
add('lib.rs','pub fn show_layout(){'+''.join(f'{u}::layout_probe();' for u in units)+'}')
control=(lab/'src/bin');control.mkdir(exist_ok=True)
(control/'layout.rs').write_text('#![forbid(unsafe_code)]\nfn main(){llvmkit_ir::show_layout()}\n')
if layout_only:
    print(lab)
    sys.exit(0)
# Save baseline layouts with unmodified representations before testing compact singles.
change('use_list.rs','slots: Vec<Option<ValueUse>>,','slots: Run<Option<ValueUse>,1>,')
change('use_list.rs','SlotMap<ValueUse, Vec<usize>>','SlotMap<ValueUse, Run<usize,2>>',2)
change('use_list.rs','self.slots.len() >= INDEXED_FROM =>','self.slots.len() >= INDEXED_FROM && experiment() & 8 == 0 =>')
add('use_list.rs',(here/'inline.rs').read_text())
# Only a newly minted member can skip a search for a prior link.
change('keyed_list.rs','fn push_back(&mut self, key: K) {\n        self.remove(key);','''fn push_back(&mut self, key: K) {
        self.remove(key);
        self.install_new(key);
    }
    pub(crate) fn install_new(&mut self,key:K){''')
bb=(src/'basic_block.rs').read_text()
start=bb.index('    pub(super) fn append_instruction(')
end=bb.index('\n    }',start)+6
method=bb[start:end]
change('basic_block.rs',method,method+'\n'+method.replace('fn append_instruction','fn append_new_instruction').replace('list.push_back(instr);','if crate::use_list::experiment() & 4 == 0 {list.push_back(instr)}else{list.install_new(instr)}'))
change('ir_builder.rs','None => bb.append_instruction(edit, id),','None => bb.append_new_instruction(edit, id),')
if index:
    path=src/'keyed_list.rs'
    raw=path.read_text().replace('Copy + Eq + Hash','Number').replace('links: SlotMap<K, Link<K>>','links: Links<K>').replace('links: SlotMap::default()','links: Links::default()')
    path.write_text(raw+'\n'+(here/'links.rs').read_text())
    change('use_list.rs','    live: usize,','    live: usize,\n    run: Option<usize>,')
    add('use_list.rs','''
fn number(e:ValueUse)->Option<usize>{
    if let ValueUse::Instruction(k)=e{Some(k.arena_index())}else{None}
}
''')
    change('use_list.rs','self.live += 1;\n        match','''self.live += 1;
        if let Some(first)=self.run{
            if number(edge).and_then(|i|i.checked_sub(first))!=Some(slot){
                self.rebuild_index();
            }
            return;
        }
        match''')
    change('use_list.rs','self.slots[slot] = Some(new);','''self.slots[slot] = Some(new);
        if self.run.is_some(){self.rebuild_index();return true}''')
    change('use_list.rs','fn take_nearest_head(&mut self, edge: ValueUse) -> Option<usize> {','''fn take_nearest_head(&mut self, edge: ValueUse) -> Option<usize> {
        if let Some(first)=self.run{
            let i=number(edge)?.checked_sub(first)?;
            return (self.slots.get(i)==Some(&Some(edge))).then_some(i);
        }''')
    change('use_list.rs','if self.index.is_some() {\n            self.rebuild_index();','if self.index.is_some() || self.run.is_some() {\n            self.rebuild_index();')
    change('use_list.rs','fn rebuild_index(&mut self) {','''fn rebuild_index(&mut self) {
        self.run=None;
        if experiment()&16!=0 && let Some(Some(e))=self.slots.first() && let Some(base)=number(*e)
          && self.slots.iter().enumerate().all(|(i,e)|e.and_then(number).and_then(|v|v.checked_sub(base))==Some(i)){
            self.index=None;
            self.run=Some(base);
            return
        }''')
print(lab)
