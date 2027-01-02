"""DBI, not timing. The CPU clock shim calls libc for Valgrind's emulated vDSO."""
from measure import *
import re,json
env=os.environ.copy()
env['VALGRIND_LIB']=str(W/'diag/usr/libexec/valgrind')
env['LK_ABLATION']='7'
V=W/'diag/usr/bin/valgrind'
def analyze(exe,s,n):
    def instrument(tool,flags):
        path=W/(exe+'.'+tool)
        call=[V,'--tool='+tool,'--'+tool+'-out-file='+str(path),*flags,W/exe]
        answer=sp.run(call,input=f'{s} {n} 1 {n}\n',env=env,text=True,capture_output=True)
        assert answer.returncode==0,answer.stderr[:640]
        return path
    dh=json.load(open(instrument('dhat',['--num-callers=28'])))
    groups={}
    for entry in dh['pps']:
        fs=' '.join(dh['ftbl'][i] for i in entry['fs'])
        cat='other'
        for k,pattern in [('uses','UseList::'),('access','KeyedList'),('arena','Context::push_value'),('names','SymbolTable|prepare_local_name'),('llvmUser','allocateFixedOperandUser|llvm::User::operator new'),('print','asm_writer::|AssemblyWriter|Module::print'),('verification','dominators::|verifier::|Verifier::|verifyModule')]:
            if re.search(pattern,fs):cat=k;break
        row=groups.setdefault(cat,[0]*6)
        for i,k in enumerate(['tbk','tb','gbk','gb','ebk','eb']):row[i]+=entry[k]
    path=instrument('callgrind',['--cache-sim=yes','--branch-sim=yes','--I1=32768,8,64','--D1=32768,8,64','--LL=33554432,16,64'])
    events='Ir Dr Dw I1mr D1mr D1mw ILmr DLmr DLmw Bc Bcm Bi Bim'.split()
    inclusive={}
    for how in ('yes','no'):
        cmd=[V.parent/'callgrind_annotate','--inclusive='+how,'--show-percs=no','--threshold=100',path]
        text=sp.check_output(cmd,text=True,stderr=sp.DEVNULL)
        for l in text.splitlines():
            if 'PROGRAM TOTALS' not in l and not re.search('::(int_add|int_binop_values|append_instruction|begin_publication|link_instruction|push_front|push_value|push_instruction|push_back|CreateAdd|CreateBinOp|insertInto|allocateFixedOperandUser|InsertHelper|bench|fold_int_bin_op|available_value|emit|append)\\b',l): continue
            fields=l.split(maxsplit=len(events))
            if len(fields)!=len(events)+1 or not fields[0][0].isdigit():continue
            label=fields[-1].split(' [')[0].removeprefix('???:')
            inclusive[how+' '+label]=[int(x.replace(',','').replace('.','0')) for x in fields[:-1]]
    assert 'yes PROGRAM TOTALS' in inclusive
    return dict(tool=exe,shape=s,n=n,heap=groups,events=events,cost=inclusive)
if __name__=='__main__':
    with open('evidence/profiles.jsonl','w') as f:
        for exe in ['rust-val','llvm-release','fork-val']:
            for s,n in [('high',256),('high',4096),('bounded',4096),('independent',4096),('named',4096),('high',16384)]:
                item=analyze(exe,s,n)
                print(json.dumps(item,separators=(',',':')),file=f,flush=True)
                print(exe,s,n,item['cost']['yes PROGRAM TOTALS'][0],flush=True)
