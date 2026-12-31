"""Textual use sites for inspect.rs. No target execution or code generation."""
def samples():
    invoke = """declare i32 @callee()
declare i32 @personality(...)
define i32 @run(i1 %c) personality ptr @personality {
entry:
  br i1 %c, label %first, label %other
first:
  %v = invoke i32 @callee() to label %ok unwind label %unwind
other:
  br label %ok
ok:
  %result = phi i32 [ %v, %first ], [ 0, %other ]
  ret i32 %result
unwind:
  %exception = landingpad { ptr, i32 } cleanup
  resume { ptr, i32 } %exception
}
"""
    yield "normal_edge", invoke
    yield "normal_bypass", invoke.replace("ret i32 %result", "ret i32 %v")
    yield "normal_wrong_input", invoke.replace("[ 0, %other ]", "[ %v, %other ]")
    yield "unwind", invoke.replace("resume { ptr, i32 } %exception", "ret i32 %v")
    yield "unwind_phi", invoke.replace("  %exception =", "  %bad = phi i32 [ %v, %first ]\n  %exception =")
    cbr = """define i32 @run(i1 %c) {
entry:
  br i1 %c, label %first, label %other
first:
  %v = callbr i32 asm "", "=r,!i"() to label %fall [label %indirect]
fall:
  ret i32 %v
other:
  br label %indirect
indirect:
  %result = phi i32 [ %v, %first ], [ 0, %other ]
  ret i32 %result
}
"""
    yield "callbr_edge", cbr
    yield "callbr_bypass", cbr.replace("ret i32 %result", "ret i32 %v")
    yield "callbr_indirect", cbr.replace("br i1 %c, label %first, label %other", "br label %first").replace("ret i32 %result", "ret i32 %v")
    switch = """define i32 @run(i32 %input) {
entry:
  br label %loop
loop:
  %x = phi i32 [ %input, %entry ], [ %y, %body ], [ %y, %body ]
  %y = add i32 %x, -1
  br label %body
body:
  switch i32 %y, label %end [ i32 1, label %loop i32 2, label %loop ]
end:
  ret i32 %y
}
"""
    yield "parallel_loop", switch
    yield "parallel_value", switch.replace("[ %y, %body ],", "[ %input, %body ],")
    yield "parallel_missing", switch.replace("[ %y, %body ], ", "")
    yield "parallel_case", switch.replace("i32 2", "i32 1")
    schema = """%A = type { i32, [2 x { i64, ptr addrspace(3) }] }
%B = type { i32, [2 x { i64, ptr addrspace(3) }] }
define ptr addrspace(3) @get(%A %row, ptr %base, i1 %c) {
entry:
  %slot = getelementptr %A, ptr %base, i32 0, i32 1, i32 0, i32 1
  %p = load ptr addrspace(3), ptr %slot, align 1
  %q = extractvalue %A %row, 1, 0, 1
  %r = select i1 %c, ptr addrspace(3) %p, ptr addrspace(3) %q
  ret ptr addrspace(3) %r
}
"""
    yield "nested", schema
    yield "nominal", schema.replace("extractvalue %A", "extractvalue %B")
    yield "address_space", schema.replace("ret ptr addrspace(3) %r", "ret ptr %r")
    yield "nested_index", schema.replace("%row, 1, 0, 1", "%row, 1, 0, 2")
    yield "array_extract", schema.replace("%row, 1, 0, 1", "%row, 1, 2, 1")
    yield "pointer_index", schema.replace("i32 1, i32 0, i32 1", "i32 1, i32 9, i32 1")
    yield "pointer_nominal", schema.replace("getelementptr %A", "getelementptr %B")
    yield "struct_index", schema.replace("i32 1, i32 0, i32 1", "i32 1, i32 0, i32 2")
    yield "struct_variable", schema.replace("i32 1, i32 0, i32 1", "i32 1, i32 0, i1 %c")
    yield "plain_pointer", """define i64 @read(ptr %p) {
entry:
  %v = load i64, ptr %p, align 1
  ret i64 %v
}
"""
    yield "dynamic_width", """define i37 @sum(i37 %a, i37 %b) {
entry:
  %v = add i37 %a, %b
  ret i37 %v
}
"""
    yield "wrong_width", """define i37 @sum(i37 %a, i39 %b) {
entry:
  %v = add i37 %a, %b
  ret i37 %v
}
"""

def modules():
    return "".join("; case " + label + "\n" + text for label, text in samples())

if __name__ == "__main__":
    print(modules())
