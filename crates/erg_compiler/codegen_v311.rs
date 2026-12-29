//! Version-specific code generation for Python 3.11+.
//!
//! This module contains the instruction sequences 3.11 introduced and their
//! later variations. Simple opcode substitutions are handled by
//! [`erg_common::opcode_set::OpcodeSetVersion`] instead.

use erg_common::error::ErrorDisplay;
use erg_common::traits::{Locational, Stream};
use erg_common::{fn_name, log};

use erg_common::opcode::CommonOpcode::{BUILD_LIST, BUILD_MAP, POP_TOP};
use erg_common::opcode_set::{LoopExit, OpcodeSetVersion};
use erg_common::opcode311::{BinOpCode, Opcode311};
use erg_common::opcode312::Opcode312;
use erg_common::opcode313::Opcode313;
use erg_common::opcode314::Opcode314;
use erg_common::opcode315::Opcode315;
use erg_parser::token::{Token, TokenKind};

use crate::codegen::PyCodeGenerator;
use crate::compile::AccessKind;
use crate::context::ControlKind;
use crate::error::CompileError;
use crate::hir::{Args, Expr, Identifier, PosArg};
use crate::ty::TypePair;
use crate::ty::value::ValueObj;

impl PyCodeGenerator {
    /// ```python
    /// mgr = expr
    /// with mgr as param:
    ///     res = body
    /// res
    /// ```
    ///
    /// A `?` or `return` in the body calls `__exit__` itself
    /// ([`PyCodeGenerator::emit_early_return`]); an exception reaches the handler
    /// below through the exception table.
    pub(crate) fn emit_with_instr_311(&mut self, mut args: Args) {
        log!(info "entered {}", fn_name!());
        if !matches!(args.get(1).unwrap(), Expr::Lambda(_)) {
            return self.deopt_instr(ControlKind::With, args);
        }
        let expr = args.remove(0);
        let Expr::Lambda(lambda) = args.remove(0) else {
            unreachable!()
        };
        let init_stack_len = self.stack_len();
        let lambda_line = lambda.body.last().unwrap().ln_begin().unwrap_or(0);
        self.emit_expr(expr);
        let mgr = Identifier::private_with_line(self.fresh_gen.fresh_varname(), lambda_line);
        self.write_instr(self.opcode_set.copy());
        self.write_arg(1);
        self.stack_inc();
        self.emit_store_tmp(mgr.clone());
        if !self.opcode_set.features().before_with {
            // 3.14 dropped BEFORE_WITH. Its replacement spells the same thing out:
            // `LOAD_SPECIAL` pushes a dunder together with its receiver, so the
            // two SWAPs bury the manager under `__exit__` before `__enter__` is
            // called on it.
            self.write_instr(self.opcode_set.copy());
            self.write_arg(1);
            self.write_instr(self.opcode_set.load_special());
            self.write_arg(1); // __exit__
            self.write_instr(self.opcode_set.swap());
            self.write_arg(2);
            self.write_instr(self.opcode_set.swap());
            self.write_arg(3);
            self.write_instr(self.opcode_set.load_special());
            self.write_arg(0); // __enter__
            // three above the manager at the peak, back to one net -- the two
            // `stack_inc_n(2)` below covers, as it does for `BEFORE_WITH`
            self.stack_inc_n(3);
            self.emit_precall_and_call(0);
            self.stack_dec_n(2);
        } else {
            self.write_instr(self.opcode_set.before_with());
            self.write_arg(0);
        }
        // push __exit__, __enter__() to the stack
        self.stack_inc_n(2);
        let body_start = self.cur_block_codeobj().code.len();
        self.mut_cur_block()
            .open_withs
            .push(OpenWith { mgr, holes: vec![] });
        self.emit_with_block(lambda.body, &lambda.params);
        let body_end = self.cur_block_codeobj().code.len();
        let with = self.mut_cur_block().open_withs.pop().unwrap();
        let stash = Identifier::private_with_line(self.fresh_gen.fresh_varname(), lambda_line);
        self.emit_store_tmp(stash.clone());
        self.emit_load_const(ValueObj::None);
        self.emit_load_const(ValueObj::None);
        self.emit_load_const(ValueObj::None);
        // `BEFORE_WITH` leaves a bound `__exit__`, so the first `None` stands in
        // for the receiver; `LOAD_SPECIAL` leaves the receiver itself, and all
        // three `None`s are arguments.
        let exit_argc = if self.opcode_set.features().before_with {
            2
        } else {
            3
        };
        self.emit_precall_and_call(exit_argc);
        self.emit_pop_top();
        self.emit_load_name_instr(stash);
        let idx_jump_forward = self.lasti();
        self.write_instr(self.opcode_set.jump_forward());
        self.write_arg(0);
        let handler = self.cur_block_codeobj().code.len();
        self.write_instr(self.opcode_set.push_exc_info());
        self.write_arg(0);
        self.write_instr(self.opcode_set.with_except_start());
        self.write_arg(0);
        self.emit_to_bool();
        self.write_instr(self.opcode_set.pop_jump_if_true());
        // skip the four instructions below; the jump counts from after the
        // cache, which is why the argument does not change when there is one
        self.write_arg(4);
        self.emit_pop_jump_cache();
        self.write_instr(self.opcode_set.reraise());
        self.write_arg(2);
        // where to go if the handler itself raises
        let cleanup = self.cur_block_codeobj().code.len();
        self.write_instr(self.opcode_set.copy());
        self.write_arg(3);
        self.write_instr(self.opcode_set.pop_except());
        self.write_arg(0);
        self.write_instr(self.opcode_set.reraise());
        self.write_arg(1);
        // `__exit__` returned true: the exception is swallowed
        let suppressed = self.cur_block_codeobj().code.len();
        self.write_opcode(POP_TOP); // the exception
        self.write_arg(0);
        self.write_instr(self.opcode_set.pop_except());
        self.write_arg(0);
        // `lasti`, `__exit__` (and its receiver)
        let rest = if self.opcode_set.features().before_with {
            2
        } else {
            3
        };
        for _ in 0..rest {
            self.write_opcode(POP_TOP);
            self.write_arg(0);
        }
        // the value of the block that did not finish
        self.emit_load_const(ValueObj::None);
        self.calc_edit_jump(idx_jump_forward + 1, self.lasti() - idx_jump_forward - 2);
        let regions = [
            (body_start, body_end, with.holes, handler, false),
            (handler + 2, cleanup, vec![], cleanup, true),
            (suppressed, suppressed + 2, vec![], cleanup, true),
        ];
        for (start, end, holes, target, is_cleanup) in regions {
            self.mut_cur_block().exc_regions.push(ExcRegion {
                start,
                end,
                holes,
                target,
                body_start,
                is_cleanup,
            });
        }
        // the value of the block, in place of the manager
        self.mut_cur_block().stack_len = init_stack_len + 1;
    }

