#![forbid(unsafe_code)]
use refine::*;
fn field<T: llvmkit_ir::IrField>() {}
fn main() {
    field::<[i64; 4]>();
    field::<Record>();
    #[cfg(production_array)]
    field::<[Record; 4]>();
    #[cfg(production_handle)]
    {
        fn handle<B: llvmkit_ir::ModuleBrand>(
            _: llvmkit_ir::ArrayValue<'_, Record, llvmkit_ir::ArrLen<4>, B>,
        ) {
        }
    }
    let mut cx = Context::try_current().unwrap();
    let mut storage = Storage::default();
    let mut e = storage
        .module()
        .unwrap()
        .add_function::<fn(i64, i64) -> i64>("access")
        .unwrap()
        .entry(&mut cx);
    let (seed, index) = e.params();
    let a = e.alloca::<[Record; 4]>().unwrap();
    let i = e.int_and(index, 3i64);
    let r = e.array_gep(a, i);
    let path = RecordFields::HEADER.then(HeaderFields::OFFSET);
    let addr = e.field_gep(r, &path);
    #[cfg(mismatched)]
    let _ = RecordFields::HEADER.then(RecordFields::COUNTERS);
    #[cfg(non_record)]
    let _ = e.field_gep(addr, HeaderFields::COUNT);
    #[cfg(whole_array)]
    let _ = e.field_gep(a, &path);
    #[cfg(non_address)]
    let _ = e.load(seed);
    #[cfg(wrong_store)]
    {
        let h = e.field_gep(r, RecordFields::HEADER);
        let count = e.field_gep(h, HeaderFields::COUNT);
        e.store(seed, count);
    }
    #[cfg(bad_path)]
    let _ = e.field_gep(r, HeaderFields::OFFSET);
    #[cfg(scalar_index)]
    let _ = e.array_gep(r, i);
    e.store(seed, addr);
    let result = e.load(addr);
    e.ret(result);
}
