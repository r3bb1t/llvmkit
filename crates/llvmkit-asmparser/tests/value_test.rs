//! Ports of `llvm/unittests/IR/ValueTest.cpp` that need the `.ll` parser.

use llvmkit_asmparser::parser;

/// Port of `unittests/IR/ValueTest.cpp::TEST(ValueTest, setNameShrink)`,
/// whole: parse a module, take the function `@f1`, drop the last character of
/// its name, rename it to that, and read the name back.
#[test]
fn set_name_shrink() {
    let module_string = concat!("define void @f1() {\n", "bb0:\n", "  ret void\n", "}\n");
    let mut module = parser::parse_dynamic(module_string).expect("the module parses");

    let mut key = module.layout_token();
    let m = key.module();
    let f = m
        .resolve(m.function_dyn("f1").expect("@f1 is declared"))
        .expect("live ID");
    let mut name = f.name().unwrap_or_default();
    name.pop();
    f.set_name(&mut key, name)
        .expect("the shortened name is accepted");
    assert_eq!(f.name().unwrap_or_default(), "f");
}
