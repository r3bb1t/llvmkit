"""Static host-code census. Never use static instruction counts as hot-path time."""
from compile import *
import re,collections
def analyze(exe):
    table={}
    targets=collections.Counter()
    rx=r'::(?:int_add|int_binop_values|push_front|push_instruction|link_instruction|begin_publication|append_instruction|push_value|push_back|InsertHelper|insertInto|allocateFixedOperandUser|CreateAdd|Create|publish)(?:$|\()|^bench\(|::bench$|^probe::main$|::int_add_pair$'
    for l in sp.check_output(['nm','-SC','--defined-only',W/exe],text=True).splitlines():
        p=l.split(maxsplit=3)
        if len(p)<4 or p[2] not in ('T','t'):continue
        targets[p[3].split('(')[0]]+=1
        if not re.search(rx,p[3]):continue
        if '::Create(' in p[3] and 'BinaryOperator' not in p[3]:continue
        table[int(p[0],16)]=[p[3],int(p[1],16),0,0,0,0,0,0,0,[]]
    row=None
    for line in sp.check_output(['objdump','-Cd','--no-show-raw-insn',W/exe],text=True).splitlines():
        match=re.match('^([0-9a-f]+) <.*>:$',line)
        if match:
            start=int(match[1],16)
            row=table.get(start)
        elif row and (parts:=line.split(maxsplit=2)) and parts[0].endswith(':') and len(parts)>1:
            name=parts[1]
            row[2]+=1
            if name.startswith('j') and name!='jmp':row[3]+=1
            if name.startswith('call'):
                row[4]+=1
                if '*' in parts[2].split()[0]:row[5]+=1
                if re.search('panic|unwrap_failed|assert_failed|bounds_check|capacity_overflow',line):row[6]+=1
            if '(' in line and not name.startswith(('nop','lea')):row[7]+=1
            if 'cmp' in name:row[8]+=1
            if ('call' in name or name.startswith('j')) and len(row[-1])<10:
                row[-1].append(' '.join(parts[1:])[:130])
    print(json.dumps([exe,sp.check_output(['size',W/exe],text=True).splitlines()[-1].split()[:3],len(targets),sum(targets.values()),list(table.values())]),flush=True)
def ir():
    for source,name in [('compact.rs','row'),('src/main.rs','host')]:
        path=W/(name+'.ll')
        build(name+'.ll',Path(source).read_text(),'native',ir=name=='host',extra=['--emit=llvm-ir'])
        chosen=None
        stats=collections.defaultdict(collections.Counter)
        prev=''
        for l in path.open():
            if l.startswith('define '):
                chosen=None
                if re.search('::(push_front|int_add|link_instruction|int_binop_values|main|publish|push_instruction)$',prev) and ('llvmkit_ir' in prev or 'probe::' in prev):chosen=prev
            if l.startswith('}'):chosen=None
            if chosen:
                for k,rx in [('load',r'= load '),('store',r'^\s*store '),('branch','br i1'),('switch','switch i'),('invoke',' invoke '),('guard','panic_bounds_check|panic_const|unwrap_failed|assert_failed|capacity_overflow'),('overflow','with.overflow'),('alloc','__rust_alloc|__rust_realloc|RawVec')]:
                    if re.search(rx,l):stats[chosen][k]+=1
            if not l.startswith('; Function Attrs'):prev=l.strip()
        print(name,path.stat().st_size,json.dumps(stats),flush=True)
if sys.argv[1]=='code':
    for exe in ['rust-release','rust-native','llvm-release','llvm-native','llvm-core','index-native','fork-native','dense-native','pages-native','split-native','dense-checked','opaque-native']:analyze(exe)
else:ir()
