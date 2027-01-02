"""Package the committed investigation, including its original raw paired observations."""
from pathlib import Path
import hashlib,sys,subprocess as sp,zipfile
def git(*args):
    return sp.check_output(['git',*args])
path=Path(sys.argv[1]).absolute()
files=git('ls-tree','-r','--name-only','HEAD','.').decode().splitlines()
assert not git('status','--porcelain','--','.')
assert {'index.html','brief.pdf','client.rs','evidence/summary.json','data/finalfixed.gz'}<=set(files)
inventory={}
with zipfile.ZipFile(path,'x',zipfile.ZIP_DEFLATED,compresslevel=8) as z:
    for f in files:
        blob=Path(f).read_bytes()
        z.writestr(f,blob)
        inventory[f]=hashlib.sha256(blob).hexdigest()
    z.writestr('CHECKSUMS.txt',''.join(digest+'  '+name+'\n' for name,digest in inventory.items()))
    sha=git('rev-parse','HEAD').decode().strip()
    z.writestr('START.txt',f"""Open index.html in your browser or read brief.pdf.
See CONTRACT.md for the recommendation and RESULTS.md for caveats.
This package contains the full transform-lab research directory and raw clocks.
To rebuild with the earlier labs and LLVMKit, follow REPLAY.md in the checkout.
Repository https://github.com/r3bb1t/llvmkit
Commit {sha}
Folder docs/design/ownership-implementation/m6c/transform-lab
""")
with zipfile.ZipFile(path) as z:
    assert z.testzip() is None
    for f,d in inventory.items():assert hashlib.sha256(z.read(f)).hexdigest()==d
print(sha,len(inventory),'members verified',path.stat().st_size,'bytes')
