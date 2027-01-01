//! Fixture grammar. See ownership.md for the limits of this model.
use super::*;
mod flow;
pub use flow::*;
use std::{marker::PhantomData, mem};
pub(crate) type Exact<T> = PhantomData<fn(T) -> T>;
pub struct Origin<'id>(Exact<&'id ()>);

#[derive(Clone, Copy, Debug)]
pub struct Declaration(pub u32);
mod sealed {
    pub trait Spec {}
    pub trait Text {
        const IR: &'static str;
    }
    impl Text for () {
        const IR: &'static str = "void";
    }
    impl Text for i64 {
        const IR: &'static str = "i64";
    }
    impl Text for f64 {
        const IR: &'static str = "double";
    }
    impl Text for (i64,) {
        const IR: &'static str = "i64 %x";
    }
    impl Text for (f64,) {
        const IR: &'static str = "double %x";
    }
    impl Text for (i64, i64) {
        const IR: &'static str = "i64 %x, i64 %y";
    }
    impl Text for (i64, i64, bool) {
        const IR: &'static str = "i64 %x, i64 %y, i1 %cond";
    }
}
/// A closed demonstration set of actual LLVMKit signature projections.
pub trait Spec: sealed::Spec {
    type Signature: llvmkit_ir::FunctionSignature<Ret: sealed::Text, Params: sealed::Text>;
    fn ordinal(&self) -> u32;
}
fn result_name<D: Spec>() -> &'static str {
    <<D::Signature as llvmkit_ir::FunctionSignature>::Ret as sealed::Text>::IR
}
fn parameters<D: Spec>() -> &'static str {
    <<D::Signature as llvmkit_ir::FunctionSignature>::Params as sealed::Text>::IR
}
pub struct TypedDeclaration<S>(Declaration, Exact<S>);
impl Declaration {
    pub fn typed<S>(self) -> TypedDeclaration<S> {
        TypedDeclaration(self, PhantomData)
    }
}
impl sealed::Spec for Declaration {}
impl Spec for Declaration {
    type Signature = Same;

    fn ordinal(&self) -> u32 {
        self.0
    }
}
macro_rules! signature {
    ($ty:ty) => {
        impl sealed::Spec for TypedDeclaration<$ty> {}
        impl Spec for TypedDeclaration<$ty> {
            type Signature = $ty;

            fn ordinal(&self) -> u32 {
                self.0.0
            }
        }
    };
}
signature!(fn(i64, i64) -> i64);
signature!(fn(f64) -> f64);
signature!(fn(i64));
#[derive(Default)]
pub struct Storage {
    prior: Vec<Definition>,
    active: Definition,
}
#[derive(Default)]
struct Definition {
    declaration: Option<(u32, &'static str, &'static str)>,
    entry: Body,
    arms: [Body; 2],
}
#[derive(Default)]
pub(crate) struct Body {
    pub(crate) owner: std::rc::Rc<()>,
    pub(crate) operations: Vec<String>,
    end: Option<End>,
    pub(crate) prefix: &'static str,
}
enum End {
    Return(Raw),
    ReturnVoid,
    Branch(Raw),
    Flow(flow::Suffix),
}

/// Exclusive access to a completed sequence of definitions.
pub struct ModuleBuilder<'a, Brand = ()> {
    storage: &'a mut Storage,
    brand: Exact<Brand>,
}

#[derive(Debug)]
pub struct Incomplete;
impl Storage {
    pub fn module(&mut self) -> Result<ModuleBuilder<'_>, Incomplete> {
        let r = &self.active;
        if r.declaration.is_some()
            && (r.entry.end.is_none()
                || (matches!(r.entry.end, Some(End::Branch(_)))
                    && r.arms.iter().any(|b| b.end.is_none())))
        {
            return Err(Incomplete);
        }
        Ok(ModuleBuilder {
            storage: self,
            brand: PhantomData,
        })
    }
    pub fn active_len(&self) -> usize {
        self.active.entry.operations.len()
    }
}
impl<'a, K> ModuleBuilder<'a, K> {
    pub fn add_function<'id, D: Spec>(
        self,
        d: D,
        _: Guard<'id>,
    ) -> FunctionBuilder<'id, Self, D::Signature> {
        let s = &mut *self.storage;
        if s.active.declaration.is_some() {
            let slot = s.prior.push_mut(Definition::default());
            mem::swap(slot, &mut s.active);
        }
        s.active.declaration = Some((d.ordinal(), result_name::<D>(), parameters::<D>()));
        FunctionBuilder(self, PhantomData)
    }
    /// Scope a whole definition. The callback returns the actual parent.
    pub fn define<D: Spec>(
        self,
        d: D,
        body: impl for<'id> FnOnce(
            FunctionBuilder<'id, ModuleBuilder<'a, Origin<'id>>, D::Signature>,
        ) -> ModuleBuilder<'a, Origin<'id>>,
    ) -> Self {
        make_guard!(id);
        let opened = ModuleBuilder {
            storage: self.storage,
            brand: PhantomData,
        };
        let result = body(opened.add_function(d, id));
        Self {
            storage: result.storage,
            brand: PhantomData,
        }
    }
    pub fn ir(&self) -> String {
        let mut out = String::new();
        let s = &*self.storage;
        for (i, r) in s.prior.iter().chain([&s.active]).enumerate() {
            if let Some((ordinal, result, params)) = r.declaration {
                out.push_str(&format!(
                    "define {result} @f{ordinal}_{i}({params}) {{\nentry:\n"
                ));
                r.entry.render(&mut out, result);
                if matches!(r.entry.end, Some(End::Branch(_))) {
                    let [yes, no] = &r.arms;
                    out.push_str("yes:\n");
                    yes.render(&mut out, result);
                    out.push_str("no:\n");
                    no.render(&mut out, result);
                }
                out.push_str("}\n")
            }
        }
        out
    }
}
impl Body {
    fn render(&self, out: &mut String, ty: &str) {
        for op in &self.operations {
            out.push_str(&format!("  {op}\n"));
        }
        match self.end {
            Some(End::Flow(ref exit)) => exit.render(out),
            Some(End::Return(v)) => out.push_str(&format!("  ret {ty} {v}\n")),
            Some(End::ReturnVoid) => out.push_str("  ret void\n"),
            Some(End::Branch(v)) => out.push_str(&format!("  br i1 {v}, label %yes, label %no\n")),
            None => (),
        }
    }
}

