"""LLVM 22.1.4 independent structural and defined-execution oracles."""
import subprocess as sp
import os, tempfile, pathlib

def tool(key,name):
    cmd=os.environ.get(key,name+'-22')
    assert "22.1.4" in sp.check_output([cmd,"--version"],text=True)
    return cmd

AS=tool("LLVM_AS","llvm-as")
OPT=tool("LLVM_OPT","opt")
LLI=tool("LLVM_LLI","lli")
ORDER=tool("LLVM_USELISTORDER","verify-uselistorder")

def check(ir,result=None,bad=None):
    with tempfile.TemporaryDirectory() as d:
        path=pathlib.Path(d)/'input.bc'
        r=sp.run([AS,'-','-o',path],text=True,input=ir,capture_output=True)
        if bad:
            assert r.returncode>0 and bad in r.stderr, (ir,r.stderr)
            return
        assert r.returncode==0,(ir,r.stderr)
        sp.run([OPT,'-passes=verify','-disable-output',path],check=True)
        sp.run([ORDER,path],check=True,capture_output=True)
        if result is None: return
        for level in ('raw','O2'):
            if level=="O2":
                sp.run([OPT,'-passes=default<O2>',path,'-o',path],check=True)
            status=sp.run([LLI,path]).returncode
            assert status==result,(status,result,level)

if __name__=="__main__":
    check('define internal i32 @0(){ ret i32 1 }\ndefine internal i32 @1(){ ret i32 2 }')
    check('define i32 @"0"(){ ret i32 2 }\ndefine internal i32 @0(){ ret i32 1 }')
    check('declare i32 @sum()\ndefine i32 @sum(){ ret i32 2 }',bad="invalid redefinition")
    check('@sum = global i8 0\ndeclare i32 @sum()',bad="redefinition")
    check('define internal i32 @sum(){ret i32 1}\ndefine internal i32 @sum(){ret i32 2}',bad="redefinition")
    check('define i32 @llvm.example(){ret i32 1}',bad="intrinsics cannot be defined")
    check('declare internal i32 @sum()',bad="invalid linkage")
    check('define i0 @sum(){ret i0 0}',bad="bitwidth for integer type out of range")
    check('define i8388609 @sum(){ret i8388609 0}',bad="bitwidth for integer type out of range")
    check('define i8388608 @id(i8388608 %a){ret i8388608 %a}')
    # One physical pointer can legally carry different interpretations.
    check("""define i32 @main() {
    %p = alloca i32, align 4
    store i32 0, ptr %p, align 4
    store i8 7, ptr %p, align 1
    %v = load i32, ptr %p, align 4
    ret i32 %v
    }""",7)
    print("LLVM names, linkage, width boundaries and alias execution passed")
