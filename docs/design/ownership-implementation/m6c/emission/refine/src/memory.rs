//! Fixed, unpacked schemas for the typed path experiment.
use super::*;
use llvmkit_ir::{FieldOf, FieldSelector, IrStruct, StructFieldAt, StructSchema};

#[derive(IrStruct, Copy, Clone)]
pub struct Header {
    pub count: i32,
    pub offset: i64,
}
#[derive(IrStruct, Copy, Clone)]
pub struct Record {
    pub header: Header,
    pub counters: [i64; 4],
}
#[derive(IrStruct, Copy, Clone)]
#[llvmkit(name = "Header")]
pub struct OtherHeader {
    pub count: i64,
    pub offset: i64,
}

#[derive(Debug, PartialEq)]
pub struct BodyMismatch(pub &'static str);
pub(super) type Schemas = std::collections::BTreeMap<&'static str, String>;

mod sealed {
    pub trait Layout {
        fn definitions() -> Vec<(&'static str, String)> {
            Vec::new()
        }
    }
    pub trait Selection<S> {}
}
pub trait Layout: sealed::Layout {
    fn text() -> String;
}
impl sealed::Layout for i64 {}
impl Layout for i64 {
    fn text() -> String {
        "i64".into()
    }
}
impl sealed::Layout for i32 {}
impl Layout for i32 {
    fn text() -> String {
        "i32".into()
    }
}
impl math::sealed::Shape for i32 {}
impl Shape for i32 {
    type Facts = ();
}
trait Members {
    fn nested() -> Vec<(&'static str, String)>;
    fn body() -> String;
}
impl<A: Layout, B: Layout> Members for (A, B) {
    fn nested() -> Vec<(&'static str, String)> {
        let mut defs = A::definitions();
        defs.extend(B::definitions());
        defs
    }
    fn body() -> String {
        format!("{{ {}, {} }}", A::text(), B::text())
    }
}
macro_rules! schema {
    ($t:ty) => {
        impl sealed::Layout for $t {
            fn definitions() -> Vec<(&'static str, String)> {
                type Fields = <$t as StructSchema>::Fields;
                let mut all = Fields::nested();
                all.push((Self::NAME, Fields::body()));
                all
            }
        }
        impl Layout for $t {
            fn text() -> String {
                format!("%{}", Self::NAME)
            }
        }
    };
}
schema!(Header);
schema!(Record);
schema!(OtherHeader);
// Closed, bounded grammar keeps the test away from unsized or overflowing types.
impl sealed::Layout for [i64; 4] {}
impl sealed::Layout for [Record; 4] {
    fn definitions() -> Vec<(&'static str, String)> {
        <Record as sealed::Layout>::definitions()
    }
}
impl<T: Layout, const N: usize> Layout for [T; N]
where
    Self: sealed::Layout,
{
    fn text() -> String {
        format!("[{N} x {}]", T::text())
    }
}

pub struct Address<P, T> {
    word: Word,
    stamp: Exact<(P, T)>,
    confinement: PhantomData<Rc<()>>,
}
impl<P, T> Clone for Address<P, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<P, T> Copy for Address<P, T> {}
impl<P, T> Address<P, T> {
    fn new(word: Word) -> Self {
        Self {
            word,
            stamp: PhantomData,
            confinement: PhantomData,
        }
    }
}

/// The type projection and the indices are both supplied by real LLVMKit selectors.
pub trait FieldSelection<S: StructSchema>: sealed::Selection<S> {
    type Leaf;
    fn indices(&self) -> &[u32];
    fn then<const I: u32>(
        self,
        next: FieldSelector<Self::Leaf, I>,
    ) -> FieldPath<S, FieldOf<Self::Leaf, I>>
    where
        Self: Sized,
        Self::Leaf: StructSchema,
        <Self::Leaf as StructSchema>::Fields: StructFieldAt<I>,
    {
        let mut indices = self.indices().to_vec();
        indices.push(next.index());
        FieldPath {
            indices,
            stamp: PhantomData,
        }
    }
}
impl<S: StructSchema, const I: u32> sealed::Selection<S> for FieldSelector<S, I> where
    S::Fields: StructFieldAt<I>
{
}
impl<S: StructSchema, const I: u32> FieldSelection<S> for FieldSelector<S, I>
where
    S::Fields: StructFieldAt<I>,
{
    type Leaf = FieldOf<S, I>;
    fn indices(&self) -> &[u32] {
        &[I]
    }
}
pub struct FieldPath<R, L> {
    indices: Vec<u32>,
    stamp: Exact<(R, L)>,
}
impl<R, L> sealed::Selection<R> for &FieldPath<R, L> {}
impl<R: StructSchema, L> FieldSelection<R> for &FieldPath<R, L> {
    type Leaf = L;
    fn indices(&self) -> &[u32] {
        &self.indices
    }
}

pub(super) enum Memory {
    Alloca(String),
    Array(String, Word, Word),
    Field(String, Word, Vec<u32>),
    Load(String, Word),
    Store(String, Word, Word),
}
impl Memory {
    pub(super) fn print(&self, i: usize) -> String {
        match self {
            Self::Alloca(t) => format!("  %v{i} = alloca {t}, align 1\n"),
            Self::Array(t, a, x) => {
                format!("  %v{i} = getelementptr {t}, ptr {a}, i32 0, i64 {x}\n")
            }
            Self::Field(t, a, path) => {
                let tail = path
                    .iter()
                    .map(|n| format!(", i32 {n}"))
                    .collect::<String>();
                format!("  %v{i} = getelementptr {t}, ptr {a}, i32 0{tail}\n")
            }
            Self::Load(t, a) => format!("  %v{i} = load {t}, ptr {a}, align 1\n"),
            Self::Store(t, x, a) => format!("  store {t} {x}, ptr {a}, align 1\n"),
        }
    }
}

impl<P> Emitter<'_, P> {
    pub fn alloca<T: Layout>(&mut self) -> Result<Address<P, T>, BodyMismatch> {
        let mut planned = Schemas::new();
        for (name, body) in T::definitions() {
            match self.schemas.get(name).or_else(|| planned.get(name)) {
                Some(existing) if *existing != body => return Err(BodyMismatch(name)),
                Some(_) => {}
                None => {
                    planned.insert(name, body);
                }
            }
        }
        let row = Row::Memory(Memory::Alloca(T::text()));
        self.schemas.append(&mut planned);
        Ok(Address::new(self.push(row)))
    }
    pub fn array_gep<T: Layout, const N: usize>(
        &mut self,
        base: Address<P, [T; N]>,
        idx: Int<P>,
    ) -> Address<P, T>
    where
        [T; N]: Layout,
    {
        Address::new(self.push(Row::Memory(Memory::Array(
            <[T; N]>::text(),
            base.word,
            idx.raw,
        ))))
    }
    pub fn field_gep<S: StructSchema + Layout, F: FieldSelection<S>>(
        &mut self,
        base: Address<P, S>,
        fields: F,
    ) -> Address<P, F::Leaf> {
        Address::new(self.push(Row::Memory(Memory::Field(
            S::text(),
            base.word,
            fields.indices().to_vec(),
        ))))
    }
    pub fn load<T: Layout + Shape<Facts = ()>>(&mut self, a: Address<P, T>) -> Value<P, T> {
        Value::new(self.push(Row::Memory(Memory::Load(T::text(), a.word))))
    }
    pub fn store<T: Layout + Shape<Facts = ()>>(&mut self, x: Value<P, T>, a: Address<P, T>) {
        self.rows
            .push(Row::Memory(Memory::Store(T::text(), x.raw, a.word)));
    }
}
impl<P, S: Signature, O, B: ModuleBrand> Block<'_, P, S, O, B> {
    pub fn alloca<T: Layout>(&mut self) -> Result<Address<P, T>, BodyMismatch> {
        self.emitter().alloca()
    }
    pub fn array_gep<T: Layout, const N: usize>(
        &mut self,
        base: Address<P, [T; N]>,
        idx: Int<P>,
    ) -> Address<P, T>
    where
        [T; N]: Layout,
    {
        self.emitter().array_gep(base, idx)
    }
    pub fn field_gep<R: StructSchema + Layout, F: FieldSelection<R>>(
        &mut self,
        base: Address<P, R>,
        fields: F,
    ) -> Address<P, F::Leaf> {
        self.emitter().field_gep(base, fields)
    }
    pub fn load<T: Layout + Shape<Facts = ()>>(&mut self, a: Address<P, T>) -> Value<P, T> {
        self.emitter().load(a)
    }
    pub fn store<T: Layout + Shape<Facts = ()>>(&mut self, x: Value<P, T>, a: Address<P, T>) {
        self.emitter().store(x, a)
    }
}
