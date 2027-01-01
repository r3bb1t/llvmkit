"""Compile independent callers and run their actual emitted IR."""
from oracle import check
import subprocess as sp
from pathlib import Path
import sys
cases={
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
            check(ir+main,answer)
            snapshot=Path("evidence")/(name+".ll")
            if "--record" in sys.argv and not profile: snapshot.write_text(ir)
            assert snapshot.read_text()==ir
        print(name,"debug, checked release and LLVM raw + O2",answer)
if __name__=="__main__":test()
