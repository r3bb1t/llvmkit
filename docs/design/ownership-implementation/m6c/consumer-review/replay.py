"""Compile independent callers and run their actual emitted IR."""
from oracle import check
import subprocess as sp
from pathlib import Path
import sys
cases={
"attached":("""define i32 @main() {
    %r = call i64 @track(i64 15, i64 6)
    %n = trunc i64 %r to i32
    ret i32 %n
}""",42),
"retained":("""define i32 @main() {
    %x = call i64 @second(i64 4)
    %r = call i64 @first(i64 31, i64 %x)
    %n = trunc i64 %r to i32
    ret i32 %n
}""",42),
"frontend":("""define i32 @main() {
    %row = alloca { i32, i64 }
    %v = getelementptr { i32, i64 }, ptr %row, i32 0, i32 1
    store i64 5, ptr %v
    %a = call i64 @read(ptr %row)
    %b = call i64 @adjust(i64 16)
    %r = call i64 @weighted(i64 %b, i64 %a)
    %n = trunc i64 %r to i32
    ret i32 %n
}""",32),
"signatures": ("""define i32 @take(i32 %x, ...) {ret i32 %x}
define i32 @typed(i32 %x, i64 %y) {
  %z = trunc i64 %y to i32
  %s = add i32 %x, %z
  ret i32 %s
}
define i32 @main() {
    %a = call i32 @forward(ptr null, """+", ".join("i64 "+str(i) for i in range(1,16))+""", i32 1)
    %b = call i32 @tail(ptr @take, i32 3, i64 12)
    %c = call i32 @runtime(ptr @typed, i32 2, i64 7)
    %d = add i32 %a, %b
    %e = add i32 %c, %d
    ret i32 %e
}""",133),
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
            if name=="signatures":
                # A separate invocation chooses the plain ABI at emission. No invented bundle semantics.
                host=sp.check_output(["cargo","run","--locked","--quiet",*profile,"--example",name,"--","plain"],text=True)
                assert '"review"' in ir and '"review"' not in host
                check(host)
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
