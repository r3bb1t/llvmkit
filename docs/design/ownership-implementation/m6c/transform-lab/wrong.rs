//! Negative semantic example. This program is deliberately wrong but structurally valid.
#![forbid(unsafe_code)]
use transformlab::*;
fn main() -> Result<()> {
    let mut m = Module::fixture(Shape::Chain, 1)?.verify()?;
    println!("{}", oracle::emit(&m).0);
    m.run(|e| {
        if let Some(add) = e.next_add() {
            let (_, rhs) = add.operands();
            add.replace_with(rhs);
        }
        Ok(())
    })?;
    m.audit()?;
    println!("; ---after---\n{}", oracle::emit(&m).0);
    Ok(())
}
