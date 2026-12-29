//! The arguments of some instructions. The instructions themselves are
//! `opcode_table::Op`.

#![allow(dead_code)]
#![allow(non_camel_case_types)]

use crate::impl_u8_enum;

impl_u8_enum! {CompareOp;
    LT = 0,
    LE = 1,
    EQ = 2,
    NE = 3,
    GT = 4,
    GE = 5,
}

impl CompareOp {
    fn show_op(&self) -> &str {
        match self {
            CompareOp::LT => "<",
            CompareOp::LE => "<=",
            CompareOp::EQ => "==",
            CompareOp::NE => "!=",
            CompareOp::GT => ">",
            CompareOp::GE => ">=",
        }
    }
}

// The argument of `BINARY_OP`.
impl_u8_enum! {BinOpCode;
    Add = 0,
    And = 1, // &
    FloorDiv = 2,
    LShift = 3,
    MatrixMultiply = 4,
    Multiply = 5,
    Remainder = 6,
    Or = 7, // |
    Power = 8,
    RShift = 9,
    Subtract = 10,
    TrueDivide = 11,
    Xor = 12,
    InplaceAdd = 13,
    InplaceAnd = 14,
    InplaceFloorDiv = 15,
    InplaceLShift = 16,
    InplaceMatrixMultiply = 17,
    InplaceMultiply = 18,
    InplaceRemainder = 19,
    InplaceOr = 20,
    InplacePower = 21,
    InplaceRShift = 22,
    InplaceSubtract = 23,
    InplaceTrueDivide = 24,
    InplaceXor = 25,
}
