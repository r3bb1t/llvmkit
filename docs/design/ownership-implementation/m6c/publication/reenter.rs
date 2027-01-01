//! Runs on unmodified LLVMKit. This is intentionally adversarial client code.
#![forbid(unsafe_code)]
use llvmkit_ir::{IrError, IrResult, Linkage, Module};
use std::fmt::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};

struct Before<F: Fn()>(F);
impl<F: Fn()> AsRef<str> for Before<F> {
    fn as_ref(&self) -> &str {
        (self.0)();
        "outer"
    }
}
struct After;
impl AsRef<str> for After {
    fn as_ref(&self) -> &str {
        "after"
    }
}
impl Drop for After {
    fn drop(&mut self) {
        std::panic::resume_unwind(Box::new("after"))
    }
}

struct Sink<F: FnOnce()>(Option<F>);
impl<F: FnOnce()> Write for Sink<F> {
    fn write_str(&mut self, _: &str) -> fmt::Result {
        if let Some(f) = self.0.take() {
            f();
        }
        Ok(())
    }
}

fn main() -> IrResult<()> {
    let mut m = Module::dynamic("callbacks")?;
    let mut key = m.layout_token();
    let ir = key.module();
    let f = key
        .globals()
        .add_typed_function_of::<fn(i32) -> i32, _>("main", Linkage::External)?;
    let f = ir.resolve(f)?;
    let (x,) = f.params();
    let entry = f.append_basic_block(&mut key, "entry")?;
    let b = f.builder(&mut key).try_position_at_end(entry)?;
    let folded = b.int_add(40_i32, 2_i32, Before(|| panic!("fold inspected a name")))?;
    let mut printer = Sink(Some(|| {
        let r = b.int_add(x, 7_i32, "during_print");
        assert!(matches!(r, Err(IrError::MutationWhilePrinting)));
    }));
    write!(&mut printer, "{ir}").unwrap();
    assert!(printer.0.is_none());
    let prefix = ir.to_string();
    let pre = catch_unwind(AssertUnwindSafe(|| {
        b.int_add(
            x,
            5_i32,
            Before(|| std::panic::resume_unwind(Box::new("before"))),
        )
    }));
    assert!(matches!(pre,Err(e) if e.downcast_ref::<&str>()==Some(&"before")));
    assert_eq!(prefix, ir.to_string());
    let y = b.int_add(
        x,
        folded,
        Before(|| {
            b.int_add(x, 1_i32, "inside").unwrap();
        }),
    )?;
    let post = catch_unwind(AssertUnwindSafe(|| b.int_add(x, 6_i32, After)));
    assert!(matches!(post,Err(e) if e.downcast_ref::<&str>()==Some(&"after")));
    let out = b.int_add(y, 3_i32, "after")?;
    b.ret(out)?;
    let text = m.verify()?.to_string();
    assert!(text.contains("%inside = add i32 %0, 1"), "{text}");
    assert!(text.contains("%outer = add i32 %0, 42"), "{text}");
    assert!(text.find("%inside").unwrap() < text.find("%outer").unwrap());
    assert!(text.contains("%after = add i32 %0, 6"), "{text}");
    assert!(text.contains("%after1 = add i32 %outer, 3"), "{text}");
    assert_eq!(text.matches(" = add ").count(), 4);
    print!("{text}");
    Ok(())
}
