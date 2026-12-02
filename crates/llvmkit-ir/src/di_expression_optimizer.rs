//! Constant folding of DWARF expressions from IR/DIExpressionOptimizer.cpp.

use super::dwarf::operation_encoding_string;
use super::metadata::{DwarfExpressionOperand, expression_operand_size};

struct Operation {
    name: Option<&'static str>,
    elements: Vec<DwarfExpressionOperand>,
}

impl Operation {
    fn new(name: &'static str) -> Self {
        Self {
            name: Some(name),
            elements: vec![DwarfExpressionOperand::Operation(name.into())],
        }
    }

    fn with_argument(name: &'static str, argument: u64) -> Self {
        let mut operation = Self::new(name);
        operation
            .elements
            .push(DwarfExpressionOperand::Literal(argument));
        operation
    }

    fn argument(&self) -> Option<u64> {
        self.elements.get(1)?.element()
    }

    fn constant(&self) -> Option<u64> {
        if self.name == Some("DW_OP_constu") {
            self.argument()
        } else {
            None
        }
    }
}

/// DIExpression::foldConstantMath. Each cursor entry owns an opcode and its
/// arguments, so no rewrite can consume part of another operation.
pub(super) fn fold_constant_math(
    mut elements: &[DwarfExpressionOperand],
) -> Option<Vec<DwarfExpressionOperand>> {
    let mut operations = Vec::new();
    while let Some(opcode) = elements.first() {
        let encoding = opcode.element()?;
        let length = expression_operand_size(encoding);
        let (current, rest) = elements.split_at_checked(length)?;
        elements = rest;
        let name = u32::try_from(encoding)
            .ok()
            .and_then(operation_encoding_string);
        let operation = Operation {
            name,
            elements: current.to_vec(),
        };
        if let Some(literal) = name
            .and_then(|name| name.strip_prefix("DW_OP_lit"))
            .and_then(|digits| digits.parse::<u64>().ok())
        {
            operations.push(Operation::with_argument("DW_OP_constu", literal));
        } else if name == Some("DW_OP_plus_uconst") {
            operations.push(Operation::with_argument(
                "DW_OP_constu",
                operation.argument()?,
            ));
            operations.push(Operation::new("DW_OP_plus"));
        } else {
            operations.push(operation);
        }
    }

    let mut cursor = 0;
    while let Some(operation) = operations.get(cursor) {
        match operation
            .constant()
            .and_then(|constant| pattern(&operations[cursor..], constant))
        {
            Some(Rewrite::RemoveNeutral) => {
                operations.drain(cursor..cursor + 2);
                cursor = 0;
            }
            Some(Rewrite::Fold { value, removed }) => {
                operations[cursor] = Operation::with_argument("DW_OP_constu", value);
                operations.drain(cursor + removed..cursor + removed + 2);
                cursor = 0;
            }
            Some(Rewrite::Refused) | None => cursor += 1,
        }
    }

    let mut output = Vec::new();
    let mut operations = operations.into_iter().peekable();
    while let Some(operation) = operations.next() {
        match operation.constant() {
            Some(0) => output.extend(Operation::new("DW_OP_lit0").elements),
            Some(value)
                if operations
                    .peek()
                    .is_some_and(|next| next.name == Some("DW_OP_plus")) =>
            {
                operations.next();
                output.extend(Operation::with_argument("DW_OP_plus_uconst", value).elements);
            }
            _ => output.extend(operation.elements),
        }
    }
    Some(output)
}

enum Rewrite {
    RemoveNeutral,
    Fold { value: u64, removed: usize },
    Refused,
}

fn pattern(operations: &[Operation], first: u64) -> Option<Rewrite> {
    let second = operations.get(1)?;
    if matches!(
        (second.name, first),
        (
            Some("DW_OP_plus" | "DW_OP_minus" | "DW_OP_shl" | "DW_OP_shr"),
            0
        ) | (Some("DW_OP_mul" | "DW_OP_div"), 1)
    ) {
        return Some(Rewrite::RemoveNeutral);
    }
    let third = operations.get(2)?;
    if let Some(constant) = second.constant() {
        return Some(fold(first, constant, third.name, 1));
    }
    let fourth = operations.get(3)?;
    let operation = second.name;
    if let Some(constant) = third.constant()
        && commutes(operation, fourth.name)
    {
        return Some(fold(first, constant, operation, 2));
    }
    let fifth = operations.get(4)?;
    let sixth = operations.get(5)?;
    if third.name == Some("DW_OP_LLVM_arg")
        && commutes(operation, fourth.name)
        && commutes(fourth.name, sixth.name)
        && let Some(constant) = fifth.constant()
    {
        return Some(fold(first, constant, operation, 4));
    }
    None
}

fn commutes(first: Option<&str>, second: Option<&str>) -> bool {
    first == second && matches!(first, Some("DW_OP_plus" | "DW_OP_mul"))
}

fn fold(first: u64, second: u64, operation: Option<&str>, removed: usize) -> Rewrite {
    let value = match operation {
        Some("DW_OP_plus") => first.checked_add(second),
        Some("DW_OP_minus") => first.checked_sub(second),
        Some("DW_OP_shl") if second <= u64::from(first.leading_zeros()) => u32::try_from(second)
            .ok()
            .and_then(|amount| first.checked_shl(amount)),
        Some("DW_OP_shr") if second <= u64::from(first.trailing_zeros()) => u32::try_from(second)
            .ok()
            .and_then(|amount| first.checked_shr(amount)),
        Some("DW_OP_mul") => first.checked_mul(second),
        Some("DW_OP_div") => first.checked_div(second),
        _ => None,
    };
    match value {
        Some(value) => Rewrite::Fold { value, removed },
        None => Rewrite::Refused,
    }
}

