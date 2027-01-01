"""Distinguish type checking from code generation. Invoked by check.py."""
from pathlib import Path
import subprocess as sp
from oracle import ASSEMBLER


def run(directory, rust, flags):
    src = Path("examples/casts.rs").read_text()
    path = directory / "cast_trial.rs"
    compile_cmd = [*rust, *flags, str(path)]
    path.write_text(src)
    sp.run([*compile_cmd, "--emit=obj"], check=True)
    for name, insert, message in [
        ("static truncation", 'static_trunc(&b, exact, m.i64_type())', "trunc requires fewer"),
        ("static equal AS", 'change_space(&b, p, m.ptr_type_in::<3>())', "distinct address spaces"),
        ("production bitcast", 'b.bitcast_int_to_fp(x, m.f32_type(), "bad")', "bitcast int->fp"),
    ]:
        old = "b.ret(result)?;"
        path.write_text(src.replace(old, f'let _ = {insert}?; {old}'))
        sp.run([*compile_cmd, "--emit=metadata"], check=True)
        obj = sp.run([*compile_cmd, "--emit=obj"], capture_output=True, text=True)
        assert obj.returncode and "E0080" in obj.stderr and message in obj.stderr, obj.stderr[:1200]
        print(name, "accepted metadata / rejected codegen E0080")
    path.write_text("""struct True<const B: bool>;
trait Valid {}
impl Valid for True<true> {}
fn check<const A:u32,const B:u32>() where True<{A > B}>: Valid {}
fn main(){ check::<37,8>(); }
""")
    test = sp.run([*compile_cmd, "--emit=metadata"], text=True, capture_output=True)
    assert test.returncode and "generic parameters may not be used in const operations" in test.stderr
    print("generic const inequality unavailable")

    # Characterization only. Isolate the unrepaired API from the working example.
    # Never execute this IR. Observe both verifier boundaries.
    old = 'b.ret(result)?;'
    path.write_text(src.replace(old, 'let _ = b.addrspace_cast(p,m.ptr_type_in::<3>(),"same")?; ' + old)
                    .replace('println!("; case casts\\n{}", module.verify()?);',
                             'println!("{module}"); eprintln!("verified={}", module.verify().is_ok());'))
    sp.run(compile_cmd, check=True)
    attempt = sp.run([directory / "cast_trial"], text=True, capture_output=True)
    print("existing same-space cast",attempt.returncode,attempt.stderr[:260])
    assert "verified=true" in attempt.stderr and attempt.returncode == 0 and " %same = addrspacecast " in attempt.stdout
    llvm = sp.run([ASSEMBLER, "-disable-output", "-"], input=attempt.stdout, text=True, capture_output=True)
    print("LLVM rejected same-space cast", llvm.stderr[:200])
    assert llvm.returncode > 0 and "invalid cast opcode" in llvm.stderr
    assert "from 'ptr addrspace(3)' to 'ptr addrspace(3)'" in llvm.stderr

    # Mutate the private issuer, keeping the frontend and graph untouched.
    # Pair a false Exact<i8> claim with its original i64 source.
    retained = Path("examples/retain.rs").read_text()
    old = 'let object = b.trunc_dyn(x, to.as_dyn(), "low")?;'
    assert retained.count(old) == 1
    mutated = retained.replace(old, 'let _ = b.trunc_dyn(x, to.as_dyn(), "low")?; let object = x;')
    path.write_text(mutated)
    sp.run(compile_cmd, check=True)
    mistake = sp.run([directory / "cast_trial"], text=True, capture_output=True)
    print("private issuer accepted a splice, downstream result", mistake.stderr[:200])
    assert mistake.returncode and "OperandTypesDiffer" in mistake.stderr, mistake.stderr
