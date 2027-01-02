//! Public-API client compiled without access to graph internals.
#![forbid(unsafe_code)]
use transformlab::*;
pub fn simplify(editor: &mut Editor<'_>) {
    while let Some(add) = editor.next_add() {
        let (lhs, rhs) = add.operands();
        if rhs.is_zero() {
            add.replace_with(lhs);
        }
    }
}
pub fn combine(editor: &mut Editor<'_>) -> Result<()> {
    while let Some(add) = editor.next_add() {
        let (lhs, rhs) = add.operands();
        if rhs.is_zero() {
            add.replace_with(lhs)
        } else if lhs.is_zero() {
            add.replace_with(rhs)
        } else {
            add.fold()?;
        }
    }
    Ok(())
}
pub fn analyze(editor: &mut Editor<'_>) -> Result<()> {
    editor.analyze()?;
    while let Some(mut add) = editor.next_add() {
        let (lhs, rhs) = add.operands();
        if rhs.is_zero() && add.depends_on_first()? {
            add.replace_with(lhs)
        }
    }
    Ok(())
}
pub fn sweep(editor: &mut Editor<'_>) {
    editor.simplify_cfg();
    editor.dead_code();
}
pub fn pipeline(editor: &mut Editor<'_>) -> Result<()> {
    combine(editor)?;
    sweep(editor);
    Ok(())
}
pub fn process_worklist(editor: &mut Editor<'_>, queue: &mut Vec<IntId>) -> Result<()> {
    while let Some(id) = queue.pop() {
        let add = editor.revisit_add(id)?;
        let (lhs, rhs) = add.operands();
        if rhs.is_zero() {
            add.replace_with(lhs)
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut m = Module::fixture(Shape::Mixed, 32)?.verify()?;
    m.run(pipeline)?;
    m.run(pipeline)?;
    m.audit()
}

pub fn collect(editor: &Editor<'_>, work: &mut Vec<IntId>) -> Result<()> {
    for inst in editor.instructions() {
        match inst {
            Instruction::Add(add) => {
                let (_, rhs) = add.operands();
                if rhs.is_zero() {
                    work.try_reserve(1).map_err(|_| Error::Storage)?;
                    work.push(add.id());
                }
            }
            Instruction::Call(call) => {
                let _ = (call.callee(), call.argument(), call.annotation());
            }
            Instruction::Phi(phi) => {
                for incoming in phi.incoming() {
                    let _ = (incoming.predecessor, incoming.value);
                }
            }
            _ => (),
        }
    }
    Ok(())
}
pub fn rewrite_identities(m: &mut Module) -> Result<()> {
    let mut work = Vec::new();
    m.run(|editor| {
        collect(editor, &mut work)?;
        process_worklist(editor, &mut work)
    })
}
pub fn helper(add: AddEdit<'_, '_>) {
    let (a, b) = add.operands();
    if b.is_zero() {
        add.replace_with(a)
    }
}