pub struct FunctionBuilder<'id, C, S = Same>(C, Exact<(&'id (), S)>);
/// The block owns the exclusive access it gives back at termination.
pub struct Block<'id, C, S = Same> {
    destination: C,
    access: fn(&mut C) -> &mut Body,
    origin: Exact<(&'id (), S)>,
}
impl<'id, 'a, K, S> FunctionBuilder<'id, ModuleBuilder<'a, K>, S> {
    pub fn append_block(self) -> Block<'id, ModuleBuilder<'a, K>, S> {
        Block {
            destination: self.0,
            access: |m| &mut m.storage.active.entry,
            origin: self.1,
        }
    }
}
impl<'id, C, S> Block<'id, C, S> {
    pub(crate) fn body(&mut self) -> &mut Body {
        (self.access)(&mut self.destination)
    }
    pub fn with<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        f(self)
    }
}
impl<'id, C> Block<'id, C, fn(i64, i64) -> i64> {
    pub fn params(&self) -> (Int<'id>, Int<'id>) {
        (Value::from_raw(Raw::X), Value::from_raw(Raw::Y))
    }
}
impl<'id, C> Block<'id, C, fn(f64) -> f64> {
    pub fn params(&self) -> (Value<'id, f64>,) {
        (Value::from_raw(Raw::X),)
    }
}
impl<'id, C> Block<'id, C, fn(i64)> {
    pub fn params(&self) -> (Int<'id>,) {
        (Value::from_raw(Raw::X),)
    }
    pub fn ret_void(mut self) -> C {
        self.body().end = Some(End::ReturnVoid);
        self.destination
    }
}
impl<'id, C> Block<'id, C> {
    pub fn params(&self) -> (Int<'id>, Int<'id>, Int<'id, bool>) {
        (
            Value::from_raw(Raw::X),
            Value::from_raw(Raw::Y),
            Value::from_raw(Raw::Condition),
        )
    }
}
impl<'id, C, S: llvmkit_ir::FunctionSignature> Block<'id, C, S>
where
    S::Ret: Shape,
{
    /// End this block and give back its actual surrounding object.
    pub fn ret(mut self, value: Value<'id, S::Ret>) -> C {
        self.body().end = Some(End::Return(value.raw));
        self.destination
    }
}
impl<'id, 'a, K> FunctionBuilder<'id, ModuleBuilder<'a, K>> {
    pub fn condition(&self) -> Int<'id, bool> {
        Value::from_raw(Raw::Condition)
    }
    pub fn cond_br<'y, 'n>(
        self,
        test: Int<'id, bool>,
        _: Guard<'y>,
        _: Guard<'n>,
    ) -> Block<'y, Block<'n, ModuleBuilder<'a, K>>> {
        let s = &mut self.0.storage.active;
        s.entry.end = Some(End::Branch(test.raw));
        s.arms = [
            Body {
                prefix: "y",
                ..Body::default()
            },
            Body {
                prefix: "n",
                ..Body::default()
            },
        ];
        Block {
            destination: Block {
                destination: self.0,
                access: |m| &mut m.storage.active.arms[1],
                origin: PhantomData,
            },
            access: |other| &mut other.destination.storage.active.arms[0],
            origin: PhantomData,
        }
    }
}

/// An isolated dynamic block collection. Each block has the same input signature.
#[derive(Default)]
pub struct Blocks(Vec<Body>);
#[derive(Clone)]
pub struct BlockId {
    index: usize,
    owner: std::rc::Rc<()>,
}
pub struct ClosedBlock<'a>(&'a mut Body);
impl ClosedBlock<'_> {
    pub fn ir(&self) -> String {
        let mut text = String::new();
        self.0.render(&mut text, result_name::<Declaration>());
        text
    }
}
impl Blocks {
    pub fn discover(&mut self) -> BlockId {
        let index = self.0.len();
        let body = self.0.push_mut(Body::default());
        BlockId {
            index,
            owner: body.owner.clone(),
        }
    }
    pub fn open<'id>(
        &mut self,
        label: &BlockId,
        _: Guard<'id>,
    ) -> Option<Block<'id, ClosedBlock<'_>>> {
        let body = self.0.get_mut(label.index)?;
        if !std::rc::Rc::ptr_eq(&body.owner, &label.owner) {
            return None;
        }
        if body.end.is_some() {
            return None;
        }
        Some(Block {
            destination: ClosedBlock(body),
            access: |c| c.0,
            origin: PhantomData,
        })
    }
}
