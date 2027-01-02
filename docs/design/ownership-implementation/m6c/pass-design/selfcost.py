"""Count exclusive instructions, ignoring call edges and inclusive tick-root artifacts."""
from trials import *
from collections import Counter
import json,tempfile
def inspect(worker,key,n):
    diag=P.parent/'diag'
    env=dict(os.environ,VALGRIND_LIB=str(diag/'usr/libexec/valgrind'))
    tick='tick*' if worker=='ref-diag' else '*timer::tick*'
    with tempfile.TemporaryDirectory(dir=U) as d:
        path=Path(d)/'profile'
        sp.run([diag/'usr/bin/valgrind','--tool=callgrind','--compress-strings=no','--compress-pos=no',
                '--dump-before='+tick,'--callgrind-out-file='+str(path),P/worker],
               input=f'{key} {n} 1 0\n',text=True,env=env,stdout=sp.DEVNULL,check=True)
        data=path.with_suffix('.5').read_text().splitlines()
        total=int(next(x for x in data if x.startswith('summary:')).split()[1])
        profile=Counter()
        skip=False
        for line in data:
            if line.startswith('fn='): name=line[3:]
            if line.startswith('calls='):skip=True
            if line[:1].isdigit():
                if not skip:profile[name]+=int(line.split()[1])
                skip=False
        assert sum(profile.values())==total,(worker,key,n,sum(profile.values()),total)
        print(json.dumps([worker,key,n,total,profile.most_common(45)]),flush=True)
for worker in ('carry-val','ref-diag'):
    for key,n in [('pipe_many',16),('pipe_many',128),('pipe_many',512),('pipe_edge',64)]:
        inspect(worker,key,n)
