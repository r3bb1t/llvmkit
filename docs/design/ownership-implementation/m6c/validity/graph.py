"""Bounded model and negative controls. Run with assertions enabled."""
from pathlib import Path
import tempfile
import subprocess as sp
import collections
import re
import sys
sys.dont_write_bytecode = True
from cases import programs
from check import HERE, TOOLCHAIN, link, compiler


def compare(written,work,fixtures):
    """Independent check of reachable labels, literal branch order, and edge multiplicity."""
    n=0
    for part in written.decode().split('; case ')[1:]:
        case,module=part.split('\n',1)
        idx,order=case.split('_')
        code=work[int(idx)]
        incoming=collections.defaultdict(list)
        incoming[0].append('entry')
        seen=set()
        todo=[0]
        while todo:
            k=todo.pop()
            if k in seen:continue
            seen.add(k)
            if code[k] in ('r','t'): continue
            for d in code[k].split(','):
                incoming[int(d)].append(f'b{k}')
                todo.append(int(d))
        bodies=re.split(r'^b(\d+):\n',module,flags=re.M)
        assert set(map(int,bodies[1::2]))==seen
        for key,text in zip(bodies[1::2],bodies[2::2]):
            k=int(key)
            lines=text.strip().rstrip('}').strip().splitlines()
            src=re.findall(r'\[ (%\w+), %(\w+) \]',lines[0])
            assert sorted(src)==sorted(('%seed' if v=='entry' else '%out'+v[1:],v) for v in incoming[k])
            assert lines[1].strip()==f'%a{k}_0 = add i32 %p{k}, 1'
            assert lines[2].strip()==f'%a{k}_1 = add i32 %a{k}_0, 2'
            assert lines[3].strip()==f'%out{k} = xor i32 %a{k}_1, 17'
            if code[k]=='t':
                assert lines[4].strip()==f'%tail{k} = musttail call i32 @callee(i32 %out{k}, i1 %cond)'
                assert lines[5].strip()==f'ret i32 %tail{k}'
            elif code[k]=='r':
                assert lines[4].strip()==f'ret i32 %out{k}'
            else:
                assert re.findall('label %b(\\d+)',lines[4])==code[k].split(',')
        fixtures.add(tuple((k,code[k]) for k in sorted(seen)))
        n+=1
    assert n==len(work)*2

with tempfile.TemporaryDirectory() as output:
    tmp = Path(output)
    reader = tmp / 'read'
    sp.run(compiler('read.rs', reader, *link('llvmkit-asmparser')), check=True)
    work = list(programs())
    buf = ('\n'.join(' '.join(t) for t in work)+'\n').encode()
    controls = dict(unique='E0308', swap_done='E0308', swap_waiting='E0308', scopes='E0521',
                    after_tail='E0599', twice='E0382', unfinished='E0599', wrong_width='E0308',
                    escape='lifetime may not live long enough', sealed_body='E0521',
                    sealed_done='E0521', sealed_graph='E0521', sealed_waiting='E0521',
                    sealed_leaf='E0521')
    sp.run(['rustc', TOOLCHAIN, '-V'], check=True)
    for tag, want in controls.items():
        cmd = compiler('graph.rs', tmp / tag, '--cfg', tag, '--emit=metadata')
        result = sp.run(cmd, text=True, capture_output=True)
        assert result.returncode and want in result.stderr, (tag, result.stderr)
    print(len(controls), 'compiler rejections as expected')
    exe = tmp / 'graph'
    sp.run(compiler('graph.rs', exe, '--cfg', 'mix'), check=True)
    demo = sp.run([exe], input=b'', check=True, capture_output=True)
    assert b'False completion: missing b0' in demo.stderr
    print('Reproduced false completion with a shared raw owner type')
    sp.run(compiler('graph.rs', exe), check=True)
    written = sp.check_output([exe], input=buf)
    fixtures = set()
    compare(written, work, fixtures)
    print(len(work), 'tables and', len(fixtures), 'distinct reachable programs')
    sp.run([reader], input=written, check=True)
