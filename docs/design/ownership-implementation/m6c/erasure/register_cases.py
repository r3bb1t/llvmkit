"""Execute the three Mergen-inspired fragments. See UPSTREAM.md for scope."""
import os
import subprocess as sp

lli = os.environ.get("LLVM_LLI", "lli")
assert "LLVM version 22.1.4" in sp.check_output([lli, "--version"], text=True)


def build(example):
    text = sp.check_output(["cargo", "+1.96.0", "run", "--locked", "--example", example],
                           text=True)
    return dict(case.split("\n", 1) for case in text.split("; case ")[1:])


def run(name, ir, ty, calls):
    body = ["define i32 @main() {"]
    previous = "true"
    for n, (args, expected) in enumerate(calls):
        body.extend([
            f"  %r{n} = call {ty} @{name}({args})",
            f"  %ok{n} = icmp eq {ty} %r{n}, {expected}",
            f"  %all{n} = and i1 {previous}, %ok{n}",
        ])
        previous = f"%all{n}"
    body.extend([f"  %status = select i1 {previous}, i32 0, i32 1", "  ret i32 %status", "}"])
    sp.run([lli, "--force-interpreter", "-"], input=ir + "\n".join(body) + "\n",
           text=True, check=True)
    print(name, "passed", len(calls), "calls")


# x, y, expected after add eax,ebx, expected after add rax,rbx.
# Both fragments then execute cmovz rax,rbx and return rax.
cases = [(0xffffffff, 1, 1, 0x100000000),
         (0x100000003, 1, 4, 0x100000004),
         (-1, 1, 1, 1),
         (-4, 2, 0xfffffffe, -2)]

functions = build("registers")
assert set(functions) == {"add32", "add64"}
for name, ir in functions.items():
    run(name, ir, "i64", [
        (f"i64 {x}, i64 {y}, i1 {initial}", dword if name == "add32" else qword)
        for x, y, dword, qword in cases for initial in (0, 1)
    ])

# XOR byte 1 of x+1 with byte 7 of y and byte 0 of z. Vary each independently.
run("read_bytes", build("bytes")["bytes"], "i8", [
    ("i32 255, i64 0, i8 0, i1 0", 1),
    ("i32 0, i64 9187343239835811840, i8 0, i1 1", 0x7f),
    ("i32 0, i64 0, i8 219, i1 0", 0xdb),
    ("i32 65535, i64 -1, i8 85, i1 1", 0xaa),
    ("i32 4608, i64 -9223372036854775808, i8 3, i1 0", 0x91),
])