    /// `mgr.__exit__(None, None, None)`
    pub(crate) fn emit_exit_call(&mut self, mgr: Identifier) {
        self.emit_load_name_instr(mgr);
        self.emit_load_method_instr(Identifier::static_public("__exit__"), AccessKind::BoundAttr);
        for _ in 0..3 {
            self.emit_load_const(ValueObj::None);
        }
        self.emit_call_instr(3);
        self.stack_dec_n(3);
        self.emit_pop_top();
    }

    /// Code was inserted before the instruction at `at`.
    pub(crate) fn shift_exc_offsets(&mut self, at: usize, by: usize) {
        let shift = |offset: &mut usize| {
            if *offset > at {
                *offset += by;
            }
        };
        let unit = self.mut_cur_block();
        for (start, end) in unit.open_withs.iter_mut().flat_map(|w| w.holes.iter_mut()) {
            shift(start);
            shift(end);
        }
        for region in unit.exc_regions.iter_mut() {
            shift(&mut region.start);
            shift(&mut region.end);
            shift(&mut region.target);
            shift(&mut region.body_start);
            for (start, end) in region.holes.iter_mut() {
                shift(start);
                shift(end);
            }
        }
    }

    /// Fills `co_exceptiontable`. Called when the code of a unit is complete.
    pub(crate) fn write_exception_table(&mut self) {
        let mut regions = std::mem::take(&mut self.mut_cur_block().exc_regions);
        if regions.is_empty() {
            return;
        }
        let depths = match stack_depths(&self.cur_block_codeobj().code, self.opcode_set) {
            Ok(depths) => depths,
            Err(err) => self.crash(&format!("cannot build the exception table: {err}")),
        };
        // an entry says how much of the stack to keep, and entries may not overlap:
        // each instruction gets the innermost region it is in
        regions.sort_by_key(|r| (r.start, usize::MAX - r.end));
        let mut handlers = vec![None; self.cur_block_codeobj().code.len() / 2];
        let mut max_depth = 0;
        for region in regions {
            // no depth: the block is never reached
            let Some(depth) = depths[region.body_start / 2] else {
                continue;
            };
            // below the value `__enter__` returned: the stack as it was, and `__exit__`
            let depth = depth - 1 + if region.is_cleanup { 2 } else { 0 };
            max_depth = max_depth.max(depth);
            for offset in (region.start..region.end).step_by(2) {
                if !region.holes.iter().any(|&(s, e)| s <= offset && offset < e) {
                    handlers[offset / 2] = Some((region.target / 2, depth));
                }
            }
        }
        let mut table = vec![];
        let mut start = 0;
        while start < handlers.len() {
            let handler = handlers[start];
            let len = handlers[start..]
                .iter()
                .take_while(|&&h| h == handler)
                .count();
            if let Some((target, depth)) = handler {
                // the first byte of an entry is marked; `lasti` is always pushed
                push_varint(&mut table, start, 0x80);
                push_varint(&mut table, len, 0);
                push_varint(&mut table, target, 0);
                push_varint(&mut table, ((depth as usize) << 1) | 1, 0);
            }
            start += len;
        }
        let codeobj = self.mut_cur_block_codeobj();
        codeobj.exceptiontable = table;
        // room for what the handlers push
        codeobj.stacksize = codeobj.stacksize.max(max_depth + 8);
    }

