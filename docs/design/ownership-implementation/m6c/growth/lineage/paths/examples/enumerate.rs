//! Finite cross-check of the real admission procedure. Never execute arbitrary cycles.
#![forbid(unsafe_code)]
use lineage::{Block, Label, Plain, bind_graph};
use llvmkit_ir::{BuilderError, IrError, IrResult};

// A terminal, a single destination or an unordered pair including repeated targets.
const ENDS: &[(usize, usize)] = &[
    (3, 3),
    (0, 3),
    (1, 3),
    (2, 3),
    (0, 0),
    (0, 1),
    (0, 2),
    (1, 1),
    (1, 2),
    (2, 2),
];

fn end(b: Block<'_, '_, '_>, blocks: [Label; 3], choice: usize) -> IrResult<()> {
    let n = b.argument();
    let (a, z) = ENDS[choice];
    if a == 3 {
        b.ret(n)
    } else if z == 3 {
        b.br(blocks[a])
    } else {
        b.branch_if_eq(n, 2, blocks[a], blocks[z])
    }
}

fn probe(root: usize, ac: usize, bc: usize, sealed: usize, future: usize) -> IrResult<bool> {
    let mut ir = Plain::declare()?.with_ssa().map_err(|(_, e)| e)?;
    let admitted;
    {
        bind_graph!(g = &mut ir);
        let entry = g.label("entry")?;
        let later = g.label("later")?;
        let a = g.label("source")?;
        let b = g.label("other")?;
        let target = g.label("target")?;
        let labels = [a, b, target];
        let first = g.block(entry)?;
        let n = first.argument();
        first.branch_if_eq(n, 1, labels[root], later)?;
        let mut writer = g.block(a)?;
        let amount = writer.increment(writer.argument())?;
        let saved = writer.retain(amount)?;
        end(writer, labels, ac)?;
        end(g.block(b)?, labels, bc)?;
        for (i, label) in labels.into_iter().enumerate() {
            if sealed & (1 << i) != 0 {
                g.seal(label)?;
            }
        }
        let mut out = g.block(target)?;
        match out.resolve_ssa(saved) {
            Ok(x) => {
                admitted = true;
                out.ret(x.value)?;
            }
            Err(IrError::Builder(BuilderError::OperandUnavailable)) => {
                admitted = false;
                let n = out.argument();
                out.ret(n)?;
            }
            Err(e) => return Err(e),
        }
        let pending = g.block(later)?;
        if let Some(label) = labels.get(future) {
            pending.br(*label)?;
        } else {
            let n = pending.argument();
            pending.ret(n)?;
        }
    }
    ir.verified()?;
    Ok(admitted)
}

fn main() -> IrResult<()> {
    for root in 0..3 {
        for ac in 0..ENDS.len() {
            for bc in 0..ENDS.len() {
                for sealed in 0..8 {
                    let allowed = probe(root, ac, bc, sealed, 3)?;
                    for late in 0..3 {
                        if sealed & (1 << late) == 0 {
                            assert_eq!(probe(root, ac, bc, sealed, late)?, allowed);
                        }
                    }
                    println!("{root} {ac} {bc} {sealed} {}", usize::from(allowed));
                }
            }
        }
    }
    Ok(())
}
