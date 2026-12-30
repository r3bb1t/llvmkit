#![forbid(unsafe_code)]
use graph::*;
use std::marker::PhantomData;

// Pure application types. Consumer decides names and layout.
pub trait Repr {
    type Field<T: 'static>;
}
pub struct Flags<R: Repr> {
    pub bit: R::Field<bool>,
}
pub struct Cpu<R: Repr> {
    pub rax: R::Field<i64>,
    pub rbx: R::Field<i64>,
    pub flags: Flags<R>,
}
pub struct Concrete;
impl Repr for Concrete {
    type Field<T: 'static> = T;
}

pub struct Operands<'f, P>(PhantomData<Value<'f, i64, P>>);
pub struct Slots<'w, 'f>(PhantomData<Slot<'w, 'f, i64>>);
impl<'f, P> Repr for Operands<'f, P> {
    type Field<T: 'static> = Value<'f, T, P>;
}
impl<'w, 'f> Repr for Slots<'w, 'f> {
    type Field<T: 'static> = Slot<'w, 'f, T>;
}
pub type Inputs<'f, P> = Cpu<Operands<'f, P>>;
pub type Registers<'w, 'f> = Cpu<Slots<'w, 'f>>;
type Fields<R> = (
    <R as Repr>::Field<i64>,
    (<R as Repr>::Field<i64>, <R as Repr>::Field<bool>),
);
impl<R: Repr> Cpu<R> {
    pub fn from_parts((rax, (rbx, bit)): Fields<R>) -> Self {
        Self {
            rax,
            rbx,
            flags: Flags { bit },
        }
    }
    pub fn parts(self) -> Fields<R> {
        (self.rax, (self.rbx, self.flags.bit))
    }
}
pub type Body<'f> = BoundBlock<'f, (Saved<'f, i64>, (Saved<'f, i64>, Saved<'f, bool>))>;
pub struct Job<'f> {
    pub body: Body<'f>,
    pub address: u64,
    pub taken: bool,
    pub note: String,
}
impl<'f> Job<'f> {
    pub fn new(body: Body<'f>, address: u64, taken: bool) -> Self {
        Self {
            body,
            address,
            taken,
            note: String::new(),
        }
    }
    pub fn builder<'w>(
        &'w mut self,
        f: &'w mut Function<'f>,
    ) -> (Builder<'w, 'f, Active<'w>>, Registers<'w, 'f>) {
        let (ir, parts) = self.body.builder(f);
        (ir, Registers::from_parts(parts))
    }
    pub fn with_builder<R>(
        &mut self,
        f: &mut Function<'f>,
        run: impl for<'w> FnOnce(&mut Builder<'w, 'f, Active<'w>>, Registers<'w, 'f>) -> R,
    ) -> R {
        self.body
            .with_builder(f, |ir, parts| run(ir, Registers::from_parts(parts)))
    }
    pub fn terminator<'w>(self, f: &'w mut Function<'f>) -> (End<'w, 'f>, Inputs<'f, Active<'w>>) {
        let (end, parts) = self.body.terminator(f);
        (end, Inputs::from_parts(parts))
    }
}
pub fn update<'w, 'f>(
    ir: &mut Builder<'_, 'f, Active<'w>>,
    cpu: &mut Registers<'w, 'f>,
) -> Result<ValueId<'f, i64>> {
    let v = ir.int_add(cpu.rax.get(), cpu.rbx.get())?;
    cpu.rax.set(v);
    cpu.flags.bit.set(ir.icmp_gt(v, 0)?);
    Ok(v.id())
}
