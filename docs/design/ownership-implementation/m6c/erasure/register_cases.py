"""Run the two user-level fragments on LLVM. See UPSTREAM.md for scope."""
import os
import subprocess as sp

lli = os.environ.get("LLVM_LLI", "lli")
assert "LLVM version 22.1.4" in sp.check_output([lli, "--version"], text=True)
text = sp.check_output(["cargo", "+1.96.0", "run", "--locked", "--example", "registers"],
                       text=True)
functions = dict(case.split("\n", 1) for case in text.split("; case ")[1:])
assert set(functions) == {"add32", "add64"}

# x, y, expected after add eax,ebx, expected after add rax,rbx.
# Both fragments then execute cmovz rax,rbx and return rax.
cases = [(0xffffffff, 1, 1, 0x100000000),
         (0x100000003, 1, 4, 0x100000004),
         (-1, 1, 1, 1),
         (-4, 2, 0xfffffffe, -2)]

for name, ir in functions.items():
    body = ["define i32 @main() {"]
    previous = "true"
    for i, (x, y, dword, qword) in enumerate(cases):
        expected = dword if name == "add32" else qword
        for initial in (0, 1):
            n = i * 2 + initial
            body.extend([
                f"  %r{n} = call i64 @{name}(i64 {x}, i64 {y}, i1 {initial})",
                f"  %ok{n} = icmp eq i64 %r{n}, {expected}",
                f"  %all{n} = and i1 {previous}, %ok{n}",
            ])
            previous = f"%all{n}"
    body.extend([f"  %status = select i1 {previous}, i32 0, i32 1", "  ret i32 %status", "}"])
    sp.run([lli, "--force-interpreter", "-"], input=ir + "\n".join(body) + "\n",
           text=True, check=True)
    print(name, "passed", len(cases) * 2, "calls")
