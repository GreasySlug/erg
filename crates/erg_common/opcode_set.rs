//! Version-specific opcode set for codegen.
//!
//! Selects the correct opcode for the target Python version so that `codegen.rs`
//! can use a single `OpcodeSetVersion` instead of branching on `py_version.minor`
//! everywhere. What a version is made of:
//!
//! - [`OpcodeTable`]: the number of each instruction, its inline cache entries and
//!   whether it jumps. Generated (`opcodes/generate.py` writes `opcode_table.rs`);
//!   the methods of [`OpcodeSetVersion`] only look it up.
//! - [`Features`]: what the version changed in the meaning of the instructions.
//!   Written by hand, and the code generator asks for these by name and never for
//!   a version.
//!
//! To add a version: run `opcodes/generate.py` with it, then add a variant to
//! [`OpcodeSetVersion`] with its table and its `Features`.

use crate::opcode_table::{self, Op};
use crate::python_util::PythonVersion;

/// The instructions of one version of CPython. The tables themselves are in
/// `opcode_table.rs`, which is generated.
#[derive(Debug)]
pub struct OpcodeTable {
    /// 3.`minor`
    pub minor: u8,
    /// The first two bytes of a `.pyc` of the release the table was taken from.
    pub magic_number: u32,
    codes: [Option<u8>; Op::COUNT],
    ops: [Option<Op>; 256],
    caches: [u8; Op::COUNT],
    jumps: [bool; Op::COUNT],
}

impl OpcodeTable {
    /// `entries`: (instruction, number, inline cache entries, whether it jumps)
    pub const fn new(minor: u8, magic_number: u32, entries: &[(Op, u8, u8, bool)]) -> Self {
        let mut table = Self {
            minor,
            magic_number,
            codes: [None; Op::COUNT],
            ops: [None; 256],
            caches: [0; Op::COUNT],
            jumps: [false; Op::COUNT],
        };
        let mut i = 0;
        while i < entries.len() {
            let (op, code, cache, jump) = entries[i];
            table.codes[op as usize] = Some(code);
            table.ops[code as usize] = Some(op);
            table.caches[op as usize] = cache;
            table.jumps[op as usize] = jump;
            i += 1;
        }
        table
    }

    /// The number of `op`; `None` if this version does not have it.
    pub const fn code(&self, op: Op) -> Option<u8> {
        self.codes[op as usize]
    }

    /// The instruction `byte` is; `None` if it is none.
    pub const fn op(&self, byte: u8) -> Option<Op> {
        self.ops[byte as usize]
    }

    /// How many 2-byte `CACHE` entries follow `op`; 0 if this version does not have it.
    pub const fn cache_entries(&self, op: Op) -> usize {
        self.caches[op as usize] as usize
    }

