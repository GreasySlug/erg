//! Version-specific opcode set for codegen.
//!
//! Selects the correct opcode constants for the target Python version so that
//! `codegen.rs` can use a single `OpcodeSetVersion` instead of branching on
//! `py_version.minor` everywhere. Add new CPython versions by:
//! 1. Adding `opcodeNNN.rs` (e.g. `opcode312.rs`) with that version's opcodes.
//! 2. Adding a variant here and in `from_python_version`.
//! 3. Implementing the dispatch in each method below.
//! 4. Adding a row to [`Features`]: what the version changed in the meaning of
//!    the instructions. The code generator asks for these by name and never
//!    for a version.

use crate::opcode311::Opcode311;
use crate::opcode312::Opcode312;
use crate::opcode313::Opcode313;
use crate::opcode314::Opcode314;
use crate::opcode315::Opcode315;
use crate::python_util::PythonVersion;

/// What an exhausted `FOR_ITER` leaves to be done after the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoopExit {
    /// 3.11: nothing. `FOR_ITER` pops the iterator and jumps past the loop.
    ForIter,
    /// 3.12: `END_FOR`, which pops the value and the iterator.
    EndFor,
    /// 3.13: `END_FOR` pops the value only, and a `POP_TOP` pops the iterator (gh-121399).
    EndForPopTop,
    /// 3.14+: `END_FOR` pops the value only, and `POP_ITER` pops the iterator.
    EndForPopIter,
}

impl LoopExit {
    /// Whether an `END_FOR` follows the loop, which the exhausted `FOR_ITER` jumps past.
    pub const fn has_end_for(self) -> bool {
        !matches!(self, Self::ForIter)
    }

    /// Whether the exhausted `FOR_ITER` has popped the iterator by the time it lands.
    pub const fn for_iter_pops_iterator(self) -> bool {
        matches!(self, Self::ForIter | Self::EndFor)
    }
}

/// What differs between the versions in the meaning of the instructions, as
/// opposed to their numbers and cache sizes: which instructions exist, what
/// they expect on the stack and how their arguments are encoded.
///
/// Each version is written as the previous one with its changes
/// ([`Self::V312`] is [`Self::V311`] with ...), so a new version is one more
/// constant that lists what changed. A change that no field describes yet
/// gets a new field, named after what changed and not after the version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Features {
    /// `PRECALL` goes before `CALL`.
    pub precall: bool,
    /// `LOAD_METHOD` is an instruction of its own. Without it `LOAD_ATTR` takes
    /// `namei << 1 | is_method`, and pushes two values for a method.
    pub load_method: bool,
    /// `JUMP_IF_TRUE_OR_POP` / `JUMP_IF_FALSE_OR_POP` exist. Without them:
    /// `COPY 1`, a conditional jump and `POP_TOP`.
    pub jump_if_or_pop: bool,
    /// The conditional jumps have backward forms (`POP_JUMP_BACKWARD_IF_TRUE`).
    /// Without them: a forward conditional jump over a `JUMP_BACKWARD`.
    pub pop_jump_backward: bool,
    /// `CALL_INTRINSIC_1` stands for `PRINT_EXPR`, `IMPORT_STAR`,
    /// `UNARY_POSITIVE` and `LIST_TO_TUPLE`, which are gone.
    pub call_intrinsic: bool,
    /// What follows a `for` loop.
    pub loop_exit: LoopExit,
    /// `COMPARE_OP`'s argument is `cmp << n | mask`; 0 for the bare `cmp`.
    pub compare_op_shift: u8,
    /// The `NULL` of a call goes after the callable (`[callable, NULL, args...]`),
    /// not before it.
    pub null_after_callable: bool,
    /// Keyword names are pushed as a tuple for `CALL_KW`; otherwise `KW_NAMES`
    /// names a constant before `CALL`.
    pub call_kw: bool,
    /// `MAKE_FUNCTION` takes no flags; `SET_FUNCTION_ATTRIBUTE` attaches each
    /// attribute after it.
    pub set_function_attribute: bool,
    /// `BUILD_CONST_KEY_MAP` exists. Without it: keys and values interleaved
    /// for `BUILD_MAP`.
    pub build_const_key_map: bool,
    /// `BINARY_SUBSCR` exists. Without it: `BINARY_OP` with `NB_SUBSCR`.
    pub binary_subscr: bool,
    /// `LOAD_ASSERTION_ERROR` exists. Without it: `LOAD_COMMON_CONSTANT 0`.
    pub load_assertion_error: bool,
    /// `BEFORE_WITH` exists, and leaves a bound `__exit__`. Without it:
    /// `LOAD_SPECIAL` twice, which leaves `__exit__` and its receiver.
    pub before_with: bool,
    /// `CALL_FUNCTION_EX`'s argument says whether a keyword dict is on the
    /// stack. Without it the slot is always there, `NULL` if there is none.
    pub call_function_ex_flag: bool,
    /// `GET_ITER` pushes an index with the iterator, and `POP_ITER` pops both.
    pub iter_index: bool,
    /// `IMPORT_NAME`'s argument is `namei << n` (flags of `lazy import` below).
    pub import_name_shift: u8,
}