#[cfg(test)]
mod tests {
    use super::fold_constant_math;
    use crate::metadata::{DwarfExpressionOperand, expression_elements};

    /// Mirrors `llvm/unittests/IR/MetadataTest.cpp::DIExpressionTest.Fold`.
    #[test]
    fn folds_constant_math() {
        let literal = DwarfExpressionOperand::Literal;
        let operation = DwarfExpressionOperand::Operation;
        let plus_uconst = || operation("DW_OP_plus_uconst".into());
        let constu = || operation("DW_OP_constu".into());
        let plus = || operation("DW_OP_plus".into());
        let minus = || operation("DW_OP_minus".into());
        let shl = || operation("DW_OP_shl".into());
        let shr = || operation("DW_OP_shr".into());
        let mul = || operation("DW_OP_mul".into());
        let div = || operation("DW_OP_div".into());
        let llvm_arg = || operation("DW_OP_LLVM_arg".into());
        let lit0 = || operation("DW_OP_lit0".into());
        let cases: &[(&[DwarfExpressionOperand], &[DwarfExpressionOperand])] = &[
            (&[plus_uconst(), literal(0)], &[]),
            (&[constu(), literal(0), plus()], &[]),
            (&[constu(), literal(0), minus()], &[]),
            (&[constu(), literal(0), shl()], &[]),
            (&[constu(), literal(0), shr()], &[]),
            (&[constu(), literal(1), mul()], &[]),
            (&[constu(), literal(1), div()], &[]),
            (
                &[plus_uconst(), literal(2), plus_uconst(), literal(3)],
                &[plus_uconst(), literal(5)],
            ),
            (
                &[constu(), literal(2), plus_uconst(), literal(3)],
                &[constu(), literal(5)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), plus()],
                &[constu(), literal(10)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), minus()],
                &[constu(), literal(6)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), mul()],
                &[constu(), literal(16)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), div()],
                &[constu(), literal(4)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), shl()],
                &[constu(), literal(32)],
            ),
            (
                &[constu(), literal(8), constu(), literal(2), shr()],
                &[constu(), literal(2)],
            ),
            (
                &[plus_uconst(), literal(8), constu(), literal(2), plus()],
                &[plus_uconst(), literal(10)],
            ),
            (
                &[constu(), literal(8), plus(), plus_uconst(), literal(2)],
                &[plus_uconst(), literal(10)],
            ),
            (
                &[constu(), literal(8), plus(), constu(), literal(2), plus()],
                &[plus_uconst(), literal(10)],
            ),
            (
                &[constu(), literal(8), mul(), constu(), literal(2), mul()],
                &[constu(), literal(16), mul()],
            ),
            (
                &[
                    plus_uconst(),
                    literal(8),
                    llvm_arg(),
                    literal(0),
                    plus(),
                    constu(),
                    literal(2),
                    plus(),
                ],
                &[plus_uconst(), literal(10), llvm_arg(), literal(0), plus()],
            ),
            (
                &[
                    constu(),
                    literal(8),
                    plus(),
                    llvm_arg(),
                    literal(0),
                    plus(),
                    plus_uconst(),
                    literal(2),
                ],
                &[plus_uconst(), literal(10), llvm_arg(), literal(0), plus()],
            ),
            (
                &[
                    constu(),
                    literal(8),
                    plus(),
                    llvm_arg(),
                    literal(0),
                    plus(),
                    constu(),
                    literal(2),
                    plus(),
                ],
                &[plus_uconst(), literal(10), llvm_arg(), literal(0), plus()],
            ),
            (
                &[
                    constu(),
                    literal(8),
                    mul(),
                    llvm_arg(),
                    literal(0),
                    mul(),
                    constu(),
                    literal(2),
                    mul(),
                ],
                &[constu(), literal(16), mul(), llvm_arg(), literal(0), mul()],
            ),
            (
                &[plus_uconst(), literal(u64::MAX), plus_uconst(), literal(2)],
                &[plus_uconst(), literal(u64::MAX), plus_uconst(), literal(2)],
            ),
            (
                &[constu(), literal(1), constu(), literal(2), minus()],
                &[constu(), literal(1), constu(), literal(2), minus()],
            ),
            (
                &[constu(), literal(1), constu(), literal(64), shl()],
                &[constu(), literal(1), constu(), literal(64), shl()],
            ),
            (
                &[constu(), literal(1), constu(), literal(64), shr()],
                &[constu(), literal(1), constu(), literal(64), shr()],
            ),
            (
                &[constu(), literal(u64::MAX), constu(), literal(2), mul()],
                &[constu(), literal(u64::MAX), constu(), literal(2), mul()],
            ),
            (
                &[constu(), literal(2), constu(), literal(0), div()],
                &[constu(), literal(2), lit0(), div()],
            ),
        ];
        for &(input, expected) in cases {
            let folded = fold_constant_math(input).expect("well-formed expression");
            assert_eq!(
                expression_elements(&folded),
                expression_elements(expected),
                "{input:?}"
            );
        }
    }
}