    /// Whether the argument of `op` is a jump target.
    pub const fn jumps(&self, op: Op) -> bool {
        self.jumps[op as usize]
    }
}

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
        Some(self.table().minor)
    }

    /// The numbers and cache sizes of this version's instructions.
    pub const fn table(&self) -> &'static OpcodeTable {
        match self {
            Self::V311 => &opcode_table::V311,
            Self::V312 => &opcode_table::V312,
            Self::V313 => &opcode_table::V313,
            Self::V314 => &opcode_table::V314,
            Self::V315 => &opcode_table::V315,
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

    /// The number of `op`, or 0 if this version does not have it: [`Features`]
    /// says which instructions there are, and the code generator must not emit
    /// one that is not there.
    fn code(&self, op: Op) -> u8 {
        self.table().code(op).unwrap_or(0)
    }

    /// The number of `op`, or of `other` if this version does not have `op`.
    fn code_or(&self, op: Op, other: Op) -> u8 {
        match self.table().code(op) {
            Some(code) => code,
            None => self.code(other),
        }
    }

    /// PRECALL, where it goes before CALL.
    pub fn precall(&self) -> Option<u8> {
        self.table().code(Op::PRECALL)
    }

    /// LOAD_CLOSURE; a pseudo-instruction from 3.13 on, which the assembler writes as LOAD_FAST.
    pub fn load_closure(&self) -> u8 {
        self.code_or(Op::LOAD_CLOSURE, Op::LOAD_FAST)
    }

    /// The conditional jumps had forward and backward forms in 3.11 only.
    pub fn pop_jump_forward_if_false(&self) -> u8 {
        self.code_or(Op::POP_JUMP_FORWARD_IF_FALSE, Op::POP_JUMP_IF_FALSE)
    }

    pub fn pop_jump_forward_if_true(&self) -> u8 {
        self.code_or(Op::POP_JUMP_FORWARD_IF_TRUE, Op::POP_JUMP_IF_TRUE)
    }

    pub fn pop_jump_backward_if_false(&self) -> u8 {
        self.code_or(Op::POP_JUMP_BACKWARD_IF_FALSE, Op::POP_JUMP_IF_FALSE)
    }

    pub fn pop_jump_backward_if_true(&self) -> u8 {
        self.code_or(Op::POP_JUMP_BACKWARD_IF_TRUE, Op::POP_JUMP_IF_TRUE)
    }

    /// POP_JUMP_IF_FALSE; POP_JUMP_FORWARD_IF_FALSE in 3.11.
    pub fn pop_jump_if_false(&self) -> u8 {
        self.pop_jump_forward_if_false()
    }

    /// POP_JUMP_IF_TRUE; POP_JUMP_FORWARD_IF_TRUE in 3.11.
    pub fn pop_jump_if_true(&self) -> u8 {
        self.pop_jump_forward_if_true()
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

    /// IMPORT_NAME's argument: 3.15 keeps two flags for `lazy import` in the low bits.
    pub fn encode_import_name_arg(&self, namei: usize) -> usize {
        namei << self.features().import_name_shift
    }

    /// Translate a `CommonOpcode` value to this version's opcode byte.
    ///
    /// `CommonOpcode` has the numbers of 3.11, which 3.12 kept. An instruction
    /// that is gone becomes a NOP; the code generator is not to emit it
    /// ([`Features`]).
    pub fn translate_common(&self, common: u8) -> u8 {
        if matches!(self, Self::V311 | Self::V312) {
            return common;
        }
        let Some(op) = opcode_table::V311.op(common) else {
            // not an instruction of CPython: one of `CommonOpcode`'s own
            return common;
        };
        match op {
            // merged into LOAD_ATTR
            Op::LOAD_METHOD => self.code(Op::LOAD_ATTR),
            op => self.code_or(op, Op::NOP),
        }
    }
}

/// An instruction that needs nothing but its number: 0 where the version does
/// not have it (see `OpcodeSetVersion::code`).
macro_rules! opcodes {
    ($($(#[$doc: meta])* $method: ident => $op: ident,)*) => {
        impl OpcodeSetVersion {
            $(
                $(#[$doc])*
                pub fn $method(&self) -> u8 {
                    self.code(Op::$op)
                }
            )*
        }
    };
}

opcodes! {
    call => CALL,
    /// `COPY 1` is what DUP_TOP was.
    copy => COPY,
    /// `SWAP 2` is what ROT_TWO was.
    swap => SWAP,
    load_deref => LOAD_DEREF,
    store_deref => STORE_DEREF,
    resume => RESUME,
    copy_free_vars => COPY_FREE_VARS,
    make_cell => MAKE_CELL,
    jump_forward => JUMP_FORWARD,
    jump_backward => JUMP_BACKWARD,
    push_null => PUSH_NULL,
    /// Up to 3.12; then CALL_KW.
    kw_names => KW_NAMES,
    /// 3.13+. Replaces the KW_NAMES + CALL pattern.
    call_kw => CALL_KW,
    /// Up to 3.13; then LOAD_SPECIAL.
    before_with => BEFORE_WITH,
    /// 3.14+, which replaced `BEFORE_WITH`: it looks a dunder up on the type and
    /// pushes it with its receiver, the way `LOAD_ATTR` does for a method.
    /// Oparg 0 is `__enter__`, 1 is `__exit__`.
    load_special => LOAD_SPECIAL,
    dict_merge => DICT_MERGE,
    /// Up to 3.13; then BINARY_OP with NB_SUBSCR=26.
    binary_subscr => BINARY_SUBSCR,
    /// 3.11; then CALL_INTRINSIC_1(PrintExpr=1).
    print_expr => PRINT_EXPR,
    compare_op => COMPARE_OP,
    /// 3.11; then COPY(1) + POP_JUMP_IF_TRUE + POP_TOP.
    jump_if_true_or_pop => JUMP_IF_TRUE_OR_POP,
    /// 3.11; then COPY(1) + POP_JUMP_IF_FALSE + POP_TOP.
    jump_if_false_or_pop => JUMP_IF_FALSE_OR_POP,
    binary_op => BINARY_OP,
    is_op => IS_OP,
    /// Up to 3.13; then LOAD_COMMON_CONSTANT.
    load_assertion_error => LOAD_ASSERTION_ERROR,
    reraise => RERAISE,
    with_except_start => WITH_EXCEPT_START,
    pop_except => POP_EXCEPT,
    push_exc_info => PUSH_EXC_INFO,
    list_extend => LIST_EXTEND,
    /// 3.11; then CALL_INTRINSIC_1(ListToTuple=6).
    list_to_tuple => LIST_TO_TUPLE,
    /// 3.12+. Replaces PRINT_EXPR, IMPORT_STAR, LIST_TO_TUPLE, etc.
    call_intrinsic_1 => CALL_INTRINSIC_1,
    /// 3.12+.
    call_intrinsic_2 => CALL_INTRINSIC_2,
    /// 3.12 and 3.13. Combines LOAD_CONST + RETURN_VALUE.
    return_const => RETURN_CONST,
    /// 3.12+. Used after FOR_ITER loops.
    end_for => END_FOR,
    /// 3.13+. Converts TOS to bool before conditional jumps.
    to_bool => TO_BOOL,
    /// 3.14+. Pops the iterator after END_FOR.
    pop_iter => POP_ITER,
    /// 3.13+. Replaces MAKE_FUNCTION flags.
    /// Arg: 1=defaults, 2=kwdefaults, 4=annotations, 8=closure.
    set_function_attribute => SET_FUNCTION_ATTRIBUTE,
    /// 3.14+. Replaces LOAD_ASSERTION_ERROR.
    /// Arg: 0=AssertionError, 1=NotImplementedError.
    load_common_constant => LOAD_COMMON_CONSTANT,
    /// 3.12+.
    pop_jump_if_not_none => POP_JUMP_IF_NOT_NONE,
    /// 3.12+.
    pop_jump_if_none => POP_JUMP_IF_NONE,
}

/// The number of 2-byte CACHE entries after an instruction: 0 where the version
/// does not have it.
macro_rules! cache_entries {
    ($($method: ident => $op: ident,)*) => {
        impl OpcodeSetVersion {
            $(
                pub fn $method(&self) -> usize {
                    self.table().cache_entries(Op::$op)
                }
            )*
        }
    };
}

cache_entries! {
    cache_entries_load_global => LOAD_GLOBAL,
    cache_entries_load_attr => LOAD_ATTR,
    cache_entries_compare_op => COMPARE_OP,
    cache_entries_call => CALL,
    cache_entries_binary_subscr => BINARY_SUBSCR,
    cache_entries_store_attr => STORE_ATTR,
    cache_entries_binary_op => BINARY_OP,
    cache_entries_for_iter => FOR_ITER,
    cache_entries_precall => PRECALL,
    cache_entries_call_kw => CALL_KW,
    cache_entries_pop_jump_if_false => POP_JUMP_IF_FALSE,
    cache_entries_pop_jump_if_true => POP_JUMP_IF_TRUE,
    cache_entries_jump_backward => JUMP_BACKWARD,
    cache_entries_contains_op => CONTAINS_OP,
    cache_entries_to_bool => TO_BOOL,
    cache_entries_get_iter => GET_ITER,
    cache_entries_resume => RESUME,
    cache_entries_call_function_ex => CALL_FUNCTION_EX,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serialize::opt_ver_from_magic_num;

    const ALL: [OpcodeSetVersion; 5] = [
        OpcodeSetVersion::V311,
        OpcodeSetVersion::V312,
        OpcodeSetVersion::V313,
        OpcodeSetVersion::V314,
        OpcodeSetVersion::V315,
    ];

    /// A variant has the table of its own version, and every supported version has one.
    #[test]
    fn a_table_for_each_supported_version() {
        let minors = ALL.map(|version| version.table().minor);
        assert_eq!(
            minors.to_vec(),
            PythonVersion::SUPPORTED_MINORS.collect::<Vec<_>>()
        );
        for version in ALL {
            let python = PythonVersion::new(3, version.minor(), None);
            assert_eq!(OpcodeSetVersion::from_python_version(python), version);
        }
    }

    /// The magic number CPython reported is one `opt_ver_from_magic_num` knows the version of.
    #[test]
    fn magic_number_is_of_the_version() {
        for version in ALL {
            let table = version.table();
            let found = opt_ver_from_magic_num(table.magic_number).and_then(|v| v.minor);
            assert_eq!(found, Some(table.minor));
        }
    }

    /// What `Features` says is there is in the table, and what it says is gone is not.
    #[test]
    fn features_agree_with_the_table() {
        for version in ALL {
            let (table, features) = (version.table(), version.features());
            let has = |op| table.code(op).is_some();
            assert_eq!(features.precall, has(Op::PRECALL), "{version:?}");
            assert_eq!(features.load_method, has(Op::LOAD_METHOD), "{version:?}");
            assert_eq!(features.jump_if_or_pop, has(Op::JUMP_IF_TRUE_OR_POP));
            assert_eq!(
                features.pop_jump_backward,
                has(Op::POP_JUMP_BACKWARD_IF_TRUE)
            );
            assert_eq!(features.call_intrinsic, has(Op::CALL_INTRINSIC_1));
            assert_eq!(features.loop_exit.has_end_for(), has(Op::END_FOR));
            assert_eq!(
                features.loop_exit == LoopExit::EndForPopIter,
                has(Op::POP_ITER)
            );
            assert_eq!(features.call_kw, has(Op::CALL_KW), "{version:?}");
            assert_eq!(features.call_kw, !has(Op::KW_NAMES), "{version:?}");
            assert_eq!(
                features.set_function_attribute,
                has(Op::SET_FUNCTION_ATTRIBUTE)
            );
            assert_eq!(features.build_const_key_map, has(Op::BUILD_CONST_KEY_MAP));
            assert_eq!(features.binary_subscr, has(Op::BINARY_SUBSCR));
            assert_eq!(features.load_assertion_error, has(Op::LOAD_ASSERTION_ERROR));
            assert_eq!(features.before_with, has(Op::BEFORE_WITH), "{version:?}");
            assert_eq!(features.before_with, !has(Op::LOAD_SPECIAL), "{version:?}");
        }
    }
}
