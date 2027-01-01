"""Production issuer extraction, capacity controls and optimized external Rust."""
import json
import re
from laboratory import HERE, Path, lab, os, sp, tempfile

RUST = ["rustc", "+1.96.0", "--edition=2024"]
OPT = ["-O", "-C", "overflow-checks=yes"]


def counters(tmp):
    source = (lab.ROOT / "crates/llvmkit-ir/src/module.rs").read_text()
    start = source.index("    fn fresh(issued: &AtomicU64)")
    method = source[start:source.index("    /// Raw integer value.", start)]
    src = tmp / "issuer.rs"
    src.write_text("""
#![forbid(unsafe_code)]
use std::{num::NonZeroU64,sync::atomic::{AtomicU64,Ordering}};
#[derive(PartialEq,Eq,Debug)] struct ModuleId(NonZeroU64);
#[derive(PartialEq,Eq,Debug)] struct ModuleIdExhausted;
impl ModuleId {
""" + method + """
}
fn main(){
    let ids = AtomicU64::new(u64::MAX-1);
    let last = ModuleId::fresh(&ids).unwrap();
    assert_eq!(last.0.get(),u64::MAX);
    for _ in 0..2 {
        assert_eq!(ModuleId::fresh(&ids),Err(ModuleIdExhausted));
        assert_eq!(ids.load(Ordering::Relaxed),u64::MAX);
    }
    let mut dst = Vec::<u32>::new();
    assert!(dst.try_reserve(usize::MAX).is_err());
    let result=std::panic::catch_unwind(||{
        Vec::<u32>::with_capacity(std::hint::black_box(usize::MAX))
    });
    assert!(result.is_err());
}
""")
    sp.run([*RUST, *OPT, src, "-o", tmp / "issuer"], check=True)
    p = sp.run([tmp / "issuer"], check=True, capture_output=True)
    assert b"capacity overflow" in p.stderr, p.stderr[:300]
    print("actual fresh method refused twice, Vec capacity panic caught")


def inspect(tmp):
    ir = (tmp / "kernel.ll").read_text()
    for name in ("vec_control", "splice", "install", "Revision::advance", "Block::int_add", "Body::publish"):
        body = ir.split("; kernel::" + name + "\n", 1)[1].split("\n}", 1)[0]
        calls = [l for l in body.splitlines() if l.startswith(("; call ", "; invoke "))]
        panics = sum("panic" in c for c in calls)
        growth = sum("grow_one" in c for c in calls)
        print(name, "direct panic references", panics, "growth", growth,
              "dealloc", sum("__rust_dealloc" in c for c in calls))
        if name == "vec_control":
            assert growth
        elif name == "Body::publish":
            assert panics and "handle_alloc_error" in body
        elif name == "Block::int_add":
            assert "Body::publish" in body
        elif name == "Revision::advance":
            assert "Revision::carry" in body
        else:
            assert not panics and not growth and "handle_alloc_error" not in body
            assert not any("invoke " in l or "panic" in l for l in body.splitlines())
            direct = [l for l in body.splitlines() if " call " in l and not l.startswith(";")]
            assert all("@llvm." in l or "__rust_dealloc" in l for l in direct), direct


def controls(tmp, cmd):
    caller = (HERE / "caller.rs").read_text()
    cases = [
        ("foreign", "let v = twice(&mut b, x);",
         "scope(|mut other| {let _ = twice(&mut other, x);}); let v = x;", ["E0521", "E0597", "lifetime may not live long enough"]),
        ("reentry", "let reject = b.try_add(v, x, |_, _| Err(\"folder refused\"));",
         "let reject = b.try_add(v, x, |_, _| { let _=b.int_add(x,x); Err(\"folder refused\") });",
         ["E0499"]),
        ("forged", "let x = b.argument();", "let x = b.argument(); let _=x.0;", ["E0616"]),
        ("consumed", "b.ret(y)", "{ let _ = b.ret(y); b.ret(x) }", ["E0382"]),
    ]
    for name, old, new, want in cases:
        assert caller.count(old) == 1, old
        path = tmp / "reject.rs"
        path.write_text(caller.replace(old, new))
        p = sp.run([*cmd, path, "--emit=metadata", "--error-format=json", "-o", tmp/"bad.rmeta"],
                   text=True, capture_output=True)
        codes = [(m.get("code") or {}).get("code") or m["message"] for m in map(json.loads, p.stderr.splitlines()) if m.get("level") == "error"]
        assert p.returncode and set(codes).intersection(want), (name, p.stderr[:1000])
        print(name, codes)


def authority(tmp):
    src = HERE / "authority.rs"
    sp.run([*RUST, *OPT, src, "-o", tmp/"authority"], check=True)
    sp.run([tmp/"authority"], check=True)
    text = src.read_text()
    for before, after in [
        ("    lower(&mut b);", "    let _=m.interruptible(); lower(&mut b);"),
        ("m.scoped(|mut b| lower(&mut b))", "m.scoped(|mut b| { let _=m.interruptible(); lower(&mut b) })"),
    ]:
        assert text.count(before) == 1
        path = tmp/"overlap.rs"
        path.write_text(text.replace(before, after))
        result = sp.run([*RUST, path, "--emit=metadata", "-o", tmp/"overlap.rmeta"],
                        capture_output=True)
        assert result.returncode and b"E0499" in result.stderr, result.stderr[:750]
    print("ordinary and scoped admission, forget, quarantine and E0499 passed")


def run(tmp):
    authority(tmp)
    counters(tmp)
    for fault in (False, True):
        flags = ["--cfg", "cuts"] if fault else []
        sp.run([*RUST, *OPT, *flags, "--crate-type=lib", "--emit=llvm-ir,link",
                "--out-dir", tmp, HERE / "kernel.rs"], check=True)
        cmd = [*RUST, *OPT, *flags, "--extern", f"kernel={tmp / 'libkernel.rlib'}"]
        exe = tmp / "caller"
        sp.run([*cmd, HERE / "caller.rs", "-o", exe], check=True)
        if fault:
            for n in range(1, 5):
                sp.run([exe], env=dict(os.environ, CUT=str(n)), check=True)
            print("4 cuts times 2 operand patterns passed")
        else:
            inspect(tmp)
            sp.run([*cmd, HERE / "roots.rs", "-o", tmp / "roots"], check=True)
            sp.run([tmp / "roots"], check=True)
            controls(tmp, cmd)
            text = sp.check_output([exe])
            lab.execute("direct kernel", text, [(x, 2*x+42) for x in (1, 2, 7, 31)])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Require Python assertions")
    lab.tools()
    with tempfile.TemporaryDirectory() as work:
        run(Path(work))
