//! Closed fixture layouts. See memory.md for the intended generalization.
use super::*;
use llvmkit_ir::{FieldOf, FieldSelector, IrField, IrStruct, StructFieldAt, StructSchema};
use std::{marker::PhantomData, rc::Rc};

#[derive(IrStruct, Copy, Clone)]
pub struct Record {
    pub count: i32,
    pub offset: i64,
}
#[derive(IrStruct, Copy, Clone)]
pub struct Page {
    pub header: Record,
    pub counters: [i64; 4],
}

mod sealed {
    pub trait Layout {}
}
pub trait Layout: sealed::Layout + IrField + Typed<Facts = ()> {
    const TEXT: &'static str;
    const ALIGN: u32;
}
macro_rules! layout {
    ($t:ty,$text:literal,$a:literal) => {
        impl sealed::Layout for $t {}
        impl Layout for $t {
            const TEXT: &'static str = $text;
            const ALIGN: u32 = $a;
        }
    };
}
layout!(i32, "i32", 4);
layout!(i64, "i64", 8);
layout!(Record, "{i32, i64}", 8);
layout!([i64; 4], "[4 x i64]", 8);
layout!(Page, "{{i32, i64}, [4 x i64]}", 8);

#[derive(Copy, Clone)]
pub struct Natural;
#[derive(Copy, Clone)]
pub struct Interpreted;
#[derive(Copy, Clone)]
pub struct Pointer;
#[derive(Copy, Clone)]
pub struct Address<'id, T, A = Natural> {
    value: Value<'id, Pointer>,
    align: u32,
    schema: PhantomData<fn(T, A) -> (T, A)>,
}
impl<'id, T, A> Address<'id, T, A> {
    pub fn pointer(self) -> Value<'id, Pointer> {
        self.value
    }
}
impl<'id, T: Layout> Address<'id, T> {
    fn stack(value: Value<'id, Pointer>) -> Self {
        Self {
            value,
            align: T::ALIGN,
            schema: PhantomData,
        }
    }
}