    /// Binary operation for Python 3.11+ (unified BINARY_OP, IS_OP, COMPARE_OP with CACHE).
    ///
    /// Uses `self.opcode_set.*()` for version-dispatched opcode values so this
    /// works correctly for 3.11, 3.12, 3.13, and 3.14+.
    pub(crate) fn emit_binop_instr_311(&mut self, binop: Token, type_pair: TypePair) {
        // Track the instruction kind for cache emission below.
        #[derive(PartialEq)]
        enum InstrKind {
            BinaryOp,
            IsOp,
            CompareOp,
            Call,
            NotImpl,
        }
        let kind = match &binop.kind {
            TokenKind::Plus
            | TokenKind::Minus
            | TokenKind::Star
            | TokenKind::Slash
            | TokenKind::FloorDiv
            | TokenKind::Pow
            | TokenKind::Mod
            | TokenKind::AndOp
            | TokenKind::OrOp
            | TokenKind::BitAnd
            | TokenKind::BitOr
            | TokenKind::BitXor
            | TokenKind::Shl
            | TokenKind::Shr => InstrKind::BinaryOp,
            TokenKind::IsOp | TokenKind::IsNotOp => InstrKind::IsOp,
            TokenKind::Less
            | TokenKind::LessEq
            | TokenKind::DblEq
            | TokenKind::NotEq
            | TokenKind::Gre
            | TokenKind::GreEq => InstrKind::CompareOp,
            TokenKind::LeftOpen
            | TokenKind::RightOpen
            | TokenKind::Closed
            | TokenKind::Open
            | TokenKind::ContainsOp => {
                if self.opcode_set.features().precall
                    && let Some(precall) = self.opcode_set.precall()
                {
                    self.write_instr(precall);
                    self.write_arg(2);
                    self.write_arg(0);
                    self.write_arg(0);
                }
                InstrKind::Call
            }
            _ => {
                CompileError::feature_error(
                    self.cfg.input.clone(),
                    line!() as usize,
                    binop.loc(),
                    &binop.inspect().clone(),
                    String::from(binop.content),
                )
                .write_to_stderr();
                InstrKind::NotImpl
            }
        };
        let instr: u8 = match kind {
            InstrKind::BinaryOp => self.opcode_set.binary_op(),
            InstrKind::IsOp => self.opcode_set.is_op(),
            InstrKind::CompareOp => self.opcode_set.compare_op(),
            InstrKind::Call => self.opcode_set.call(),
            InstrKind::NotImpl => 0,
        };
        let arg = match &binop.kind {
            TokenKind::Plus => BinOpCode::Add as usize,
            TokenKind::Minus => BinOpCode::Subtract as usize,
            TokenKind::Star => BinOpCode::Multiply as usize,
            TokenKind::Slash => BinOpCode::TrueDivide as usize,
            TokenKind::FloorDiv => BinOpCode::FloorDiv as usize,
            TokenKind::Pow => BinOpCode::Power as usize,
            TokenKind::Mod => BinOpCode::Remainder as usize,
            TokenKind::AndOp | TokenKind::BitAnd => BinOpCode::And as usize,
            TokenKind::OrOp | TokenKind::BitOr => BinOpCode::Or as usize,
            TokenKind::BitXor => BinOpCode::Xor as usize,
            TokenKind::Shl => BinOpCode::LShift as usize,
            TokenKind::Shr => BinOpCode::RShift as usize,
            TokenKind::Less => self.opcode_set.encode_compare_arg(0),
            TokenKind::LessEq => self.opcode_set.encode_compare_arg(1),
            TokenKind::DblEq => self.opcode_set.encode_compare_arg(2),
            TokenKind::NotEq => self.opcode_set.encode_compare_arg(3),
            TokenKind::Gre => self.opcode_set.encode_compare_arg(4),
            TokenKind::GreEq => self.opcode_set.encode_compare_arg(5),
            TokenKind::IsOp => 0,
            TokenKind::IsNotOp => 1,
            TokenKind::LeftOpen
            | TokenKind::RightOpen
            | TokenKind::Closed
            | TokenKind::Open
            | TokenKind::ContainsOp => 2,
            _ => type_pair as usize,
        };
        self.write_instr(instr);
        self.write_arg(arg);
        match kind {
            InstrKind::Call => {
                let cache = self.opcode_set.cache_entries_call() * 2;
                self.write_bytes(&vec![0; cache]);
            }
            InstrKind::BinaryOp => {
                let cache = self.opcode_set.cache_entries_binary_op() * 2;
                self.write_bytes(&vec![0; cache]);
            }
            InstrKind::CompareOp => {
                let cache = self.opcode_set.cache_entries_compare_op() * 2;
                self.write_bytes(&vec![0; cache]);
            }
            _ => {}
        }
        self.stack_dec();
        match &binop.kind {
            TokenKind::LeftOpen
            | TokenKind::RightOpen
            | TokenKind::Open
            | TokenKind::Closed
            | TokenKind::ContainsOp => {
                self.stack_dec();
                self.stack_dec();
            }
            _ => {}
        }
    }

