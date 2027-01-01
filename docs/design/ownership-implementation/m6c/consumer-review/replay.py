"""Compile independent callers and run their actual emitted IR."""
from oracle import check
import subprocess as sp
from pathlib import Path
import sys
cases={
"session": ("""define i32 @main() {
    %p = alloca i64
    %q = call ptr @edge(ptr %p)
    %r = call i64 @step(i64 15, i64 6)
    store i64 %r, ptr %q
    %y = load i64, ptr %p
    %z = trunc i64 %y to i32
    ret i32 %z
}""",42),
"records": ("""define i32 @main() {
    %a = call i64 @records(i64 255,i64 10)
    %r = trunc i64 %a to i32
    %p = alloca i32
    %s = alloca ptr
    store i32 %r, ptr %p
    %actual = call ptr @pick(ptr %s, ptr %p)
    %i = call i32 @increment(ptr %actual)
    %b = call i32 @alias(ptr %p)
    %node = alloca { i37, ptr }
    %next = getelementptr { i37, ptr }, ptr %node, i32 0, i32 1
    store ptr %node, ptr %next
    store i37 6, ptr %node
    %h = call i37 @head(ptr %node)
    %k = trunc i37 %h to i32
    %x = call i64 @dynamic(ptr %node)
    %y = trunc i64 %x to i32
    %t = add i32 %k, %b
    %z = add i32 %y, %t
    ret i32 %z
}""",55),
"calls":("""define i32 @main() {
    %p = call ptr @choose(i1 true, ptr @0)
    %a = call i32 @invoke_both(ptr @increment)
    %r = load i32, ptr %p
    %n = add i32 %a, %r
    ret i32 %n
}""",125),
"vectors":("""define i32 @main() {
    %x = call i32 @lane(<4 x i32> <i32 0,i32 2,i32 7,i32 0>, <4 x i32> <i32 0,i32 1,i32 11,i32 0>, i32 2)
    ret i32 %x
}""",18),
"program": ("""define i32 @main() {
    %a = call i32 @sum(i32 2, i32 3)
    %b = call i32 @wide(i32 %a)
    %c = call i64 @dyn_math(i64 1, i64 2)
    %d = trunc i64 %c to i32
    %e = call i32 @0()
    %f = add i32 %b, %d
    %g = add i32 %e, %f
    ret i32 %g
}""",94),
"symbols": ("""define i32 @main() {
    %x = call i32 @decl(i32 40, i32 2)
    ret i32 %x
}""",42),
}
def test():
    for name,(main,answer) in cases.items():
        for profile in ([],["--release"]):
            ir=sp.check_output(["cargo","run","--locked","--quiet",*profile,"--example",name],text=True)
            check(ir)
            # Do not JIT scalable vectors or target-specific declarations on x86.
            host=ir.split("define <vscale",1)[0] if name=="vectors" else ir
            check(host+main,answer)
            if name=="records":
                assert "bitcast" not in ir and "inbounds" not in ir
                check(ir.replace("i32 0, i32 1","i32 0, i32 7",1),bad="invalid getelementptr indices")
            if name=="calls": assert ir.count(" = select ")==1
            snapshot=Path("evidence")/(name+".ll")
            if "--record" in sys.argv and not profile: snapshot.write_text(ir)
            assert snapshot.read_text()==ir
        print(name,"debug, checked release and LLVM raw + O2",answer)
if __name__=="__main__":test()
