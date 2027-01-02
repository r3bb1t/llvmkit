import sys
sys.path.insert(0,"../performance-lab")
from compile import *
from pathlib import Path
N=Path(os.environ['N'])
flags=dict(slim='',word='wide',loc='directory',order='directory ordered',math='directory ordered typed',full='directory ordered typed custom',block='directory ordered typed custom pages',direct='ordered typed custom',large='directory ordered typed custom wide',cache='directory ordered typed custom pages big')
def source():
    head=(here/'compact.rs').read_text().split('// Links are occurrence IDs')[0].replace('const PAGE: usize = 256;', 'const PAGE: usize = if cfg!(big){4096}else{256};')
    return head+Path('graph.rs').read_text()+Path('driver.rs').read_text()
def deploy(item,mode):
    f=[token for cfg in flags[item].split() for token in ['--cfg',cfg]]
    name=item+'-'+mode
    build(name,source(),mode,ir=False,extra=f)
    res=sp.run([W/name],input='high 4096 1 4096\n',text=True,capture_output=True,check=True)
    print(name,res.stderr.strip(),flush=True)
if __name__=='__main__':
    for s in sys.argv[1:]:
        item,mode=s.split('-')
        deploy(item,mode)