    /// Var args (BUILD_LIST + LIST_EXTEND + LIST_TO_TUPLE).
    pub(crate) fn emit_var_args_311(&mut self, pos_len: usize, var_args: &PosArg) {
        if pos_len > 0 {
            self.write_opcode(BUILD_LIST);
            self.write_arg(pos_len);
        }
        self.emit_expr(var_args.expr.clone());
        if pos_len > 0 {
            self.write_instr(self.opcode_set.list_extend());
            self.write_arg(1);
            if self.opcode_set.features().call_intrinsic {
                // 3.12: LIST_TO_TUPLE removed; use CALL_INTRINSIC_1(ListToTuple=6)
                self.write_instr(self.opcode_set.call_intrinsic_1());
                self.write_arg(6);
            } else {
                self.write_instr(self.opcode_set.list_to_tuple());
                self.write_arg(0);
            }
        }
        self.stack_dec();
    }

    /// Keyword var args (BUILD_MAP + DICT_MERGE).
    /// If `has_kw_dict`, a dict of the explicit keyword args is already on the stack
    /// and `**kwargs` is merged into it.
    pub(crate) fn emit_kw_var_args_311(&mut self, has_kw_dict: bool, kw_var: &PosArg) {
        if !has_kw_dict {
            self.write_opcode(BUILD_MAP);
            self.write_arg(0);
            self.stack_inc();
        }
        self.emit_expr(kw_var.expr.clone());
        self.write_instr(self.opcode_set.dict_merge());
        self.write_arg(1);
        self.stack_dec();
    }
}

