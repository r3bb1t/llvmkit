//! Constant folding of DWARF expressions from IR/DIExpressionOptimizer.cpp.

use super::metadata::{DwarfExpressionOperand, expression_operand_size};
use crate::binary_format::dwarf::operation_encoding_string;

/// Opcodes consulted by the expression rewriters. Other encodings retain
/// their original elements and pass through untouched.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ExpressionOpcode {
    UnsignedConstant,
    SignedConstant,
    AddUnsignedConstant,
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    BitwiseOr,
    BitwiseAnd,
    BitwiseXor,
    ShiftLeft,
    ShiftRight,
    ArithmeticShiftRight,
    Equal,
    NotEqual,
    GreaterThan,
    GreaterOrEqual,
    LessThan,
    LessOrEqual,
    Convert,
    Argument,
    Fragment,
    StackValue,
    SmallLiteral(u64),
    Other(u64),
}

impl ExpressionOpcode {
    pub(super) fn from_encoding(encoding: u64) -> Self {
        let name = u32::try_from(encoding)
            .ok()
            .and_then(operation_encoding_string);
        match name {
            Some("DW_OP_constu") => Self::UnsignedConstant,
            Some("DW_OP_consts") => Self::SignedConstant,
            Some("DW_OP_plus_uconst") => Self::AddUnsignedConstant,
            Some("DW_OP_plus") => Self::Add,
            Some("DW_OP_minus") => Self::Subtract,
            Some("DW_OP_mul") => Self::Multiply,
            Some("DW_OP_div") => Self::Divide,
            Some("DW_OP_mod") => Self::Remainder,
            Some("DW_OP_or") => Self::BitwiseOr,
            Some("DW_OP_and") => Self::BitwiseAnd,
            Some("DW_OP_xor") => Self::BitwiseXor,
            Some("DW_OP_shl") => Self::ShiftLeft,
            Some("DW_OP_shr") => Self::ShiftRight,
            Some("DW_OP_shra") => Self::ArithmeticShiftRight,
            Some("DW_OP_eq") => Self::Equal,
            Some("DW_OP_ne") => Self::NotEqual,
            Some("DW_OP_gt") => Self::GreaterThan,
            Some("DW_OP_ge") => Self::GreaterOrEqual,
            Some("DW_OP_lt") => Self::LessThan,
            Some("DW_OP_le") => Self::LessOrEqual,
            Some("DW_OP_LLVM_convert") => Self::Convert,
            Some("DW_OP_LLVM_arg") => Self::Argument,
            Some("DW_OP_LLVM_fragment") => Self::Fragment,
            Some("DW_OP_stack_value") => Self::StackValue,
            other => other
                .and_then(|name| name.strip_prefix("DW_OP_lit"))
                .and_then(|digits| digits.parse().ok())
                .map_or(Self::Other(encoding), Self::SmallLiteral),
        }
    }

    pub(super) fn operand(self) -> DwarfExpressionOperand {
        use ExpressionOpcode::*;
        let name = match self {
            UnsignedConstant => "DW_OP_constu",
            SignedConstant => "DW_OP_consts",
            AddUnsignedConstant => "DW_OP_plus_uconst",
            Add => "DW_OP_plus",
            Subtract => "DW_OP_minus",
            Multiply => "DW_OP_mul",
            Divide => "DW_OP_div",
            Remainder => "DW_OP_mod",
            BitwiseOr => "DW_OP_or",
            BitwiseAnd => "DW_OP_and",
            BitwiseXor => "DW_OP_xor",
            ShiftLeft => "DW_OP_shl",
            ShiftRight => "DW_OP_shr",
            ArithmeticShiftRight => "DW_OP_shra",
            Equal => "DW_OP_eq",
            NotEqual => "DW_OP_ne",
            GreaterThan => "DW_OP_gt",
            GreaterOrEqual => "DW_OP_ge",
            LessThan => "DW_OP_lt",
            LessOrEqual => "DW_OP_le",
            Convert => "DW_OP_LLVM_convert",
            Argument => "DW_OP_LLVM_arg",
            Fragment => "DW_OP_LLVM_fragment",
            StackValue => "DW_OP_stack_value",
            SmallLiteral(value) => {
                return DwarfExpressionOperand::Operation(format!("DW_OP_lit{value}"));
            }
            Other(encoding) => return DwarfExpressionOperand::Literal(encoding),
        };
        DwarfExpressionOperand::Operation(name.into())
    }
}

