#![forbid(unsafe_code)]
// An intentionally wrong alternative. It still carries the function identity.
// Saving the ID while open gives no evidence that the block is open at attachment.
use block_probe::{BlockId, Function, Result, make_guard};

struct WeakTarget<'f>(BlockId<'f>);
struct WeakSwitch<'f> {
    cases: Vec<(i32, BlockId<'f>)>,
}
impl<'f> WeakSwitch<'f> {
    fn add_case(&mut self, key: i32, dest: WeakTarget<'f>) {
        self.cases.push((key, dest.0));
    }
}
fn main() -> Result<()> {
    make_guard!(key);
    let (mut f, _entry) = Function::new(key)?;
    let (dest, _body) = f.append_block::<()>()?.split();
    let saved = WeakTarget(dest.id());
    let mut switch = WeakSwitch { cases: Vec::new() };
    let sealed = dest.seal(&mut f).map_err(|e| e.reason)?;
    switch.add_case(7, saved);
    assert_eq!(switch.cases, vec![(7, sealed)]);
    println!("COUNTEREXAMPLE copied destination admitted a case after seal in the weak model");
    Ok(())
}