impl Features {
    pub const V311: Self = Self {
        precall: true,
        load_method: true,
        jump_if_or_pop: true,
        pop_jump_backward: true,
        call_intrinsic: false,
        loop_exit: LoopExit::ForIter,
        compare_op_shift: 0,
        null_after_callable: false,
        call_kw: false,
        set_function_attribute: false,
        build_const_key_map: true,
        binary_subscr: true,
        load_assertion_error: true,
        before_with: true,
        call_function_ex_flag: true,
        iter_index: false,
        import_name_shift: 0,
    };
    pub const V312: Self = Self {
        precall: false,
        load_method: false,
        jump_if_or_pop: false,
        pop_jump_backward: false,
        call_intrinsic: true,
        loop_exit: LoopExit::EndFor,
        compare_op_shift: 4,
        ..Self::V311
    };
    pub const V313: Self = Self {
        loop_exit: LoopExit::EndForPopTop,
        // the operator moved to make room for the flag of the conversion to bool (gh-100923)
        compare_op_shift: 5,
        null_after_callable: true,
        call_kw: true,
        set_function_attribute: true,
        ..Self::V312
    };
    pub const V314: Self = Self {
        loop_exit: LoopExit::EndForPopIter,
        build_const_key_map: false,
        binary_subscr: false,
        load_assertion_error: false,
        before_with: false,
        call_function_ex_flag: false,
        ..Self::V313
    };
    pub const V315: Self = Self {
        iter_index: true,
        import_name_shift: 2,
        ..Self::V314
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum OpcodeSetVersion {
    #[default]
    V311,
    V312,
    V313,
    V314,
    V315,
}

impl OpcodeSetVersion {
    pub fn from_python_version(v: PythonVersion) -> Self {
        match v.minor {
            Some(12) => Self::V312,
            Some(13) => Self::V313,
            Some(14) => Self::V314,
            // a version newer than the newest one known is `PythonVersion::is_supported`'s
            // to refuse; this is the closest guess
            Some(m) if m >= 15 => Self::V315,
            _ => Self::V311,
        }
    }

    pub fn minor(&self) -> Option<u8> {
        match self {
            Self::V311 => Some(11),
            Self::V312 => Some(12),
            Self::V313 => Some(13),
            Self::V314 => Some(14),
            Self::V315 => Some(15),
        }
    }

    /// What this version changed in the meaning of the instructions.
    pub const fn features(&self) -> &'static Features {
        match self {
            Self::V311 => &Features::V311,
            Self::V312 => &Features::V312,
            Self::V313 => &Features::V313,
            Self::V314 => &Features::V314,
            Self::V315 => &Features::V315,
        }
    }

    // The comparisons of versions below are for the tables of this file only
    // (opcode numbers, cache sizes). What the code generator branches on is a
    // field of `Features`.

    fn is_3_12_plus(&self) -> bool {
        self.minor().map(|m| m >= 12).unwrap_or(false)
    }

    fn is_3_13_plus(&self) -> bool {
        self.minor().map(|m| m >= 13).unwrap_or(false)
    }

    fn is_3_14_plus(&self) -> bool {
        self.minor().map(|m| m >= 14).unwrap_or(false)
    }

    fn is_3_15_plus(&self) -> bool {
        self.minor().map(|m| m >= 15).unwrap_or(false)
    }

    /// CALL.
    pub fn call(&self) -> u8 {
        match self {
            Self::V311 | Self::V312 => Opcode311::CALL as u8,
            Self::V313 => Opcode313::CALL as u8,
            Self::V314 => Opcode314::CALL as u8,
            Self::V315 => Opcode315::CALL as u8,
        }
    }

    /// PRECALL (3.11 only); None for 3.12+.
    pub fn precall(&self) -> Option<u8> {
        if self.features().precall {
            Some(Opcode311::PRECALL as u8)
        } else {
            None
        }
    }

    /// COPY; `COPY 1` is what DUP_TOP was.
    pub fn copy(&self) -> u8 {
        match self {
            Self::V311 | Self::V312 => Opcode311::COPY as u8,
            Self::V313 => Opcode313::COPY as u8,
            Self::V314 => Opcode314::COPY as u8,
            Self::V315 => Opcode315::COPY as u8,
        }
    }

    /// SWAP; `SWAP 2` is what ROT_TWO was.
    pub fn swap(&self) -> u8 {
        match self {
            Self::V311 | Self::V312 => Opcode311::SWAP as u8,
            Self::V313 => Opcode313::SWAP as u8,
            Self::V314 => Opcode314::SWAP as u8,
            Self::V315 => Opcode315::SWAP as u8,
        }
    }

    pub fn load_deref(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::LOAD_DEREF as u8,
            Self::V312 => Opcode312::LOAD_DEREF as u8,
            Self::V313 => Opcode313::LOAD_DEREF as u8,
            Self::V314 => Opcode314::LOAD_DEREF as u8,
            Self::V315 => Opcode315::LOAD_DEREF as u8,
        }
    }