/// A `with!` block being emitted.
#[derive(Debug, Clone)]
pub(crate) struct OpenWith {
    /// the local holding the context manager
    pub(crate) mgr: Identifier,
    /// code in the block which its handler does not cover (the calls of `__exit__`
    /// on the way out)
    pub(crate) holes: Vec<(usize, usize)>,
}

/// Instructions `start..end` (byte offsets) are handled at `target`.
#[derive(Debug, Clone)]
pub(crate) struct ExcRegion {
    start: usize,
    end: usize,
    holes: Vec<(usize, usize)>,
    target: usize,
    /// where the body of the `with!` begins, whose stack depth the handler's follows from
    body_start: usize,
    /// covers the handler of the block, not its body
    is_cleanup: bool,
}

/// CPython's `assemble_emit_exception_table_item`: big-endian groups of six bits
fn push_varint(table: &mut Vec<u8>, value: usize, msb: u8) {
    const CONTINUATION: u8 = 0x40;
    let mut msb = msb;
    for shift in [24, 18, 12, 6] {
        if value >= 1 << shift {
            table.push(((value >> shift) & 0x3f) as u8 | CONTINUATION | msb);
            msb = 0;
        }
    }
    table.push((value & 0x3f) as u8 | msb);
}

fn opcode_name(opcode_set: OpcodeSetVersion, byte: u8) -> Option<String> {
    match opcode_set {
        OpcodeSetVersion::V311 => Opcode311::try_from(byte).ok().map(|op| op.to_string()),
        OpcodeSetVersion::V312 => Opcode312::try_from(byte).ok().map(|op| op.to_string()),
        OpcodeSetVersion::V313 => Opcode313::try_from(byte).ok().map(|op| op.to_string()),
        OpcodeSetVersion::V314 => Opcode314::try_from(byte).ok().map(|op| op.to_string()),
        OpcodeSetVersion::V315 => Opcode315::try_from(byte).ok().map(|op| op.to_string()),
    }
}

