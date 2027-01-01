#![forbid(unsafe_code)]
use surface::*;

#[derive(IrStruct)]
pub struct Header {
    pub version: i32,
    pub offset: i64,
}
#[derive(IrStruct)]
pub struct RecordData {
    pub header: Header,
    pub count: i32,
}
#[derive(IrStruct)]
pub struct Node {
    pub data: I<37>,
    pub next: Ptr<Node>,
}
type Record = RecordData;
fn bump<P>(entry: &mut Emitter<'_, P>, offset: Pointer<I<64>, P>) -> IntValue<I<64>, P> {
    let old = entry.load(offset);
    let next = entry.int_add(old, 4i64);
    entry.store(next, offset);
    next
}
fn compile<R>(m: &mut Bound<'_, R>) -> Result<(), Error> {
    let mut entry = m.add_function::<fn(i64, i64) -> i64>("records")?.entry();
    let (index, seed) = entry.params();
    let records = entry.alloca::<[Record; 256]>();
    let record = entry.array_gep(records, index);
    let header = entry.field_gep(record, Record::HEADER);
    let offset = entry.field_gep(header, Header::OFFSET);
    entry.store(seed, offset);
    let value = bump(&mut entry, offset);
    let key = offset.id();
    let again = entry.admit_pointer(key)?;
    let checked = entry.load(again);
    let final_slot = entry.field_gep(record, Record::HEADER.then(Header::OFFSET));
    let same = entry.load(final_slot);
    let total = entry.int_add(value, checked);
    let sum = entry.int_add(total, same);
    entry.ret(sum);

    let f = m.add_function::<fn(Ptr<i32>) -> i32>("increment")?;
    let (ptr,) = f.params();
    let mut entry = f.entry();
    let old = entry.load(ptr);
    let next = entry.int_add(old, 1i32);
    entry.store(next, ptr);
    entry.ret(next);

    let mut pick = m
        .add_function::<fn(Ptr<Ptr<i32>>, Ptr<i32>) -> Ptr<i32>>("pick")?
        .entry();
    let (slot, source) = pick.params();
    pick.store(source, slot);
    let loaded = pick.load(slot);
    pick.ret(loaded);

    let mut list = m.add_function::<fn(Ptr<Node>) -> I<37>>("head")?.entry();
    let (node,) = list.params();
    let link = list.field_gep(node, Node::NEXT);
    let tail = list.load(link);
    let item = list.field_gep(tail, Node::DATA);
    let data = list.load(item);
    list.ret(data);

    let mut address = m.add_function::<fn(Ptr<i64, 3>) -> i64>("space")?.entry();
    let (p,) = address.params();
    let loaded = address.load(p);
    address.ret(loaded);

    let mut opaque = m.add_function::<fn(Ptr) -> i32>("alias")?.entry();
    let (p,) = opaque.params();
    let word = p.interpret::<i32>();
    let v = opaque.load(word);
    let byte = p.interpret::<i8>();
    let b = opaque.trunc::<i8>(v);
    opaque.store(b, byte);
    let now = opaque.load(word);
    opaque.ret(now);

    let mut dynamic = m.add_function::<fn(Ptr) -> i64>("dynamic")?.entry();
    let (p,) = dynamic.params();
    let access = p.interpret_integer(37)?;
    let input = dynamic.load_integer(access);
    let out = dynamic.extend_to_i64(input)?;
    dynamic.ret(out);
    Ok(())
}
fn main() -> Result<(), Error> {
    let mut a = Module::new()?;
    {
        bind_module!(module = &mut a);
        compile(&mut module)?;
    }
    let mut b = Module::new()?;
    b.scope(|mut m| compile(&mut m))?;
    assert_eq!(a.ir()?, b.ir()?);
    print!("{}", a.ir()?);
    Ok(())
}