    pub fn store_deref(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::STORE_DEREF as u8,
            Self::V312 => Opcode312::STORE_DEREF as u8,
            Self::V313 => Opcode313::STORE_DEREF as u8,
            Self::V314 => Opcode314::STORE_DEREF as u8,
            Self::V315 => Opcode315::STORE_DEREF as u8,
        }
    }

    pub fn load_closure(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::LOAD_CLOSURE as u8,
            Self::V312 => Opcode312::LOAD_CLOSURE as u8,
            // 3.13+: LOAD_CLOSURE is a pseudo-op; maps to LOAD_FAST in bytecode
            Self::V313 => Opcode313::LOAD_FAST as u8,
            // 3.14: LOAD_CLOSURE is a pseudo-op; maps to LOAD_FAST in bytecode
            Self::V314 => Opcode314::LOAD_FAST as u8,
            Self::V315 => Opcode315::LOAD_FAST as u8,
        }
    }

    pub fn resume(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::RESUME as u8,
            Self::V312 => Opcode312::RESUME as u8,
            Self::V313 => Opcode313::RESUME as u8,
            Self::V314 => Opcode314::RESUME as u8,
            Self::V315 => Opcode315::RESUME as u8,
        }
    }

    pub fn copy_free_vars(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::COPY_FREE_VARS as u8,
            Self::V312 => Opcode312::COPY_FREE_VARS as u8,
            Self::V313 => Opcode313::COPY_FREE_VARS as u8,
            Self::V314 => Opcode314::COPY_FREE_VARS as u8,
            Self::V315 => Opcode315::COPY_FREE_VARS as u8,
        }
    }

    /// MAKE_CELL.
    pub fn make_cell(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::MAKE_CELL as u8,
            Self::V312 => Opcode312::MAKE_CELL as u8,
            Self::V313 => Opcode313::MAKE_CELL as u8,
            Self::V314 => Opcode314::MAKE_CELL as u8,
            Self::V315 => Opcode315::MAKE_CELL as u8,
        }
    }

    /// Whether `byte` is one of this version's jump opcodes.
    ///
    /// A sanity check for the places that patch a jump argument after the fact:
    /// `CommonOpcode::is_jump_op` reads the numbering used up to 3.12, which 3.13
    /// renumbered out from under it.
    pub fn is_jump_op(&self, byte: u8) -> bool {
        [
            self.jump_forward(),
            self.jump_backward(),
            self.pop_jump_if_false(),
            self.pop_jump_if_true(),
            self.pop_jump_forward_if_false(),
            self.jump_if_true_or_pop(),
            self.jump_if_false_or_pop(),
        ]
        .contains(&byte)
    }

    pub fn jump_forward(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::JUMP_FORWARD as u8,
            Self::V312 => Opcode312::JUMP_FORWARD as u8,
            Self::V313 => Opcode313::JUMP_FORWARD as u8,
            Self::V314 => Opcode314::JUMP_FORWARD as u8,
            Self::V315 => Opcode315::JUMP_FORWARD as u8,
        }
    }

    pub fn jump_backward(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::JUMP_BACKWARD as u8,
            Self::V312 => Opcode312::JUMP_BACKWARD as u8,
            Self::V313 => Opcode313::JUMP_BACKWARD as u8,
            Self::V314 => Opcode314::JUMP_BACKWARD as u8,
            Self::V315 => Opcode315::JUMP_BACKWARD as u8,
        }
    }

    pub fn pop_jump_forward_if_false(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::POP_JUMP_FORWARD_IF_FALSE as u8,
            Self::V312 => Opcode312::POP_JUMP_IF_FALSE as u8,
            // 3.13+: only POP_JUMP_IF_FALSE exists (forward-only, like 3.12)
            Self::V313 => Opcode313::POP_JUMP_IF_FALSE as u8,
            // 3.14: only POP_JUMP_IF_FALSE exists (forward-only, like 3.12/3.13)
            Self::V314 => Opcode314::POP_JUMP_IF_FALSE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_FALSE as u8,
        }
    }

    pub fn pop_jump_forward_if_true(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::POP_JUMP_FORWARD_IF_TRUE as u8,
            Self::V312 => Opcode312::POP_JUMP_IF_TRUE as u8,
            // 3.13+: only POP_JUMP_IF_TRUE exists (forward-only, like 3.12)
            Self::V313 => Opcode313::POP_JUMP_IF_TRUE as u8,
            // 3.14: only POP_JUMP_IF_TRUE exists (forward-only, like 3.12/3.13)
            Self::V314 => Opcode314::POP_JUMP_IF_TRUE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_TRUE as u8,
        }
    }

    pub fn pop_jump_backward_if_false(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::POP_JUMP_BACKWARD_IF_FALSE as u8,
            Self::V312 => Opcode312::POP_JUMP_IF_FALSE as u8,
            // 3.13+: no backward conditional jumps; use forward + JUMP_BACKWARD
            Self::V313 => Opcode313::POP_JUMP_IF_FALSE as u8,
            // 3.14: no backward conditional jumps; use POP_JUMP_IF_FALSE
            Self::V314 => Opcode314::POP_JUMP_IF_FALSE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_FALSE as u8,
        }
    }

    pub fn pop_jump_backward_if_true(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::POP_JUMP_BACKWARD_IF_TRUE as u8,
            Self::V312 => Opcode312::POP_JUMP_IF_TRUE as u8,
            // 3.13+: no backward conditional jumps; use forward + JUMP_BACKWARD
            Self::V313 => Opcode313::POP_JUMP_IF_TRUE as u8,
            // 3.14: no backward conditional jumps; use POP_JUMP_IF_TRUE
            Self::V314 => Opcode314::POP_JUMP_IF_TRUE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_TRUE as u8,
        }
    }

    pub fn push_null(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::PUSH_NULL as u8,
            Self::V312 => Opcode312::PUSH_NULL as u8,
            Self::V313 => Opcode313::PUSH_NULL as u8,
            Self::V314 => Opcode314::PUSH_NULL as u8,
            Self::V315 => Opcode315::PUSH_NULL as u8,
        }
    }

    pub fn kw_names(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::KW_NAMES as u8,
            Self::V312 => Opcode312::KW_NAMES as u8,
            // 3.13 removed KW_NAMES; use CALL_KW instead
            Self::V313 => 0,
            // 3.14: KW_NAMES removed; use CALL_KW instead
            Self::V314 => 0,
            Self::V315 => 0,
        }
    }

    /// CALL_KW (3.13+). Replaces KW_NAMES + CALL pattern.
    pub fn call_kw(&self) -> u8 {
        match self {
            Self::V313 => Opcode313::CALL_KW as u8,
            Self::V314 => Opcode314::CALL_KW as u8,
            Self::V315 => Opcode315::CALL_KW as u8,
            _ => 0,
        }
    }

    pub fn before_with(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::BEFORE_WITH as u8,
            Self::V312 => Opcode312::BEFORE_WITH as u8,
            Self::V313 => Opcode313::BEFORE_WITH as u8,
            // 3.14: BEFORE_WITH removed; use LOAD_SPECIAL pattern
            Self::V314 => 0,
            Self::V315 => 0,
        }
    }

    /// `LOAD_SPECIAL` (3.14+), which replaced `BEFORE_WITH`: it looks a dunder up
    /// on the type and pushes it with its receiver, the way `LOAD_ATTR` does for
    /// a method. Oparg 0 is `__enter__`, 1 is `__exit__`.
    pub fn load_special(&self) -> u8 {
        match self {
            Self::V314 => Opcode314::LOAD_SPECIAL as u8,
            Self::V315 => Opcode315::LOAD_SPECIAL as u8,
            _ => 0,
        }
    }

    pub fn dict_merge(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::DICT_MERGE as u8,
            Self::V312 => Opcode312::DICT_MERGE as u8,
            Self::V313 => Opcode313::DICT_MERGE as u8,
            Self::V314 => Opcode314::DICT_MERGE as u8,
            Self::V315 => Opcode315::DICT_MERGE as u8,
        }
    }

    pub fn binary_subscr(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::BINARY_SUBSCR as u8,
            Self::V312 => Opcode312::BINARY_SUBSCR as u8,
            Self::V313 => Opcode313::BINARY_SUBSCR as u8,
            // 3.14: BINARY_SUBSCR removed; use BINARY_OP with NB_SUBSCR=26
            Self::V314 => 0,
            Self::V315 => 0,
        }
    }

    /// PRINT_EXPR (3.11 and below); 3.12+ uses CALL_INTRINSIC_1(PrintExpr=1).
    pub fn print_expr(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::PRINT_EXPR as u8,
            Self::V312 | Self::V313 | Self::V314 | Self::V315 => 0, // removed in 3.12; use call_intrinsic_1()
        }
    }

    pub fn compare_op(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::COMPARE_OP as u8,
            Self::V312 => Opcode312::COMPARE_OP as u8,
            Self::V313 => Opcode313::COMPARE_OP as u8,
            Self::V314 => Opcode314::COMPARE_OP as u8,
            Self::V315 => Opcode315::COMPARE_OP as u8,
        }
    }

    /// JUMP_IF_TRUE_OR_POP (3.11 and below).
    /// 3.12+ removed this; use COPY(1) + POP_JUMP_IF_TRUE + POP_TOP instead.
    pub fn jump_if_true_or_pop(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::JUMP_IF_TRUE_OR_POP as u8,
            Self::V312 | Self::V313 | Self::V314 | Self::V315 => 0, // removed in 3.12
        }
    }

    /// JUMP_IF_FALSE_OR_POP (3.11 and below).
    /// 3.12+ removed this; use COPY(1) + POP_JUMP_IF_FALSE + POP_TOP instead.
    pub fn jump_if_false_or_pop(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::JUMP_IF_FALSE_OR_POP as u8,
            Self::V312 | Self::V313 | Self::V314 | Self::V315 => 0, // removed in 3.12
        }
    }

    /// BINARY_OP.
    pub fn binary_op(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::BINARY_OP as u8,
            Self::V312 => Opcode312::BINARY_OP as u8,
            Self::V313 => Opcode313::BINARY_OP as u8,
            Self::V314 => Opcode314::BINARY_OP as u8,
            Self::V315 => Opcode315::BINARY_OP as u8,
        }
    }

    /// IS_OP.
    pub fn is_op(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::IS_OP as u8,
            Self::V312 => Opcode312::IS_OP as u8,
            Self::V313 => Opcode313::IS_OP as u8,
            Self::V314 => Opcode314::IS_OP as u8,
            Self::V315 => Opcode315::IS_OP as u8,
        }
    }

    /// LOAD_ASSERTION_ERROR (3.13 and below); 3.14+ uses LOAD_COMMON_CONSTANT.
    pub fn load_assertion_error(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::LOAD_ASSERTION_ERROR as u8,
            Self::V312 => Opcode312::LOAD_ASSERTION_ERROR as u8,
            Self::V313 => Opcode313::LOAD_ASSERTION_ERROR as u8,
            // 3.14: LOAD_ASSERTION_ERROR removed; use LOAD_COMMON_CONSTANT
            Self::V314 => 0,
            Self::V315 => 0,
        }
    }

    /// RERAISE — all versions have this.
    pub fn reraise(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::RERAISE as u8,
            Self::V312 => Opcode312::RERAISE as u8,
            Self::V313 => Opcode313::RERAISE as u8,
            Self::V314 => Opcode314::RERAISE as u8,
            Self::V315 => Opcode315::RERAISE as u8,
        }
    }

    /// WITH_EXCEPT_START.
    pub fn with_except_start(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::WITH_EXCEPT_START as u8,
            Self::V312 => Opcode312::WITH_EXCEPT_START as u8,
            Self::V313 => Opcode313::WITH_EXCEPT_START as u8,
            Self::V314 => Opcode314::WITH_EXCEPT_START as u8,
            Self::V315 => Opcode315::WITH_EXCEPT_START as u8,
        }
    }

    /// POP_EXCEPT — all versions have this.
    pub fn pop_except(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::POP_EXCEPT as u8,
            Self::V312 => Opcode312::POP_EXCEPT as u8,
            Self::V313 => Opcode313::POP_EXCEPT as u8,
            Self::V314 => Opcode314::POP_EXCEPT as u8,
            Self::V315 => Opcode315::POP_EXCEPT as u8,
        }
    }

    /// PUSH_EXC_INFO (3.11+).
    pub fn push_exc_info(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::PUSH_EXC_INFO as u8,
            Self::V312 => Opcode312::PUSH_EXC_INFO as u8,
            Self::V313 => Opcode313::PUSH_EXC_INFO as u8,
            Self::V314 => Opcode314::PUSH_EXC_INFO as u8,
            Self::V315 => Opcode315::PUSH_EXC_INFO as u8,
        }
    }

    /// POP_JUMP_IF_FALSE — all versions have this (same opcode number as POP_JUMP_FORWARD_IF_FALSE in 3.11).
    pub fn pop_jump_if_false(&self) -> u8 {
        self.pop_jump_forward_if_false()
    }

    /// POP_JUMP_IF_TRUE — all versions have this (same opcode number as POP_JUMP_FORWARD_IF_TRUE in 3.11).
    pub fn pop_jump_if_true(&self) -> u8 {
        self.pop_jump_forward_if_true()
    }

    /// LIST_EXTEND.
    pub fn list_extend(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::LIST_EXTEND as u8,
            Self::V312 => Opcode312::LIST_EXTEND as u8,
            Self::V313 => Opcode313::LIST_EXTEND as u8,
            Self::V314 => Opcode314::LIST_EXTEND as u8,
            Self::V315 => Opcode315::LIST_EXTEND as u8,
        }
    }

    /// LIST_TO_TUPLE (3.11). 3.12+ uses CALL_INTRINSIC_1(ListToTuple=6).
    pub fn list_to_tuple(&self) -> u8 {
        match self {
            Self::V311 => Opcode311::LIST_TO_TUPLE as u8,
            Self::V312 | Self::V313 | Self::V314 | Self::V315 => 0, // removed in 3.12; use call_intrinsic_1()
        }
    }

    /// CALL_INTRINSIC_1 (3.12+). Replaces PRINT_EXPR, IMPORT_STAR, LIST_TO_TUPLE, etc.
    pub fn call_intrinsic_1(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::CALL_INTRINSIC_1 as u8,
            Self::V313 => Opcode313::CALL_INTRINSIC_1 as u8,
            Self::V314 => Opcode314::CALL_INTRINSIC_1 as u8,
            Self::V315 => Opcode315::CALL_INTRINSIC_1 as u8,
            _ => 0,
        }
    }

    /// CALL_INTRINSIC_2 (3.12+).
    pub fn call_intrinsic_2(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::CALL_INTRINSIC_2 as u8,
            Self::V313 => Opcode313::CALL_INTRINSIC_2 as u8,
            Self::V314 => Opcode314::CALL_INTRINSIC_2 as u8,
            Self::V315 => Opcode315::CALL_INTRINSIC_2 as u8,
            _ => 0,
        }
    }

    /// RETURN_CONST (3.12+). Combines LOAD_CONST + RETURN_VALUE.
    pub fn return_const(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::RETURN_CONST as u8,
            Self::V313 => Opcode313::RETURN_CONST as u8,
            // 3.14: RETURN_CONST removed
            Self::V314 => 0,
            Self::V315 => 0,
            _ => 0,
        }
    }

    /// END_FOR (3.12+). Used after FOR_ITER loops.
    pub fn end_for(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::END_FOR as u8,
            Self::V313 => Opcode313::END_FOR as u8,
            Self::V314 => Opcode314::END_FOR as u8,
            Self::V315 => Opcode315::END_FOR as u8,
            _ => 0,
        }
    }

    /// TO_BOOL (3.13+). Converts TOS to bool before conditional jumps.
    /// Has 3 CACHE entries.
    pub fn to_bool(&self) -> u8 {
        match self {
            Self::V313 => Opcode313::TO_BOOL as u8,
            Self::V314 => Opcode314::TO_BOOL as u8,
            Self::V315 => Opcode315::TO_BOOL as u8,
            _ => 0,
        }
    }

    /// POP_ITER (3.14+). Pops iterator after END_FOR.
    pub fn pop_iter(&self) -> u8 {
        match self {
            Self::V314 => Opcode314::POP_ITER as u8,
            Self::V315 => Opcode315::POP_ITER as u8,
            _ => 0,
        }
    }

    /// SET_FUNCTION_ATTRIBUTE (3.13+). Replaces MAKE_FUNCTION flags.
    /// Arg: 1=defaults, 2=kwdefaults, 4=annotations, 8=closure.
    pub fn set_function_attribute(&self) -> u8 {
        match self {
            Self::V313 => Opcode313::SET_FUNCTION_ATTRIBUTE as u8,
            Self::V314 => Opcode314::SET_FUNCTION_ATTRIBUTE as u8,
            Self::V315 => Opcode315::SET_FUNCTION_ATTRIBUTE as u8,
            _ => 0,
        }
    }

    /// LOAD_COMMON_CONSTANT (3.14+). Replaces LOAD_ASSERTION_ERROR.
    /// Arg: 0=AssertionError, 1=NotImplementedError.
    pub fn load_common_constant(&self) -> u8 {
        match self {
            Self::V314 => Opcode314::LOAD_COMMON_CONSTANT as u8,
            Self::V315 => Opcode315::LOAD_COMMON_CONSTANT as u8,
            _ => 0,
        }
    }

    /// POP_JUMP_IF_NOT_NONE (3.12+).
    pub fn pop_jump_if_not_none(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::POP_JUMP_IF_NOT_NONE as u8,
            Self::V313 => Opcode313::POP_JUMP_IF_NOT_NONE as u8,
            Self::V314 => Opcode314::POP_JUMP_IF_NOT_NONE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_NOT_NONE as u8,
            _ => 0,
        }
    }

    /// POP_JUMP_IF_NONE (3.12+).
    pub fn pop_jump_if_none(&self) -> u8 {
        match self {
            Self::V312 => Opcode312::POP_JUMP_IF_NONE as u8,
            Self::V313 => Opcode313::POP_JUMP_IF_NONE as u8,
            Self::V314 => Opcode314::POP_JUMP_IF_NONE as u8,
            Self::V315 => Opcode315::POP_JUMP_IF_NONE as u8,
            _ => 0,
        }
    }

    /// Encode COMPARE_OP argument for the target Python version.
    /// 3.11 and below: raw cmp value (0=LT, 1=LE, 2=EQ, 3=NE, 4=GT, 5=GE).
    /// 3.12: (cmp << 4) | compare_mask, where compare_mask encodes the fast-path.
    /// 3.13+: (cmp << 5) | compare_mask (operator selected via `oparg >> 5`, gh-100923).
    pub fn encode_compare_arg(&self, cmp: usize) -> usize {
        // CPython compare_masks: NOT_EQUALS=1, LESS_THAN=2, GREATER_THAN=4, EQUALS=8
        let mask = match cmp {
            0 => 2,         // LT: LESS_THAN
            1 => 2 | 8,     // LE: LESS_THAN | EQUALS
            2 => 8,         // EQ: EQUALS
            3 => 1 | 2 | 4, // NE: NOT_EQUALS | LESS_THAN | GREATER_THAN
            4 => 4,         // GT: GREATER_THAN
            5 => 4 | 8,     // GE: GREATER_THAN | EQUALS
            _ => 0,
        };
        match self.features().compare_op_shift {
            0 => cmp,
            shift => (cmp << shift) | mask,
        }
    }

    // ── inline cache sizes (number of 2-byte CACHE entries after an instruction) ──

    /// LOAD_GLOBAL cache entries: 3.11=5, 3.12+=4.
    pub fn cache_entries_load_global(&self) -> usize {
        if self.is_3_12_plus() { 4 } else { 5 }
    }

    /// LOAD_ATTR cache entries: 3.11=4, 3.12+=9.
    pub fn cache_entries_load_attr(&self) -> usize {
        if self.is_3_12_plus() { 9 } else { 4 }
    }

    /// COMPARE_OP cache entries: 3.11=2, 3.12+=1.
    pub fn cache_entries_compare_op(&self) -> usize {
        if self.is_3_12_plus() { 1 } else { 2 }
    }

    /// CALL cache entries: 3.11=4, 3.12+=3.
    pub fn cache_entries_call(&self) -> usize {
        if self.is_3_12_plus() { 3 } else { 4 }
    }

    /// BINARY_SUBSCR cache entries: 3.11=4, 3.12-3.13=1, 3.14+=0 (removed).
    pub fn cache_entries_binary_subscr(&self) -> usize {
        if self.is_3_14_plus() {
            0
        } else if self.is_3_12_plus() {
            1
        } else {
            4
        }
    }

    /// STORE_ATTR cache entries: 3.11=4, 3.12+=4 (unchanged).
    pub fn cache_entries_store_attr(&self) -> usize {
        4
    }

    /// BINARY_OP cache entries: 3.11-3.13=1, 3.14+=5.
    pub fn cache_entries_binary_op(&self) -> usize {
        if self.is_3_14_plus() { 5 } else { 1 }
    }

    /// FOR_ITER cache entries: 3.11=0, 3.12+=1.
    pub fn cache_entries_for_iter(&self) -> usize {
        self.is_3_12_plus() as usize
    }

    /// PRECALL cache entries: 3.11 only=1. 3.12+ removed PRECALL.
    pub fn cache_entries_precall(&self) -> usize {
        if self.features().precall { 1 } else { 0 }
    }

    /// CALL_KW cache entries: 3.14+=3, before that=0 (CALL_KW didn't exist or had no cache).
    pub fn cache_entries_call_kw(&self) -> usize {
        if self.is_3_14_plus() { 3 } else { 0 }
    }

    /// Translate a `CommonOpcode` value (3.11 numbering) to this version's opcode byte.
    /// For 3.12 and below, this is identity. For 3.13+, opcodes are renumbered.
    pub fn translate_common(&self, common: u8) -> u8 {
        if !self.is_3_13_plus() {
            return common;
        }
        if self.is_3_15_plus() {
            // Map CommonOpcode values → Python 3.15 opcode values
            return match common {
                1 => Opcode315::POP_TOP as u8,
                9 => Opcode315::NOP as u8,
                10 => Opcode315::NOP as u8, // UNARY_POSITIVE: removed
                11 => Opcode315::UNARY_NEGATIVE as u8,
                12 => Opcode315::UNARY_NOT as u8,
                15 => Opcode315::UNARY_INVERT as u8,
                60 => Opcode315::STORE_SUBSCR as u8,
                68 => Opcode315::GET_ITER as u8,
                69 => Opcode315::NOP as u8,
                71 => Opcode315::LOAD_BUILD_CLASS as u8,
                83 => Opcode315::RETURN_VALUE as u8,
                84 => Opcode315::NOP as u8, // IMPORT_STAR: removed
                86 => Opcode315::YIELD_VALUE as u8,
                87 => Opcode315::NOP as u8, // POP_BLOCK: removed
                89 => Opcode315::POP_EXCEPT as u8,
                90 => Opcode315::STORE_NAME as u8,
                91 => Opcode315::DELETE_NAME as u8,
                93 => Opcode315::FOR_ITER as u8,
                94 => Opcode315::UNPACK_EX as u8,
                95 => Opcode315::STORE_ATTR as u8,
                97 => Opcode315::STORE_GLOBAL as u8,
                100 => Opcode315::LOAD_CONST as u8,
                101 => Opcode315::LOAD_NAME as u8,
                102 => Opcode315::BUILD_TUPLE as u8,
                103 => Opcode315::BUILD_LIST as u8,
                104 => Opcode315::BUILD_SET as u8,
                105 => Opcode315::BUILD_MAP as u8,
                106 => Opcode315::LOAD_ATTR as u8,
                107 => Opcode315::COMPARE_OP as u8,
                108 => Opcode315::IMPORT_NAME as u8,
                109 => Opcode315::IMPORT_FROM as u8,
                116 => Opcode315::LOAD_GLOBAL as u8,
                118 => Opcode315::CONTAINS_OP as u8,
                124 => Opcode315::LOAD_FAST as u8,
                125 => Opcode315::STORE_FAST as u8,
                126 => Opcode315::DELETE_FAST as u8,
                130 => Opcode315::RAISE_VARARGS as u8,
                132 => Opcode315::MAKE_FUNCTION as u8,
                142 => Opcode315::CALL_FUNCTION_EX as u8,
                144 => Opcode315::EXTENDED_ARG as u8,
                156 => Opcode315::NOP as u8, // BUILD_CONST_KEY_MAP: removed in 3.14
                157 => Opcode315::BUILD_STRING as u8,
                160 => Opcode315::LOAD_ATTR as u8, // LOAD_METHOD: merged into LOAD_ATTR
                other => other,
            };
        }
        if self.is_3_14_plus() {
            // Map CommonOpcode values → Python 3.14 opcode values
            return match common {
                1 => Opcode314::POP_TOP as u8,              // POP_TOP: 1→31
                9 => Opcode314::NOP as u8,                  // NOP: 9→27
                10 => Opcode314::NOP as u8,                 // UNARY_POSITIVE: removed
                11 => Opcode314::UNARY_NEGATIVE as u8,      // UNARY_NEGATIVE: 11→41
                12 => Opcode314::UNARY_NOT as u8,           // UNARY_NOT: 12→42
                15 => Opcode314::UNARY_INVERT as u8,        // UNARY_INVERT: 15→40
                60 => Opcode314::STORE_SUBSCR as u8,        // STORE_SUBSCR: 60→38
                68 => Opcode314::GET_ITER as u8,            // GET_ITER: 68→16
                69 => Opcode314::GET_YIELD_FROM_ITER as u8, // 69→19
                71 => Opcode314::LOAD_BUILD_CLASS as u8,    // LOAD_BUILD_CLASS: 71→21
                83 => Opcode314::RETURN_VALUE as u8,        // RETURN_VALUE: 83→35
                84 => Opcode314::NOP as u8,                 // IMPORT_STAR: removed
                86 => Opcode314::YIELD_VALUE as u8,         // YIELD_VALUE: 86→120
                87 => Opcode314::NOP as u8,                 // POP_BLOCK: removed
                89 => Opcode314::POP_EXCEPT as u8,          // POP_EXCEPT: 89→29
                90 => Opcode314::STORE_NAME as u8,          // STORE_NAME: 90→116
                91 => Opcode314::DELETE_NAME as u8,         // DELETE_NAME: 91→65
                93 => Opcode314::FOR_ITER as u8,            // FOR_ITER: 93→70
                94 => Opcode314::UNPACK_EX as u8,           // UNPACK_EX: 94→118
                95 => Opcode314::STORE_ATTR as u8,          // STORE_ATTR: 95→110
                97 => Opcode314::STORE_GLOBAL as u8,        // STORE_GLOBAL: 97→115
                100 => Opcode314::LOAD_CONST as u8,         // LOAD_CONST: 100→82
                101 => Opcode314::LOAD_NAME as u8,          // LOAD_NAME: 101→93
                102 => Opcode314::BUILD_TUPLE as u8,        // BUILD_TUPLE: 102→51
                103 => Opcode314::BUILD_LIST as u8,         // BUILD_LIST: 103→46
                104 => Opcode314::BUILD_SET as u8,          // BUILD_SET: 104→48
                105 => Opcode314::BUILD_MAP as u8,          // BUILD_MAP: 105→47
                106 => Opcode314::LOAD_ATTR as u8,          // LOAD_ATTR: 106→80
                107 => Opcode314::COMPARE_OP as u8,         // COMPARE_OP: 107→56
                108 => Opcode314::IMPORT_NAME as u8,        // IMPORT_NAME: 108→73
                109 => Opcode314::IMPORT_FROM as u8,        // IMPORT_FROM: 109→72
                116 => Opcode314::LOAD_GLOBAL as u8,        // LOAD_GLOBAL: 116→92
                118 => Opcode314::CONTAINS_OP as u8,        // CONTAINS_OP: 118→57
                124 => Opcode314::LOAD_FAST as u8,          // LOAD_FAST: 124→84
                125 => Opcode314::STORE_FAST as u8,         // STORE_FAST: 125→112
                126 => Opcode314::DELETE_FAST as u8,        // DELETE_FAST: 126→63
                130 => Opcode314::RAISE_VARARGS as u8,      // RAISE_VARARGS: 130→104
                132 => Opcode314::MAKE_FUNCTION as u8,      // MAKE_FUNCTION: 132→23
                142 => Opcode314::CALL_FUNCTION_EX as u8,   // CALL_FUNCTION_EX: 142→4
                144 => Opcode314::EXTENDED_ARG as u8,       // EXTENDED_ARG: 144→69
                156 => Opcode314::NOP as u8,                // BUILD_CONST_KEY_MAP: removed in 3.14
                157 => Opcode314::BUILD_STRING as u8,       // BUILD_STRING: 157→50
                160 => Opcode314::LOAD_ATTR as u8,          // LOAD_METHOD: merged into LOAD_ATTR
                other => other,
            };
        }
        // Map CommonOpcode values (3.11-era numbering) → Python 3.13 opcode values
        match common {
            1 => Opcode313::POP_TOP as u8,               // POP_TOP: 1→32
            9 => Opcode313::NOP as u8,                   // NOP: 9→30
            10 => 30, // UNARY_POSITIVE: removed in 3.13, map to NOP
            11 => Opcode313::UNARY_NEGATIVE as u8, // UNARY_NEGATIVE: 11→42
            12 => Opcode313::UNARY_NOT as u8, // UNARY_NOT: 12→43
            15 => Opcode313::UNARY_INVERT as u8, // UNARY_INVERT: 15→41
            60 => Opcode313::STORE_SUBSCR as u8, // STORE_SUBSCR: 60→39
            68 => Opcode313::GET_ITER as u8, // GET_ITER: 68→19
            69 => Opcode313::GET_YIELD_FROM_ITER as u8, // 69→21
            71 => Opcode313::LOAD_BUILD_CLASS as u8, // LOAD_BUILD_CLASS: 71→24
            83 => Opcode313::RETURN_VALUE as u8, // RETURN_VALUE: 83→36
            84 => 30, // IMPORT_STAR: removed, use CALL_INTRINSIC_1
            86 => Opcode313::YIELD_VALUE as u8, // YIELD_VALUE: 86→118
            87 => Opcode313::NOP as u8, // POP_BLOCK: removed
            89 => Opcode313::POP_EXCEPT as u8, // POP_EXCEPT: 89→31
            90 => Opcode313::STORE_NAME as u8, // STORE_NAME: 90→114
            91 => Opcode313::DELETE_NAME as u8, // DELETE_NAME: 91→67
            93 => Opcode313::FOR_ITER as u8, // FOR_ITER: 93→72
            94 => Opcode313::UNPACK_EX as u8, // UNPACK_EX: 94→116
            95 => Opcode313::STORE_ATTR as u8, // STORE_ATTR: 95→108
            97 => Opcode313::STORE_GLOBAL as u8, // STORE_GLOBAL: 97→113
            100 => Opcode313::LOAD_CONST as u8, // LOAD_CONST: 100→83
            101 => Opcode313::LOAD_NAME as u8, // LOAD_NAME: 101→92
            102 => Opcode313::BUILD_TUPLE as u8, // BUILD_TUPLE: 102→52
            103 => Opcode313::BUILD_LIST as u8, // BUILD_LIST: 103→47
            104 => Opcode313::BUILD_SET as u8, // BUILD_SET: 104→49
            105 => Opcode313::BUILD_MAP as u8, // BUILD_MAP: 105→48
            106 => Opcode313::LOAD_ATTR as u8, // LOAD_ATTR: 106→82
            107 => Opcode313::COMPARE_OP as u8, // COMPARE_OP: 107→58
            108 => Opcode313::IMPORT_NAME as u8, // IMPORT_NAME: 108→75
            109 => Opcode313::IMPORT_FROM as u8, // IMPORT_FROM: 109→74
            116 => Opcode313::LOAD_GLOBAL as u8, // LOAD_GLOBAL: 116→91
            118 => Opcode313::CONTAINS_OP as u8, // CONTAINS_OP: 118→59
            124 => Opcode313::LOAD_FAST as u8, // LOAD_FAST: 124→85
            125 => Opcode313::STORE_FAST as u8, // STORE_FAST: 125→110
            126 => Opcode313::DELETE_FAST as u8, // DELETE_FAST: 126→65
            130 => Opcode313::RAISE_VARARGS as u8, // RAISE_VARARGS: 130→101
            132 => Opcode313::MAKE_FUNCTION as u8, // MAKE_FUNCTION: 132→26
            142 => Opcode313::CALL_FUNCTION_EX as u8, // CALL_FUNCTION_EX: 142→54
            144 => Opcode313::EXTENDED_ARG as u8, // EXTENDED_ARG: 144→71
            156 => Opcode313::BUILD_CONST_KEY_MAP as u8, // 156→46
            157 => Opcode313::BUILD_STRING as u8, // BUILD_STRING: 157→51
            160 => Opcode313::LOAD_ATTR as u8, // LOAD_METHOD: 160→82 (merged into LOAD_ATTR)
            other => other, // fallback for unknown opcodes
        }
    }

    /// POP_JUMP_IF_FALSE cache entries: 3.13+=1, before that=0.
    pub fn cache_entries_pop_jump_if_false(&self) -> usize {
        if self.is_3_13_plus() { 1 } else { 0 }
    }

    /// POP_JUMP_IF_TRUE cache entries: 3.13+=1, before that=0.
    pub fn cache_entries_pop_jump_if_true(&self) -> usize {
        if self.is_3_13_plus() { 1 } else { 0 }
    }

    /// JUMP_BACKWARD cache entries: 3.13+=1, before that=0.
    pub fn cache_entries_jump_backward(&self) -> usize {
        if self.is_3_13_plus() { 1 } else { 0 }
    }

    /// CONTAINS_OP cache entries: 3.13+=1, before that=0.
    pub fn cache_entries_contains_op(&self) -> usize {
        if self.is_3_13_plus() { 1 } else { 0 }
    }

    /// TO_BOOL cache entries: 3.13+=3, before that=0.
    pub fn cache_entries_to_bool(&self) -> usize {
        if self.is_3_13_plus() { 3 } else { 0 }
    }

    /// GET_ITER cache entries: 3.15+=1, before that=0.
    pub fn cache_entries_get_iter(&self) -> usize {
        self.is_3_15_plus() as usize
    }

    /// RESUME cache entries: 3.15+=1, before that=0.
    pub fn cache_entries_resume(&self) -> usize {
        self.is_3_15_plus() as usize
    }

    /// CALL_FUNCTION_EX cache entries: 3.15+=1, before that=0.
    pub fn cache_entries_call_function_ex(&self) -> usize {
        self.is_3_15_plus() as usize
    }

    /// IMPORT_NAME's argument: 3.15 keeps two flags for `lazy import` in the low bits.
    pub fn encode_import_name_arg(&self, namei: usize) -> usize {
        namei << self.features().import_name_shift
    }
}