/// How many values are on the stack before each instruction (by offset / 2), as far
/// as it is reachable without an exception.
///
/// The codegen's own count only has to be large enough for `co_stacksize`; an
/// exception table needs the exact one. Only the instructions the codegen emits are
/// known here.
fn stack_depths(code: &[u8], opcode_set: OpcodeSetVersion) -> Result<Vec<Option<u32>>, String> {
    let features = opcode_set.features();
    let mut depths = vec![None; code.len() / 2];
    let mut todo = vec![(0usize, 0i64)];
    while let Some((mut idx, mut depth)) = todo.pop() {
        let mut arg = 0usize;
        while idx < depths.len() {
            let byte = code[idx * 2];
            arg = arg << 8 | code[idx * 2 + 1] as usize;
            let name = opcode_name(opcode_set, byte).ok_or(format!("unknown opcode {byte}"))?;
            if depth < 0 {
                return Err(format!("negative depth before {name} at {}", idx * 2));
            }
            match depths[idx] {
                Some(known) if i64::from(known) == depth => break,
                Some(known) => {
                    return Err(format!(
                        "depth {known} and {depth} before {name} at {}",
                        idx * 2
                    ));
                }
                None => depths[idx] = Some(depth as u32),
            }
            if name == "EXTENDED_ARG" {
                idx += 1;
                continue;
            }
            let n = arg as i64;
            let cache = match &name[..] {
                "JUMP_BACKWARD" => opcode_set.cache_entries_jump_backward(),
                "FOR_ITER" => opcode_set.cache_entries_for_iter(),
                _ if name.starts_with("POP_JUMP") => opcode_set.cache_entries_pop_jump_if_false(),
                _ => 0,
            };
            let next = idx + 1 + cache;
            let mut falls_through = true;
            match &name[..] {
                "CACHE" | "NOP" | "RESUME" | "COPY_FREE_VARS" | "MAKE_CELL" | "SWAP"
                | "PRECALL" | "KW_NAMES" | "TO_BOOL" | "UNARY_POSITIVE" | "UNARY_NEGATIVE"
                | "UNARY_NOT" | "UNARY_INVERT" | "LIST_TO_TUPLE" | "CALL_INTRINSIC_1"
                | "YIELD_VALUE" | "DELETE_NAME" => {}
                "LOAD_CONST"
                | "LOAD_SMALL_INT"
                | "LOAD_NAME"
                | "LOAD_FAST"
                | "LOAD_DEREF"
                | "LOAD_CLOSURE"
                | "LOAD_COMMON_CONSTANT"
                | "LOAD_ASSERTION_ERROR"
                | "LOAD_BUILD_CLASS"
                | "LOAD_METHOD"
                | "LOAD_SPECIAL"
                | "PUSH_NULL"
                | "COPY"
                | "IMPORT_FROM"
                | "BEFORE_WITH"
                | "WITH_EXCEPT_START"
                | "PUSH_EXC_INFO" => depth += 1,
                "LOAD_GLOBAL" => depth += 1 + (n & 1),
                "LOAD_ATTR" if !features.load_method => depth += n & 1,
                "LOAD_ATTR" => {}
                "POP_TOP"
                | "POP_EXCEPT"
                | "STORE_NAME"
                | "STORE_FAST"
                | "STORE_GLOBAL"
                | "STORE_DEREF"
                | "BINARY_OP"
                | "COMPARE_OP"
                | "IS_OP"
                | "CONTAINS_OP"
                | "BINARY_SUBSCR"
                | "IMPORT_NAME"
                | "IMPORT_STAR"
                | "PRINT_EXPR"
                | "LIST_EXTEND"
                | "DICT_MERGE"
                | "SET_FUNCTION_ATTRIBUTE" => depth -= 1,
                "STORE_ATTR" => depth -= 2,
                "STORE_SUBSCR" => depth -= 3,
                "UNPACK_SEQUENCE" => depth += n - 1,
                "BUILD_TUPLE" | "BUILD_LIST" | "BUILD_SET" => depth += 1 - n,
                "BUILD_MAP" => depth += 1 - 2 * n,
                "BUILD_CONST_KEY_MAP" => depth -= n,
                "MAKE_FUNCTION" if features.set_function_attribute => {}
                "MAKE_FUNCTION" => depth -= i64::from(n.count_ones()),
                "CALL" => depth -= n + 1,
                "CALL_KW" => depth -= n + 2,
                "CALL_FUNCTION_EX" if !features.call_function_ex_flag => depth -= 3,
                "CALL_FUNCTION_EX" => depth -= 2 + (n & 1),
                "GET_ITER" if features.iter_index => depth += 1,
                "GET_ITER" | "END_SEND" => {}
                "END_FOR" if features.loop_exit == LoopExit::EndFor => depth -= 2,
                "END_FOR" => depth -= 1,
                "POP_ITER" if features.iter_index => depth -= 2,
                "POP_ITER" => depth -= 1,
                "FOR_ITER" => {
                    // where there is an `END_FOR`, the jump skips it
                    let target = next + arg + features.loop_exit.has_end_for() as usize;
                    let exhausted = if features.loop_exit.for_iter_pops_iterator() {
                        depth - 1
                    } else {
                        depth
                    };
                    todo.push((target, exhausted));
                    depth += 1;
                }
                "JUMP_FORWARD" => {
                    todo.push((next + arg, depth));
                    falls_through = false;
                }
                "JUMP_BACKWARD" => {
                    let target = next.checked_sub(arg).ok_or("jump before the code")?;
                    todo.push((target, depth));
                    falls_through = false;
                }
                "JUMP_IF_TRUE_OR_POP" | "JUMP_IF_FALSE_OR_POP" => {
                    todo.push((next + arg, depth));
                    depth -= 1;
                }
                _ if name.starts_with("POP_JUMP") => {
                    depth -= 1;
                    let target = if name.contains("BACKWARD") {
                        next.checked_sub(arg).ok_or("jump before the code")?
                    } else {
                        next + arg
                    };
                    todo.push((target, depth));
                }
                "RETURN_VALUE" | "RAISE_VARARGS" | "RERAISE" => falls_through = false,
                _ => return Err(format!("the stack effect of {name} is not known")),
            }
            arg = 0;
            if !falls_through {
                break;
            }
            idx = next;
        }
    }
    Ok(depths)
}
