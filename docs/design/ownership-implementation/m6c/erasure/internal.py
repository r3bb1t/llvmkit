"""D13 mutations in disposable copies of the module that owns Row and Binding."""
from pathlib import Path
import subprocess as sp


def inspect(directory, rust, flags):
    current = Path("src/arguments.rs").read_text()
    text = sp.check_output(["git", "show", "affd2524:./src/arguments.rs"], text=True)
    path = directory / "arguments.rs"
    caller = directory / "inside.rs"
    client = Path("examples/arguments.rs").read_text()
    client = client.replace("use precision::arguments", "mod arguments;\nuse arguments")
    caller.write_text(client)
    command = [*rust, *flags, str(caller)]
    path.write_text(text)
    sp.run(command, check=True)
    sp.run([directory / "inside"], check=True)
    for label, old, new, code, diagnostic in [
        ("formal is not actual", "formal: Parameter(x)", "formal: Actual(x)", "E0308", "Parameter"),
        ("family", "Row::Integer(Binding", "Row::Address(Binding", "E0308", "PointerValue"),
        ("opaque row mutation", "Ok(List(admitted))",
         "let _ = &mut admitted.as_ref()[0]; Ok(List(admitted))", "E0596", "mutable"),
        ("raw list extraction", "Ok(List(admitted))",
         "let _: Vec<Row<'m, B>> = admitted; Ok(List(admitted))", "E0308", "Vec"),
    ]:
        assert old in text
        path.write_text(text.replace(old, new, 1))
        result = sp.run([*command, "--emit=metadata"], text=True, capture_output=True)
        assert result.returncode and code in result.stderr and diagnostic in result.stderr, result.stderr
        print("internal rejection", label, code)

    # Same category, different widths. This injection is *inside* the admission function.
    # Feed it separately well-formed pairs, then splice their fields before sealing.
    path.write_text(text.replace("    Ok(rows)", """
    if let [Row::Integer(first), Row::Integer(second)] = rows.as_mut_slice() {
        std::mem::swap(&mut first.incoming, &mut second.incoming);
    }
    Ok(rows)""") + """
pub fn audit<'m,B:ModuleBrand>(owner:ModuleView<'m,B>,x:Number<'m,B>,y:Number<'m,B>) {
    struct Pair<T>(T,T);
    impl<'m,B:ModuleBrand> Arguments<'m,B> for Pair<Number<'m,B>> {
        fn arity(&self)->usize { 2 }
        fn integer(&self,i:usize)->Option<Number<'m,B>>{[self.0,self.1].get(i).copied()}
        fn address(&self,_:usize)->Option<Address<'m,B>>{None}
    }
    let list = checked(owner,&[Formal::Integer(x),Formal::Integer(y)],&Pair(x,y)).unwrap();
    let Row::Integer(first) = &list.as_ref()[0] else { panic!("bad test construction") };
    assert_eq!(first.formal().ty().bit_width(),32);
    assert_eq!(first.incoming().ty().bit_width(),64);
}
""")
    caller.write_text(client.replace("let mut source = Values", """
    arguments::audit(ir.as_view(), a.as_dyn(), wide.as_dyn());
    let mut source = Values"""))
    sp.run(command, check=True)
    sp.run([directory / "inside"], check=True)
    print("counterexample inside checker compiled and observed i32 paired with i64")

    caller.write_text(client)
    path.write_text(current)
    sp.run(command, check=True)
    sp.run([directory / "inside"], check=True)
    splice = """
    if let [Row::Integer(first), Row::Integer(second)] = rows.as_mut_slice() {
        std::mem::swap(&mut first.incoming, &mut second.incoming);
    }
    Ok(List(rows))"""
    recreate = """
    if let [Row::Integer(first), Row::Integer(second)] = rows.as_mut_slice() {
        let x = first();
        let y = second();
        *first = move || Binding {
            ordinal: x.ordinal,
            formal: Parameter(x.formal.0),
            incoming: Actual(y.incoming.0),
        };
    }
    Ok(List(rows))"""
    for label, old, new, code, message in [
        ("opaque splice", "Ok(List(rows))", splice, "E0609", "incoming"),
        ("recreate closure", "Ok(List(rows))", recreate, "E0308", "closure"),
        ("input role", "integer(owner, i, Parameter(x)", "integer(owner, i, Actual(x)", "E0308", "Parameter"),
        ("family", "integer(owner, i, Parameter(x)", "address(owner, i, Parameter(x)", "E0308", "PointerValue")
    ]:
        assert current.count(old) == 1
        path.write_text(current.replace(old, new))
        result = sp.run([*command, "--emit=metadata"], text=True, capture_output=True)
        assert result.returncode and code in result.stderr and message in result.stderr, result.stderr
        print("new issuer rejection", label, code)

    # An entire accepted row remains movable. Its original ordinal travels with it.
    reverse = "rows.reverse(); Ok(List(rows))"
    path.write_text(current.replace("Ok(List(rows))", reverse))
    sp.run(command, check=True)
    bad = sp.run([directory / "inside"], text=True, capture_output=True)
    assert bad.returncode and "view.0.into_iter().eq" in bad.stderr, bad.stderr
    print("remaining counterexample: whole rows reorder, client order audit caught it")
