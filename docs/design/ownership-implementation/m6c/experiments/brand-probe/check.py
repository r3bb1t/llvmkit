"""Use the real llvmkit library and the existing owner-loan probe's guard."""
import json
from pathlib import Path
import subprocess as sp
import sys
import tempfile

here = Path(__file__).resolve().parent
root = next(p for p in here.parents if (p / "crates/llvmkit-ir").is_dir())
if len(sys.argv) != 2 or sys.argv[1] not in ("1.96.0", "1.101.0", "stable"):
    raise SystemExit("use check.py 1.96.0, check.py 1.101.0 or check.py stable")
toolchain = "+" + sys.argv[1]
sp.run(["rustc", toolchain, "--version"], check=True)


def build(package, manifest):
    out = sp.check_output([
        "cargo", toolchain, "build", "--lib", "--locked", "--quiet",
        "--manifest-path", manifest, "-p", package, "--message-format=json",
    ], text=True, cwd=root)
    return {r["target"]["name"]: Path(f) for r in map(json.loads, out.splitlines())
            if r["reason"] == "compiler-artifact" for f in r["filenames"]
            if f.endswith((".rlib", ".so", ".dylib", ".dll"))}


libraries = build("llvmkit-ir", root / "Cargo.toml")
ir = libraries["llvmkit_ir"]
guard = build("owner-loan-probe", here.parent / "owner-loan-probe/Cargo.toml")["generativity"]
rustc = ["rustc", toolchain, "--edition=2024", "--extern", f"llvmkit_ir={ir}",
         "--extern", f"generativity={guard}"]
for folder in sorted({path.parent for path in libraries.values()}):
    rustc += ["-L", f"dependency={folder}"]
source = (here / "main.rs").read_text()


def reject(name, program, reason, output, compiler=rustc):
    result = sp.run(compiler + ["--crate-name", name, "--emit=metadata", "--out-dir", output, "-"],
                    input=program, capture_output=True, text=True)
    if result.returncode == 0 or reason not in result.stderr:
        raise SystemExit(f"{name}: unexpected outcome\n{result.stderr}")
    print("PASS", name, reason)


