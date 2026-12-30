#![forbid(unsafe_code)]
use operand_probe::*;
// This helper works without any extra associated-type bounds on intermediate results.
pub fn chain<'p, 'f, W: Width, F: Folder, S: AvailableAt<'p>, X: AvailableAt<'p>>(
    writer: &mut Writer<'p, 'f, S, F>,
    x: Int<'f, W, X>,
) -> Result<IntId<'f, W>> {
    let y = writer.int_add(x, x)?;
    let z = writer.int_add(x, y)?;
    let combined = writer.int_add(y, z)?;
    Ok(combined.id())
}
