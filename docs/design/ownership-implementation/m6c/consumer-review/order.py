"""Pin a failure of the LLVM 22.1.4 use-list checker. Only run on POSIX."""
import resource
import subprocess as sp
from oracle import AS,ORDER,OPT
import tempfile
from pathlib import Path
resource.setrlimit(resource.RLIMIT_CORE,(0,0))
for repeated in [False,True]:
    input_ptr="%callee" if repeated else "%arg"
    ir=f"""define i32 @test(ptr %callee,ptr %arg) {{
         %r=call i32 %callee() [ "review"(ptr {input_ptr}) ]
         ret i32 %r
    }}"""
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/'control.bc'
        sp.run([AS,'-o',path],text=True,input=ir,check=True)
        sp.run([OPT,'-passes=verify','-disable-output',path],check=True)
        r=sp.run([ORDER,path],text=True,capture_output=True)
        if repeated:
            assert r.returncode!=0 and 'LLVM ERROR: use-list order changed' in r.stderr
        else: assert r.returncode==0
        print(input_ptr,r.returncode,r.stderr.splitlines()[:1])