#[derive(Clone)]
pub struct Id<T: Typed> {
    facts: T::Facts,
    owner: Rc<()>,
    raw: Raw,
    shape: PhantomData<fn(T) -> T>,
}
#[derive(Debug, PartialEq)]
pub struct WrongBlock;
pub enum RecordField<'id> {
    Count(Address<'id, i32>),
    Offset(Address<'id, i64>),
}
#[derive(Debug)]
pub struct FieldOutOfRange(pub u32);
#[derive(Copy, Clone)]
pub struct CompareExchange;
impl Typed for CompareExchange {
    type Facts = ();
}
impl Typed for Pointer {
    type Facts = ();
}
impl Typed for Record {
    type Facts = ();
}
impl Typed for Page {
    type Facts = ();
}
impl Typed for [i64; 4] {
    type Facts = ();
}
impl<'id, C> Block<'id, C> {
    pub fn id<T: Typed>(&mut self, v: Value<'id, T>) -> Id<T> {
        Id {
            owner: self.body().owner.clone(),
            raw: v.raw,
            facts: v.facts,
            shape: PhantomData,
        }
    }
    pub fn admit<T: Typed>(&mut self, id: &Id<T>) -> Result<Value<'id, T>, WrongBlock> {
        if Rc::ptr_eq(&id.owner, &self.body().owner) {
            Ok(Value::restore(id.raw, id.facts))
        } else {
            Err(WrongBlock)
        }
    }
    pub fn alloca<T: Layout>(&mut self) -> Address<'id, T> {
        Address::stack(self.instruction(format!("alloca {}, align {}", T::TEXT, T::ALIGN)))
    }
    pub fn interpret<T: Layout>(&self, p: Value<'id, Pointer>) -> Address<'id, T, Interpreted> {
        Address {
            value: p,
            align: 1,
            schema: PhantomData,
        }
    }
    pub fn field_gep<S: Layout + StructSchema, const I: u32>(
        &mut self,
        base: Address<'id, S>,
        field: FieldSelector<S, I>,
    ) -> Address<'id, FieldOf<S, I>>
    where
        S::Fields: StructFieldAt<I>,
        FieldOf<S, I>: Layout,
    {
        Address::stack(self.instruction(format!(
            "getelementptr {}, ptr {}, i32 0, i32 {}",
            S::TEXT,
            base.value.raw,
            field.index()
        )))
    }
    pub fn field_at(
        &mut self,
        base: Address<'id, Record>,
        index: u32,
    ) -> Result<RecordField<'id>, FieldOutOfRange> {
        match index {
            0 => Ok(RecordField::Count(
                self.field_gep(base, RecordFields::COUNT),
            )),
            1 => Ok(RecordField::Offset(
                self.field_gep(base, RecordFields::OFFSET),
            )),
            other => Err(FieldOutOfRange(other)),
        }
    }
    pub fn array_gep(
        &mut self,
        base: Address<'id, [i64; 4]>,
        index: impl Operand<'id, i64>,
    ) -> Address<'id, i64> {
        Address::stack(self.instruction(format!(
            "getelementptr {}, ptr {}, i32 0, i64 {}",
            <[i64; 4]>::TEXT,
            base.value.raw,
            index.operand().raw
        )))
    }
    /// Load the exact type selected by the address.
    pub fn load<T: Layout, A>(&mut self, p: Address<'id, T, A>) -> Value<'id, T> {
        self.instruction(format!(
            "load {}, ptr {}, align {}",
            T::TEXT,
            p.value.raw,
            p.align
        ))
    }
    pub fn store<T: Layout, A>(&mut self, v: impl Operand<'id, T>, p: Address<'id, T, A>) {
        self.body().operations.push(format!(
            "store {} {}, ptr {}, align {}",
            T::TEXT,
            v.operand().raw,
            p.value.raw,
            p.align
        ));
    }
    pub fn extract_value<S: Layout + StructSchema, const I: u32>(
        &mut self,
        v: Value<'id, S>,
        f: FieldSelector<S, I>,
    ) -> Value<'id, FieldOf<S, I>>
    where
        S::Fields: StructFieldAt<I>,
        FieldOf<S, I>: Layout,
    {
        self.instruction(format!("extractvalue {} {}, {}", S::TEXT, v.raw, f.index()))
    }
    pub fn insert_value<S: Layout + StructSchema, const I: u32>(
        &mut self,
        v: Value<'id, S>,
        x: impl Operand<'id, FieldOf<S, I>>,
        f: FieldSelector<S, I>,
    ) -> Value<'id, S>
    where
        S::Fields: StructFieldAt<I>,
        FieldOf<S, I>: Layout,
    {
        self.instruction(format!(
            "insertvalue {} {}, {} {}, {}",
            S::TEXT,
            v.raw,
            FieldOf::<S, I>::TEXT,
            x.operand().raw,
            f.index()
        ))
    }
    pub fn atomic_load(&mut self, p: Address<'id, i64>, order: AtomicLoadOrdering) -> Int<'id> {
        self.instruction(format!(
            "load atomic i64, ptr {} {order}, align 8",
            p.value.raw
        ))
    }
    pub fn atomic_store(&mut self, x: Int<'id>, p: Address<'id, i64>, order: AtomicStoreOrdering) {
        self.body().operations.push(format!(
            "store atomic i64 {}, ptr {} {order}, align 8",
            x.raw, p.value.raw
        ));
    }
    pub fn atomic_add(
        &mut self,
        p: Address<'id, i64>,
        x: Int<'id>,
        order: AtomicRmwOrdering,
    ) -> Int<'id> {
        self.instruction(format!(
            "atomicrmw add ptr {}, i64 {} {order}, align 8",
            p.value.raw, x.raw
        ))
    }
    pub fn cmpxchg(
        &mut self,
        p: Address<'id, i64>,
        compare: Int<'id>,
        replacement: Int<'id>,
        success: CmpXchgSuccessOrdering,
        failure: CmpXchgFailureOrdering,
    ) -> Value<'id, CompareExchange> {
        self.instruction(format!(
            "cmpxchg ptr {}, i64 {}, i64 {} {success} {failure}, align 8",
            p.value.raw, compare.raw, replacement.raw
        ))
    }
    pub fn extract_success(&mut self, x: Value<'id, CompareExchange>) -> Int<'id, bool> {
        self.instruction(format!("extractvalue {{i64, i1}} {}, 1", x.raw))
    }
    pub fn extract_old(&mut self, x: Value<'id, CompareExchange>) -> Int<'id> {
        self.instruction(format!("extractvalue {{i64, i1}} {}, 0", x.raw))
    }
    pub fn fence(&mut self, order: FenceOrdering) {
        self.body().operations.push(format!("fence {order}"));
    }
}