with tempfile.TemporaryDirectory() as work:
    binary = Path(work) / "caller"
    sp.run(rustc + ["-Dwarnings", here / "main.rs", "-o", binary], check=True)
    sp.run([binary], check=True)

    for name, reason in [
        ("cross_named_brand_id_view", "E0277"),
        ("cross_module_metadata_attachment", "E0308"),
        ("cross_module_value_brand", "E0277"),
        ("dyn_brand_is_not_unique", "E0277"),
        ("position_at_end_needs_a_unique_brand", "E0277"),
        ("field_read_on_dyn_brand", "E0277"),
        ("availability_requires_its_position", "E0521"),
        ("available_cannot_escape", "lifetime may not live long enough"),
    ]:
        case = root / "crates/llvmkit-ir/tests/compile_fail" / (name + ".rs")
        reject(name, case.read_text(), reason, work)

    for name, good, bad, reason in [
        ("named_map", "table.insert(1, rebuilt)", "table.insert(1, original)", "E0308"),
        ("role_read", "output.inspect(&output_id)?", "output.inspect(&input_id)?", "E0308"),
        ("role_map", 'results.insert(1, output.emit("third")?)', "results.insert(1, input_id)", "E0308"),
        ("local_read", "right.inspect(&other)?", "right.inspect(&saved)?", "E0716"),
        ("local_collection", "right.inspect(&other)?", "let _jobs = vec![left, right]", "E0716"),
        ("local_static", "left.inspect(&saved)?", "require_static(&saved)", "E0716"),
        ("role_forge", "left.inspect(&saved)?",
         "labeled::role::<labeled::Local<'_>>()?.inspect(&saved)?", "E0308"),
        ("guard_reuse", "let mut right = labeled::local(second)?",
         "let mut right = labeled::local(first)?", "E0382"),
        ("scoped_read", "inner.inspect(&own)", "inner.inspect(&retained)", "E0521"),
        ("scope_escape", "outer.inspect(&retained)", "Ok(retained)", "lifetime may not live long enough"),
    ]:
        assert source.count(good) == 1
        reject(name, source.replace(good, bad), reason, work)

    # Keep the application across an actual crate boundary so the orphan
    # rules and private constructors face the same caller as the positive run.
    library = Path(work) / "libmodes.rlib"
    sp.run(rustc + ["-Dwarnings", "--crate-name", "modes", "--crate-type=lib",
                   here / "modes.rs", "-o", library], check=True)
    client = rustc + ["--extern", f"modes={library}"]
    sp.run(client + ["-Dwarnings", here / "jobs.rs", "-o", binary], check=True)
    sp.run([binary], check=True)
    jobs = (here / "jobs.rs").read_text()
    for name, good, bad, reason in [
        ("wrong_family", "output.module.observe(output_value)", "output.module.observe(left)", "E0308"),
        ("wrong_mode", "jobs[0].module.observe(left)", "single.module.observe(left)", "E0308"),
        ("wrong_block", "jobs[0].module.observe_block(left_block)",
         "output.module.observe_block(left_block)", "E0308"),
        ("wrong_map", "jobs[1].module.observe(own)?", "single.saved.insert(3, (left_block, left))", "E0308"),
        ("false_unique", "storable(&jobs)", "requires_unique(&jobs[0].module)", "E0277"),
        ("nested_reusable", "storable(&jobs)", 'Module::<Reusable<Lifted>>::reusable("z")?', "E0599"),
        ("reuse_as_unique", "storable(&jobs)", 'Module::<Reusable<Lifted>>::new("z")?', "E0599"),
        ("reuse_as_once", "storable(&jobs)", 'Module::<Reusable<Lifted>>::once("z")?', "E0599"),
        ("dynamic_registered", "storable(&jobs)", 'Module::<llvmkit_ir::DynBrand>::new("z")?', "E0599"),
        ("dynamic_once", "storable(&jobs)", 'Module::<llvmkit_ir::DynBrand>::once("z")?', "E0599"),
        ("orphan", "enum Final {}", "enum Final {} impl UniqueBrand for Reusable<Lifted> {}", "E0117"),
        ("extract_raw", "jobs[1].module.observe(own)?", "storable(&left.0)", "E0616"),
    ]:
        assert jobs.count(good) == 1
        reject(name, jobs.replace(good, bad), reason, work, client)

    # D13. Give a helper access to the private fields of this model.
    model = (here / "modes.rs").read_text()
    inside = """
pub fn cross<L: UniqueBrand, R: UniqueBrand>(
    module: &Module<Reusable<L>>, saved: Integer<Reusable<R>>,
) -> IrResult<()> {
    module.observe(saved)
}
"""
    reject("internal_label", model + inside, "E0308", work, rustc + ["--crate-type=lib"])

    # Negative control. Strip the wrappers inside the trial and repeat a
    # cross-label read. Only the real library's instance check remains.
    unwrapped = inside.replace("module.observe(saved)", "module.0.resolve(saved.0).map(|_| ())")
    sp.run(rustc + ["-Dwarnings", "--crate-name", "modes", "--crate-type=lib",
                   "-", "-o", library], input=model + unwrapped, text=True, check=True)
    anchor = "output.module.observe(output_value)?;"
    assert jobs.count(anchor) == 1
    misuse = jobs.replace(anchor, anchor + """
    assert!(matches!(modes::cross(&output.module, left), Err(IrError::ForeignValueId)));
    """)
    sp.run(client + ["-Dwarnings", "--crate-name", "raw_control", "-", "-o", binary],
           input=misuse, text=True, check=True)
    sp.run([binary], check=True)
    print("LIMIT stripping the trial wrappers loses label separation inside the library")

    # Retain the complete brand in the actual module, block and result
    # types, without assuming we can create multiple such owners today.
    typed = (here / "typed.rs").read_text()
    lib = rustc + ["--crate-type=lib"]
    sp.run(lib + ["-Dwarnings", "--emit=metadata", "--out-dir", work, here / "typed.rs"],
           check=True)
    for name, good, bad, reason in [
        ("typed_value", "module.resolve(saved)", "module.resolve(_other)", "E0277"),
        ("typed_block", "position_at_end_dyn(block)", "position_at_end_dyn(_other_block)", "E0308"),
        ("typed_position", "here.available_value(saved)", "here.available_value(_other)", "E0277"),
    ]:
        assert typed.count(good) == 1
        reject(name, typed.replace(good, bad), reason, work, lib)

    # One fresh identity per whole construction, independent of writer loans.
    # Compile the callback route with only the standard library, then add
    # the explicit guard entry in the same downstream client.
    trial = (here / "scope.rs").read_text()
    visits = (here / "visits.rs").read_text()
    basic = ["rustc", toolchain, "--edition=2024"]
    scoped = Path(work) / "libscope.rlib"
    for ordinary in [False, True]:
        cmd = basic.copy()
        if ordinary:
            cmd += ["--cfg", "ordinary", "--extern", f"generativity={guard}",
                    "-L", f"dependency={guard.parent}"]
        sp.run(cmd + ["-Dwarnings", "--crate-type=lib", here / "scope.rs", "-o", scoped],
               check=True)
        downstream = cmd + ["--extern", f"scope={scoped}"]
        sp.run(downstream + ["-Dwarnings", here / "visits.rs", "-o", binary], check=True)
        sp.run([binary], check=True)
        if not ordinary:
            sp.run(downstream + ["-Dwarnings", here / "factory.rs", "-o", binary], check=True)
            sp.run([binary], check=True)
            factory = (here / "factory.rs").read_text()
            # Compile the application and its consumer separately. Only the
            # application gets a direct dependency on the builder model.
            api, marker, _ = factory.partition("// Standalone controls")
            assert marker
            app = Path(work) / "libapp.rlib"
            sp.run(downstream + ["-Dwarnings", "--crate-type=lib", "--crate-name", "app",
                                 "-", "-o", app], input=api, text=True, check=True)
            consumer = basic + ["--extern", f"app={app}", "-L", f"dependency={work}"]
            usage = """
#![forbid(unsafe_code)]
use app::{Decoded, Lifter, StepInfo};
fn start() -> (Lifter, StepInfo) {
    let mut job = Lifter::new(Vec::new());
    let local = Decoded { doublings: 1 };
    let report = job.lift_one(&local);
    (job, report)
}
fn main() {
    let (mut job, first) = start();
    let saved = job.snapshot();
    let mut scratch = Decoded { doublings: 0 };
    let noop = job.lift_one(&scratch);
    scratch.doublings = 2;
    let last = job.lift_one(&scratch);
    let module = job.finish();
    assert_eq!(first, StepInfo { at: 0, doublings: 1 });
    assert_eq!(noop, StepInfo { at: 1, doublings: 0 });
    assert_eq!(last, StepInfo { at: 2, doublings: 2 });
    assert_eq!(module.lookup(&saved), Some(1));
    assert_eq!(module.evaluate(3), 24);
}
"""
            sp.run(consumer + ["-Dwarnings", "--crate-name", "consumer", "-", "-o", binary],
                   input=usage, text=True, check=True)
            sp.run([binary], check=True)
            print("PASS caller dropped and reused decoded inputs, retained reports through finish")
            for name, point, bad, reason in [
                ("private_builder", "let saved = job.snapshot();", "let _ = &job.work;", "E0616"),
                ("step_after_finish", "let module = job.finish();", "let _ = job.lift_one(&scratch);", "E0382"),
            ]:
                assert usage.count(point) == 1
                reject(name, usage.replace(point, point + bad), reason, work, consumer)
            anchor = "let _ = right.builder.save(y);"
            for name, bad in [
                ("owner_operand", "right.builder.entry().int_add(y, x);"),
                ("owner_map", "right.state.values.insert(1, x);"),
                ("owner_swap", "std::mem::swap(&mut left.builder, &mut right.builder);"),
                ("owner_state", "std::mem::swap(&mut left.state, &mut right.state);"),
                ("owner_leak", "storable(&y);"),
            ]:
                assert factory.count(anchor) == 1
                reject(name, factory.replace(anchor, bad), "E0521", work, downstream)
            for name, bad in [
                ("owner_return", "let _ = a.work.with_mut(|w| w.state.values[&0]);"),
                ("owner_read", "let _ = a.work.with(|w| w.state.values[&0]);"),
                ("owner_extract", "let _ = Lifter::new(vec![1]).work.finish(|w| w);"),
                ("owner_any", "a.work.with_mut(|w| { let _: &dyn std::any::Any = &w.state.values[&0]; });"),
            ]:
                point = "inspect(&mut a, &mut b);"
                assert factory.count(point) == 1
                reject(name, factory.replace(point, point + bad),
                       "lifetime may not live long enough", work, downstream)
            reject("owner_borrow", factory.replace("assert_eq!(input, bytes);", "storable(&reader);"),
                   "E0597", work, downstream)

            # D13. The component that sees the storage lifetime must not
            # be able to combine two packages under one identity.
            mix = """
pub fn combine<F: Family>(
    a: &mut Owned<F>, b: &mut Owned<F>,
    f: impl for<'i> FnOnce(&mut F::Work<'i>, &mut F::Work<'i>),
) {
    a.0.visit(|x| b.0.visit(|y| f(x, y)))
}
"""
            site = "mod identity {"
            assert trial.count(site) == 1
            internal = trial.replace(site, site + mix) + "\npub use identity::combine;"
            lib_cmd = basic + ["--crate-type=lib"]
            reject("owner_unify", internal, "E0521", work, lib_cmd)
            direct = internal.replace("a.0.visit(|x| b.0.visit(|y| f(x, y)))",
                                      "f(&mut a.0.work, &mut b.0.work)")
            reject("owner_inner_fields", direct, "E0616", work, lib_cmd)
            inside = trial.replace("mod sealed {", """mod sealed {
pub fn extract<F: super::Family>(a: super::Owned<F>) -> F::Work<'static> {
    a.0.work
}
""")
            reject("owner_outer_field", inside, "E0616", work, lib_cmd)

            # Remove only the inner higher-ranked bound. The public
            # with_mut signature is unchanged. The injected mix now compiles.
            rank = "run: impl for<'fresh> FnOnce(&mut F::Work<'fresh>) -> T"
            assert internal.count(rank) == 1
            weak = internal.replace(rank, "run: impl FnOnce(&mut F::Work<'id>) -> T")
            sp.run(lib_cmd + ["-Dwarnings", "--crate-name", "scope", "-", "-o", scoped],
                   input=weak, text=True, check=True)
            anchor = "let first = a.finish();"
            assert factory.count(anchor) == 1
            mixed = factory.replace(anchor, """
    scope::combine(&mut a.work, &mut b.work, |left, right| {
        left.state.values.insert(0, right.state.values[&0]);
    });
    let first = a.finish();""")
            assert mixed.count("first.evaluate(3), 24") == 1
            mixed = mixed.replace("first.evaluate(3), 24", "first.evaluate(3), 12")
            sp.run(downstream + ["-Dwarnings", "--crate-name", "weakened", "-", "-o", binary],
                   input=mixed, text=True, check=True)
            sp.run([binary], check=True, stdout=sp.DEVNULL)
            print("COUNTEREXAMPLE weakened inner visit admitted a foreign slot, giving 12 instead of 24")

    for name, good, bad, reason in [
        ("nested_add", "let z = twice(&mut b.entry(), y)", "let z = twice(&mut b.entry(), x)", "E0521"),
        ("nested_map", "table.insert(1, x)", "table.insert(1, y)", "E0521"),
        ("nested_save", "table.insert(1, x)", "b.save(x)", "E0521"),
        ("nested_finish", "b.finish(z)", "b.finish(x)", "E0521"),
        ("ordinary_mix", "let twice_y = twice(&mut b.entry(), y)",
         "let twice_y = twice(&mut b.entry(), x)", "E0716"),
        ("reuse_key", "b_key.into()", "a_key.into()", "E0382"),
        ("escape_local", "let saved = module.save(first)", "storable(&first); let saved = module.save(first)", "E0521"),
        ("escape_role", "output.evaluate(10)", "output.lookup(&jobs[0].saved).unwrap()", "E0308"),
    ]:
        assert visits.count(good) == 1
        reject(name, visits.replace(good, bad), reason, work, downstream)

    # Rename the library and withhold direct access to generativity.
    caller = basic + ["--extern", f"kit={scoped}", "-L", f"dependency={guard.parent}"]
    sp.run(caller + ["-Dwarnings", here / "handoff.rs", "-o", binary], check=True)
    sp.run([binary], check=True)
    handoff = (here / "handoff.rs").read_text()
    for name, good, bad, reason in [
        ("handoff_map", "step(&mut b);", "b.values.insert(0, a.values[&0]);", "E0716"),
        ("handoff_swap", "step(&mut b);", "std::mem::swap(&mut a.builder, &mut b.builder);", "E0716"),
        ("handoff_reuse", "let mut b = start(second);", "let mut b = start(first);", "E0382"),
        ("handoff_escape", "fn main() {",
         "fn local<'id>() -> Work<'id> { module_builder!(m: Lifted); start(m) }\nfn main() {", "E0515"),
        ("handoff_expression", "module_builder!(builder: Lifted);",
         "let builder = { module_builder!(m: Lifted); m };", "E0716"),
    ]:
        assert handoff.count(good) == 1
        reject(name, handoff.replace(good, bad), reason, work, caller)

    internal = """
pub fn cross<'a, 'b, R>(m: &mut ModuleBuilder<'a, R>, x: Integer<'b, R>) {
    m.adds.push([x, x]);
}
"""
    boundary = "\n}\n\npub use storage::"
    assert trial.count(boundary) == 1
    reject("different_storage", trial.replace(boundary, internal + boundary),
           "lifetime may not live long enough",
           work, basic + ["--crate-type=lib"])
    # Deliberately break the storage code. Reconstructing from a raw slot
    # remains possible wherever the private fields are directly visible.
    bypass = internal.replace("m.adds.push", """
    let x = Integer { slot: x.slot, brand: PhantomData };
    m.adds.push""")
    builder_bypass = bypass.replace("m.adds.push([x, x])", "m.append(x, x)")
    reject("builder_raw_slot", trial + builder_bypass, "E0616", work, basic + ["--crate-type=lib"])
    sp.run(basic + ["-Dwarnings", "--crate-type=lib", "--crate-name", "untyped",
                    "--emit=metadata", "--out-dir", work, "-"],
           input=trial.replace(boundary, bypass + boundary) + "\npub use storage::cross;",
           text=True, check=True)
    print("LIMIT raw slot reconstruction inside the representation still compiles")

    # Show the consequence of a constructor that lets a caller pick the
    # lifetime. Both functions allocate slot 1. Numeric collisions alone
    # must never qualify an operand for emission.
    anchor = "mod identity {"
    assert trial.count(anchor) == 1
    weak = trial.replace(anchor, anchor + """
    pub fn arbitrary<'id>() -> Key<'id> { Key(std::marker::PhantomData) }
    """) + """
pub fn unbound<'id, R>() -> ModuleBuilder<'id, R> {
    ModuleBuilder::new(identity::arbitrary())
}
"""
    sp.run(basic + ["-Dwarnings", "--crate-name", "scope", "--crate-type=lib",
                    "-", "-o", scoped], input=weak, text=True, check=True)
    mixed = """
#![forbid(unsafe_code)]
use scope::unbound;
enum Lifted {}
fn main() {
    let mut a = unbound::<Lifted>();
    let mut b = unbound::<Lifted>();
    let x = a.entry().arg();
    let y = b.entry().arg();
    let first = a.entry().int_add(x, x);
    let own = b.entry().int_add(y, y);
    let mixed = b.entry().int_add(own, first);
    assert_eq!(a.finish(first).evaluate(7), 14);
    assert_eq!(b.finish(mixed).evaluate(3), 12);
    println!("COUNTEREXAMPLE freely chosen lifetimes silently reused the other slot");
}
"""
    sp.run(basic + ["-Dwarnings", "--crate-name", "mixed", "--extern", f"scope={scoped}",
                    "-", "-o", binary], input=mixed, text=True, check=True)
    sp.run([binary], check=True)

    # Production integration boundary. A non-static identity cannot just
    # be substituted for the current ModuleBrand parameter.
    reject("borrowed_module_brand", """
pub struct Active<'id>(std::marker::PhantomData<fn(&'id ()) -> &'id ()>);
impl<'id> llvmkit_ir::ModuleBrand for Active<'id> {}
""", "E0478", work, lib)
