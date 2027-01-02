"""Paired LLVM acceptance and behavior controls. No malformed input goes to execution."""
import subprocess as sp
def assemble(text):
    return sp.run(['llvm-as-22','-o','/dev/null','-'],input=text,text=True,capture_output=True)
def negative(name,text,a,b,reason):
    good=assemble(text)
    assert good.returncode==0,good.stderr
    assert text.count(a)==1
    bad=assemble(text.replace(a,b))
    assert bad.returncode==1 and reason.lower() in bad.stderr.lower(),(name,bad)
    print(name,next(z for z in bad.stderr.splitlines() if reason.lower() in z.lower()))
negative('duplicate',"""define i32 @f(i32 %x) {
entry:
 br i1 true, label %exit, label %exit
exit:
 %p = phi i32 [ %x, %entry ], [ %x, %entry ]
 ret i32 %p
}
""",', [ %x, %entry ]',', [ 5, %entry ]','multiple entries')
negative('placement',"""define i32 @f(i32 %x) {
 %a = add i32 %x, 7
 %b = add i32 %a, %x
 ret i32 %b
}
""",'%x, 7','%b, 7','does not dominate')
negative('adjacency',"""declare i32 @g(i32)
define i32 @f(i32 %x) {
 %r = musttail call i32 @g(i32 %x)
 ret i32 %r
}
""",' ret i32',' %unused = add i32 %x, 0\n ret i32','musttail call must precede')
negative('alias',"""@x = global i32 1
@alias = alias i32, ptr @x
""",'global i32 1','external global i32','alias must point')
negative('immarg',"""declare i32 @llvm.ctlz.i32(i32, i1 immarg)
define i32 @f(i32 %x, i1 %z) {
 %r = call i32 @llvm.ctlz.i32(i32 %x, i1 false)
 ret i32 %r
}
""",'i1 false','i1 %z','immarg')
negative('shared initializer','@x = common global i32 0\n','i32 0','i32 1','zero initializer')
for n in (1,2):
    text=f'define i32 @main() {{ %a = add i32 5, {n}\n ret i32 %a }}\n'
    assert assemble(text).returncode==0
    code=sp.run(['lli-22','-'],input=text,text=True).returncode
    assert code==5+n
    print('structurally valid differing behavior',n,code)
