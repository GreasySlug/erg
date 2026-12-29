//! Version-specific opcode set for codegen.
//!
//! Selects the correct opcode for the target Python version so that `codegen.rs`
//! can use a single `OpcodeSetVersion` instead of branching on `py_version.minor`
//! everywhere. What a version is made of:
//!
//! - [`OpcodeTable`]: the number of each instruction, its inline cache entries and
//!   whether it jumps. Generated (`opcodes/generate.py` writes `opcode_table.rs`).
//!   The code generator names an instruction by its [`Op`], and the number is
//!   looked up where it is written.
//! - [`Features`]: what the version changed in the meaning of the instructions.
//!   Written by hand, and the code generator asks for these by name and never for
//!   a version.
//!
//! To add a version: run `opcodes/generate.py` with it, then add a variant to
//! [`OpcodeSetVersion`] with its table and its `Features`.

use crate::opcode_table::{self, Op};
use crate::python_util::PythonVersion;

/// What an instruction does to the depth of the stack: how many values it
/// leaves, less how many it takes. For most it depends on the argument `n`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StackEffect {
    /// The same whatever the argument.
    Fixed(i8),
    /// `base + per * n`: as many values as the argument says (`BUILD_TUPLE`, `CALL`).
    PerArg(i8, i8),
    /// `base + per * (n & 1)`: the low bit of the argument is a flag (`LOAD_ATTR`).
    LowBit(i8, i8),
    /// `base + per * (n & 15).count_ones()`: a value for each flag (`MAKE_FUNCTION` up to 3.12).
    Flags(i8, i8),
    /// `dis.stack_effect` does not say, or says something of another form.
    Unknown,
}

impl StackEffect {
    /// The effect with the argument `arg`; `None` if it is not known.
    pub const fn of(self, arg: usize) -> Option<i64> {
        let (base, per, n) = match self {
            Self::Fixed(base) => (base, 0, 0),
            Self::PerArg(base, per) => (base, per, arg),
            Self::LowBit(base, per) => (base, per, arg & 1),
            Self::Flags(base, per) => (base, per, (arg & 15).count_ones() as usize),
            Self::Unknown => return None,
        };
        Some(base as i64 + per as i64 * n as i64)
    }
}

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
    stack: [StackEffect; Op::COUNT],
    stack_taken: [StackEffect; Op::COUNT],
}

/// (instruction, number, inline cache entries, whether it jumps, what it does to
/// the depth of the stack, the same when it jumps)
pub type OpcodeEntry = (Op, u8, u8, bool, StackEffect, StackEffect);

impl OpcodeTable {
    pub const fn new(minor: u8, magic_number: u32, entries: &[OpcodeEntry]) -> Self {
        let mut table = Self {
            minor,
            magic_number,
            codes: [None; Op::COUNT],
            ops: [None; 256],
            caches: [0; Op::COUNT],
            jumps: [false; Op::COUNT],
            stack: [StackEffect::Unknown; Op::COUNT],
            stack_taken: [StackEffect::Unknown; Op::COUNT],
        };
        let mut i = 0;
        while i < entries.len() {
            let (op, code, cache, jump, stack, stack_taken) = entries[i];
            table.codes[op as usize] = Some(code);
            table.ops[code as usize] = Some(op);
            table.caches[op as usize] = cache;
            table.jumps[op as usize] = jump;
            table.stack[op as usize] = stack;
            table.stack_taken[op as usize] = stack_taken;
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

    /// What `op` does to the depth of the stack where execution goes on to the
    /// next instruction.
    pub const fn stack_effect(&self, op: Op) -> StackEffect {
        self.stack[op as usize]
    }

    /// What the jump `op` does to the depth of the stack where it jumps.
    pub const fn stack_effect_taken(&self, op: Op) -> StackEffect {
        self.stack_taken[op as usize]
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

    /// The number of `op`; `None` if this version does not have it.
    pub const fn code(&self, op: Op) -> Option<u8> {
        self.table().code(op)
    }

    /// Whether this version has `op`.
    pub const fn has(&self, op: Op) -> bool {
        self.table().code(op).is_some()
    }

    /// How many 2-byte `CACHE` entries follow `op`; 0 if this version does not have it.
    pub const fn cache_entries(&self, op: Op) -> usize {
        self.table().cache_entries(op)
    }

    // An instruction that goes by another name in some versions. The others
    // are written by their own name (`Op::CALL`), and which of them a version
    // has is for `Features` to say.

    /// LOAD_CLOSURE; a pseudo-instruction from 3.13 on, which the assembler writes as LOAD_FAST.
    pub const fn load_closure(&self) -> Op {
        if self.has(Op::LOAD_CLOSURE) {
            Op::LOAD_CLOSURE
        } else {
            Op::LOAD_FAST
        }
    }

    /// POP_JUMP_IF_FALSE; POP_JUMP_FORWARD_IF_FALSE in 3.11, where the
    /// conditional jumps had a forward and a backward form.
    pub const fn pop_jump_if_false(&self) -> Op {
        if self.has(Op::POP_JUMP_FORWARD_IF_FALSE) {
            Op::POP_JUMP_FORWARD_IF_FALSE
        } else {
            Op::POP_JUMP_IF_FALSE
        }
    }

    /// POP_JUMP_IF_TRUE; POP_JUMP_FORWARD_IF_TRUE in 3.11.
    pub const fn pop_jump_if_true(&self) -> Op {
        if self.has(Op::POP_JUMP_FORWARD_IF_TRUE) {
            Op::POP_JUMP_FORWARD_IF_TRUE
        } else {
            Op::POP_JUMP_IF_TRUE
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

    /// IMPORT_NAME's argument: 3.15 keeps two flags for `lazy import` in the low bits.
    pub fn encode_import_name_arg(&self, namei: usize) -> usize {
        namei << self.features().import_name_shift
    }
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

    /// What `Features` says an instruction does to the stack is what CPython says.
    #[test]
    fn features_agree_with_the_stack_effects() {
        use StackEffect::{Fixed, LowBit};
        for version in ALL {
            let (table, features) = (version.table(), version.features());
            let effect = |op| table.stack_effect(op);
            // a method takes two slots, the bound method or NULL and the receiver
            assert_eq!(
                !features.load_method,
                effect(Op::LOAD_ATTR) == LowBit(0, 1),
                "{version:?}"
            );
            assert_eq!(
                features.set_function_attribute,
                effect(Op::MAKE_FUNCTION) == Fixed(0),
                "{version:?}"
            );
            assert_eq!(
                features.call_function_ex_flag,
                effect(Op::CALL_FUNCTION_EX) == LowBit(-2, -1),
                "{version:?}"
            );
            assert_eq!(
                features.iter_index,
                effect(Op::GET_ITER) == Fixed(1),
                "{version:?}"
            );
            if features.loop_exit.has_end_for() {
                // the value only, or the iterator with it
                let pops_iterator = features.loop_exit == LoopExit::EndFor;
                let end_for = if pops_iterator { -2 } else { -1 };
                assert_eq!(effect(Op::END_FOR), Fixed(end_for), "{version:?}");
            }
            if features.loop_exit == LoopExit::EndForPopIter {
                let pop_iter = if features.iter_index { -2 } else { -1 };
                assert_eq!(effect(Op::POP_ITER), Fixed(pop_iter), "{version:?}");
            }
        }
    }
}
