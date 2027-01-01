"""Read emitted LLVM IR, without linking LLVM to the experiment."""
from pathlib import Path
import subprocess as sp
import sys


def measure(directory, rust, flags):
    command = [*rust, *flags, "-O"]
    sp.run([*command, "layout.rs"], check=True)
    sp.run([directory / "layout"], check=True)
    sp.run([*command, "--emit=llvm-ir", "--crate-type=lib", "codegen.rs"], check=True)
    ir = (directory / "codegen.ll").read_text()
    if "--ir" in sys.argv:
        print(ir)
    for line in ir.splitlines():
        if line.startswith("define ") or " alias " in line or "icmp " in line or "call " in line:
            print(line)
    for function in ["erased", "integer", "key", "instruction", "projected"]:
        assert function in ir
    # Read the actual inferred anonymous capture type inside the module.
    source = Path("src/arguments.rs").read_text()
    assert source.count("Ok(List(rows))") == 1
    (directory / "arguments.rs").write_text(source.replace("Ok(List(rows))", """
    if let Some(row)=rows.first() {
        println!("captured row size={} align={}", std::mem::size_of_val(row),
                 std::mem::align_of_val(row));
    }
    Ok(List(rows))"""))
    caller = Path("examples/arguments.rs").read_text()
    (directory / "measured.rs").write_text(
        caller.replace("use precision::arguments", "mod arguments;\nuse arguments"))
    sp.run([*command, str(directory / "measured.rs")], check=True)
    print(*sorted(set(sp.check_output([directory / "measured"], text=True).splitlines())))