struct Operation {
    opcode: ExpressionOpcode,
    elements: Vec<DwarfExpressionOperand>,
}

impl Operation {
    fn add() -> Self {
        Self {
            opcode: ExpressionOpcode::Add,
            elements: vec![ExpressionOpcode::Add.operand()],
        }
    }

    fn unsigned_constant(value: u64) -> Self {
        Self {
            opcode: ExpressionOpcode::UnsignedConstant,
            elements: vec![
                ExpressionOpcode::UnsignedConstant.operand(),
                DwarfExpressionOperand::Literal(value),
            ],
        }
    }

    fn argument(&self) -> Option<u64> {
        self.elements.get(1)?.element()
    }

    fn constant(&self) -> Option<u64> {
        if self.opcode == ExpressionOpcode::UnsignedConstant {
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
        let operation = Operation {
            opcode: ExpressionOpcode::from_encoding(encoding),
            elements: current.to_vec(),
        };
        match operation.opcode {
            ExpressionOpcode::SmallLiteral(value) => {
                operations.push(Operation::unsigned_constant(value));
            }
            ExpressionOpcode::AddUnsignedConstant => {
                operations.push(Operation::unsigned_constant(operation.argument()?));
                operations.push(Operation::add());
            }
            _ => operations.push(operation),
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
                operations[cursor] = Operation::unsigned_constant(value);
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
            Some(0) => output.push(ExpressionOpcode::SmallLiteral(0).operand()),
            Some(value)
                if operations
                    .peek()
                    .is_some_and(|next| next.opcode == ExpressionOpcode::Add) =>
            {
                operations.next();
                output.extend([
                    ExpressionOpcode::AddUnsignedConstant.operand(),
                    DwarfExpressionOperand::Literal(value),
                ]);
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
    use ExpressionOpcode::{Add, Argument, Divide, Multiply, ShiftLeft, ShiftRight, Subtract};
    let second = operations.get(1)?;
    if matches!(
        (second.opcode, first),
        (Add | Subtract | ShiftLeft | ShiftRight, 0) | (Multiply | Divide, 1)
    ) {
        return Some(Rewrite::RemoveNeutral);
    }
    let third = operations.get(2)?;
    if let Some(constant) = second.constant() {
        return Some(fold(first, constant, third.opcode, 1));
    }
    let fourth = operations.get(3)?;
    let operation = second.opcode;
    if let Some(constant) = third.constant()
        && commutes(operation, fourth.opcode)
    {
        return Some(fold(first, constant, operation, 2));
    }
    let fifth = operations.get(4)?;
    let sixth = operations.get(5)?;
    if third.opcode == Argument
        && commutes(operation, fourth.opcode)
        && commutes(fourth.opcode, sixth.opcode)
        && let Some(constant) = fifth.constant()
    {
        return Some(fold(first, constant, operation, 4));
    }
    None
}

fn commutes(first: ExpressionOpcode, second: ExpressionOpcode) -> bool {
    first == second && matches!(first, ExpressionOpcode::Add | ExpressionOpcode::Multiply)
}

fn fold(first: u64, second: u64, operation: ExpressionOpcode, removed: usize) -> Rewrite {
    use ExpressionOpcode::*;
    let value = match operation {
        Add => first.checked_add(second),
        Subtract => first.checked_sub(second),
        ShiftLeft if second <= u64::from(first.leading_zeros()) => u32::try_from(second)
            .ok()
            .and_then(|amount| first.checked_shl(amount)),
        ShiftRight if second <= u64::from(first.trailing_zeros()) => u32::try_from(second)
            .ok()
            .and_then(|amount| first.checked_shr(amount)),
        Multiply => first.checked_mul(second),
        Divide => first.checked_div(second),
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
