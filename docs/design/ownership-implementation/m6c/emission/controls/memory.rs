#![forbid(unsafe_code)]
use emission::*;
fn main(){
    let mut s=Storage::default();
    make_guard!(id);
    let mut b=s.module().unwrap().add_function(Declaration(0),id).append_block();
    let x=b.params().0;
    let p=b.alloca::<Record>();
    let offset=b.field_gep(p,RecordFields::OFFSET);
    let count=b.field_gep(p,RecordFields::COUNT);
    let id=b.id(x);
    let _=(&id,count);
    #[cfg(schema)]
    b.field_gep(p,PageFields::HEADER);
    #[cfg(pointer)]
    b.load(offset.pointer());
    #[cfg(narrow_store)]
    b.store(x,count);
    #[cfg(wrong_member)]
    {
        let r=b.load(p);
        b.insert_value(r,x,RecordFields::COUNT);
    }
    #[cfg(array_record)]
    b.alloca::<[Record;4]>();
    #[cfg(no_admission)]
    b.int_add(x,id);
    #[cfg(bad_release)]
    b.atomic_load(offset,AtomicLoadOrdering::Release);
    #[cfg(bad_acquire)]
    b.atomic_store(x,offset,AtomicStoreOrdering::Acquire);
    #[cfg(bad_fence)]
    b.fence(FenceOrdering::Monotonic);
    #[cfg(bad_compare)]
    b.cmpxchg(offset,x,x,CmpXchgSuccessOrdering::Acquire,CmpXchgFailureOrdering::Release);
    #[cfg(alignment)]
    {
        let unknown=b.interpret::<i64>(offset.pointer());
        b.atomic_load(unknown,AtomicLoadOrdering::Acquire);
    }
    let old=b.load(offset);
    b.ret(old);
}
