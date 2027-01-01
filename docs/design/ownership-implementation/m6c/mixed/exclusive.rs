//! Quarantined alternative. The owner never lends a mutable state or a raw module.
#![forbid(unsafe_code)]
use llvmkit_ir::{DynBrand as B, IrResult, Linkage, Module, SsaBuilder, SsaState, TypedFunctionId};

struct Definition {
    module: Module<B>,
    fun: TypedFunctionId<i32, (i32,), B>,
    attachment: Option<Box<SsaState<B>>>,
}
struct Visit<'a>(&'a mut Definition);
impl Definition {
    fn new() -> IrResult<Self> {
        let mut module = Module::dynamic("claimed")?;
        let fun = module
            .layout_token()
            .globals()
            .add_typed_function::<i32, (i32,), _>("main", Linkage::External)?;
        Ok(Self {
            module,
            fun,
            attachment: None,
        })
    }
    fn claim(&mut self) -> IrResult<Option<Visit<'_>>> {
        if self.attachment.is_some() {
            return Ok(None);
        }
        let state =
            SsaState::for_function(&self.module, self.module.resolve(self.fun)?.as_function())?;
        self.attachment = Some(Box::new(state));
        Ok(Some(Visit(self)))
    }
    fn resume(&mut self) -> Option<Visit<'_>> {
        self.attachment.as_ref()?;
        Some(Visit(self))
    }
}
impl Visit<'_> {
    fn body(self) -> IrResult<()> {
        let d = self.0;
        let mut key = d.module.layout_token();
        let f = key.module().resolve(d.fun)?.as_function();
        let mut b =
            SsaBuilder::for_function(&mut key, f, d.attachment.as_deref_mut().expect("claimed"))?;
        let entry = b.create_block("entry")?;
        b.switch_to_block(entry)?;
        b.ret(42i32)?;
        b.finish()
    }
}
fn main() -> IrResult<()> {
    let mut d = Definition::new()?;
    assert!(d.resume().is_none());
    std::mem::forget(d.claim()?.expect("first claim"));
    let before = format!("{:?} {}", d.attachment, d.module);
    assert!(d.claim()?.is_none());
    assert_eq!(before, format!("{:?} {}", d.attachment, d.module));
    let mut d = std::thread::spawn(move || {
        d.resume().expect("original author").body()?;
        Ok::<_, llvmkit_ir::IrError>(d)
    })
    .join()
    .expect("worker")?;
    assert!(d.claim()?.is_none());
    d.module.verify_borrowed()?;
    println!("{}", d.module);
    Ok(())
}
