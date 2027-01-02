//! Second downstream interface. Binary roles are issued together and are not user indices.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryKind {
    Add,
    Sub,
}
pub struct BinaryEdit<'s, 'g> {
    ed: &'s mut Editor<'g>,
    k: K,
    kind: BinaryKind,
    step: Brand<'s>,
}
impl<'g> Editor<'g> {
    pub fn next_binary<'s>(&'s mut self) -> Option<BinaryEdit<'s, 'g>> {
        while let Some(k) = self.next() {
            let kind = match self.pool.at(k).op {
                Add => BinaryKind::Add,
                Sub => BinaryKind::Sub,
                _ => continue,
            };
            return Some(BinaryEdit {
                ed: self,
                k,
                kind,
                step: PhantomData,
            });
        }
        None
    }
}
impl<'s, 'g> BinaryEdit<'s, 'g> {
    pub fn kind(&self) -> BinaryKind {
        self.kind
    }
    pub fn operands(&self) -> (Operand<'s, 'g>, Operand<'s, 'g>) {
        self.ed.pair(self.k, self.step)
    }
    pub fn replace_with(self, operand: Operand<'s, 'g>) {
        self.ed.replace(self.k, operand.key)
    }
    // Same physical instruction and opcode, same type and earlier definitions.
    // Preparation and both ordered occurrence writes are one primitive.
    pub fn set_operands(self, lhs: Operand<'s, 'g>, rhs: Operand<'s, 'g>) {
        let e = self.ed;
        let k = self.k;
        let [a, b] = e.pool.at(k).input;
        if a.def == lhs.key && b.def == rhs.key {
            return;
        }
        *e.pending = true;
        if let Some(q) = &e.body.facts
            && q.valid
        {
            let new = q.mask(e.body, e.pool, lhs.key) | q.mask(e.body, e.pool, rhs.key);
            if cfg!(invalidate) || new != q.mask(e.body, e.pool, k) {
                e.invalidate()
            }
        }
        if a.def != lhs.key {
            e.pool.detach(k * 2);
            e.pool.attach(k * 2, lhs.key)
        }
        if b.def != rhs.key {
            e.pool.detach(k * 2 + 1);
            e.pool.attach(k * 2 + 1, rhs.key)
        }
        *e.pending = false
    }
}
