"""Copy successful logs, normalize trailing whitespace only."""
from measure import *
for source,target in dict(int='overlay.txt',itests='indexed.txt',liftlog='lift.txt',widecheck='wide.txt',qcheck='quiet.txt',tcheck='traverse.txt',counts='phase-counts.jsonl',asm='assembly.jsonl',ir='host-ir.txt',cverify='other.txt',kbuild='kernel-build.txt',kval='kernel-validation.txt').items():
    raw=(W/source).read_text()
    assert raw and 'Traceback' not in raw and 'test result: FAILED' not in raw
    Path('evidence',target).write_text('\n'.join(line.rstrip() for line in raw.rstrip().splitlines())+'\n')
