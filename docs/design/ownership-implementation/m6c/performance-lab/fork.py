"""Only edit a newly created copy, with no symlinks or shared inodes."""
from pathlib import Path
import os,shutil,re,sys
layout_only='--layout' in sys.argv
here=Path(__file__).resolve().parent
repo=here.parents[4]
dest=Path(os.environ['W']).resolve()/('base-layout' if layout_only else 'copy')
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
print(lab)
