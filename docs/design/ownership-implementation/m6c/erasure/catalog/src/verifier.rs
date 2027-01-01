//! Independent check reads the stored facts. Do not call admission or classify().
use crate::instruction::{Opcode, Row};
use crate::ir_builder::{Builder, Entry};
use crate::operator::{Family, Projection, Property, Type};

fn compatible(actual: Property, legal: Property) -> bool {
    actual == Property::None || actual == legal
}

fn independent(row: &Row, left: Type, right: Type) -> bool {
    use Opcode::*;
    use Type::*;
    let int = matches!(left, I1 | I32 | I64);
    let float = matches!(left, F32 | F64);
    if left != right {
        return false;
    }
    let same = left == row.ty;
    match row.op {
        Add | Sub | Mul | Shl => int && same && compatible(row.flags, Property::Wrap),
        UDiv | SDiv | LShr | AShr => int && same && compatible(row.flags, Property::Exact),
        And | Xor | URem | SRem => int && same && row.flags == Property::None,
        Or => int && same && compatible(row.flags, Property::Disjoint),
        FAdd | FSub | FMul | FDiv | FRem => float && same && compatible(row.flags, Property::Fast),
        ICmp => int && row.ty == I1 && compatible(row.flags, Property::Sign),
        FCmp => float && row.ty == I1 && compatible(row.flags, Property::Fast),
    }
}

fn shared(row: &Row, left: Type, right: Type) -> bool {
    let rule = row.op.contract();
    let family = match left {
        Type::I32 | Type::I64 | Type::I1 => Family::Integer,
        Type::F32 | Type::F64 => Family::Float,
    };
    let ty = match rule.result {
        Projection::Same => left,
        Projection::Predicate => Type::I1,
    };
    left == right && family == rule.family && ty == row.ty && compatible(row.flags, rule.property)
}

impl Builder<'_> {
    fn check(&self, independent_check: bool) -> bool {
        let mut reverse = self.uses.iter();
        for (index, entry) in self.entries.iter().enumerate() {
            let Entry::Instruction(row) = entry else {
                continue;
            };
            let [x, y] = row.args;
            let Some(left) = self.entries.get(x) else {
                return false;
            };
            let Some(right) = self.entries.get(y) else {
                return false;
            };
            if x >= index || y >= index {
                return false;
            }
            if independent_check {
                if !independent(row, left.ty(), right.ty()) {
                    return false;
                }
                if reverse.next() != Some(&(x, index, 0)) || reverse.next() != Some(&(y, index, 1))
                {
                    return false;
                }
            } else {
                if !shared(row, left.ty(), right.ty()) {
                    return false;
                }
                for (ordinal, def) in row.operands() {
                    if reverse.next() != Some(&(def, index, ordinal)) {
                        return false;
                    }
                }
            }
        }
        reverse.next().is_none()
    }
    pub fn independent_check(&self) -> bool {
        self.check(true)
    }
    pub fn shared_check(&self) -> bool {
        self.check(false)
    }
}
