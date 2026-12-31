//! Check current imported argument types once and keep the typed integer IDs.
#![forbid(unsafe_code)]
use llvmkit_asmparser::parse_dynamic;
use llvmkit_ir::{
    ArrayType, DynBrand, IntDyn, IntValue, IntValueId, Module, PointerType, StructType, Verified,
};
use std::marker::PhantomData;
type Id = IntValueId<IntDyn, DynBrand>;
type Exact<'id> = PhantomData<fn(&'id ()) -> &'id ()>;
#[derive(Clone, Copy)]
struct Member<'id> {
    value: Id,
    tag: Exact<'id>,
}
struct Group {
    members: [Id; 2],
    width: u32,
}
type Ir = Module<DynBrand, Verified>;
impl Group {
    fn admit(ir: &Ir, first: u32, second: u32) -> Option<Self> {
        let f = ir.resolve(ir.function_dyn("args")?).ok()?;
        let get = |i| IntValue::<IntDyn, _, _>::try_from(f.param(i).ok()?.as_erased()).ok();
        let (a, b) = (get(first)?, get(second)?);
        (a.ty() == b.ty()).then(|| Self {
            members: [a.id(), b.id()],
            width: a.ty().bit_width(),
        })
    }
    fn with<R>(&self, visit: impl for<'id> FnOnce([Member<'id>; 2]) -> R) -> R {
        visit(self.members.map(|value| Member {
            value,
            tag: PhantomData,
        }))
    }
}
fn choose<T>(a: T, b: T, last: bool) -> T {
    if last { b } else { a }
}
fn retain<'id>(a: Member<'id>, b: Member<'id>) -> [Id; 2] {
    [a.value, b.value]
}
fn parse() -> Ir {
    parse_dynamic(
        "%A = type { i32, [2 x { i64, ptr addrspace(3) }] }
%B = type { i32, [2 x { i64, ptr addrspace(3) }] }
declare void @args(i37, i37, i39, i39, %A, %B, %A, ptr, ptr addrspace(3))",
    )
    .unwrap()
    .verify()
    .unwrap()
}
fn main() {
    let m = parse();
    let a = Group::admit(&m, 0, 1).unwrap();
    let b = Group::admit(&m, 2, 3).unwrap();
    assert!(Group::admit(&m, 0, 2).is_none());
    assert!(Group::admit(&m, 0, 7).is_none());
    assert_eq!((a.width, b.width), (37, 39));
    let state = [a, b];
    for group in &state {
        let ids = group.with(|[x, y]| retain(choose(x, y, true), x));
        assert_eq!(ids, [group.members[1], group.members[0]]);
        for id in ids {
            assert_eq!(m.resolve(id).unwrap().ty().bit_width(), group.width);
        }
    }
    #[cfg(cross)]
    state[0].with(|[x, _]| state[1].with(|[_, y]| retain(x, y)));
    #[cfg(escape)]
    let _bad = state[0].with(|[x, _]| x);
    let other = parse();
    assert!(other.resolve(state[0].members[0]).is_err());
    let f = m.resolve(m.function_dyn("args").unwrap()).unwrap();
    let t = |i| f.param(i).unwrap().ty();
    let a = StructType::try_from(t(4)).unwrap();
    let b = StructType::try_from(t(5)).unwrap();
    assert!(a.is_layout_identical(b));
    assert!(t(4) != t(5) && t(4) == t(6) && t(7) != t(8));
    let arr = ArrayType::try_from(a.fields().nth(1).unwrap()).unwrap();
    assert_eq!(arr.len(), 2);
    let inner = StructType::try_from(arr.element()).unwrap();
    let field = inner.fields().nth(1).unwrap();
    assert!(field == t(8));
    let p = PointerType::<llvmkit_ir::Space<3>, _, _>::try_from(field).unwrap();
    assert!(p.address_space() != llvmkit_ir::AddressSpace::DEFAULT);
    #[cfg(raw)]
    {
        let [mut left, mut right] = state;
        std::mem::swap(&mut left.members[0], &mut right.members[0]);
        assert_ne!(
            m.resolve(left.members[0]).unwrap().ty().bit_width(),
            left.width
        );
        println!("A raw ID swap invalidated the group");
    }
    println!("i37 and i39 preserved, distinct module rejected, layouts match but types differ");
}
