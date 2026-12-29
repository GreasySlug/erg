//! Version-specific code generation for Python 3.11+.
//!
//! This module contains the instruction sequences 3.11 introduced and their
//! later variations. Simple opcode substitutions are handled by
//! [`erg_common::opcode_set::OpcodeSetVersion`] instead.

use erg_common::error::ErrorDisplay;
use erg_common::traits::{Locational, Stream};
use erg_common::{fn_name, log};

use erg_common::opcode::BinOpCode;
use erg_common::opcode_set::OpcodeSetVersion;
use erg_common::opcode_table::Op;
use erg_parser::token::{Token, TokenKind};

use crate::codegen::PyCodeGenerator;
use crate::codegen_asm::{ends_block, is_backward};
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
        self.emit_op(Op::COPY, 1);
        self.stack_inc();
        self.emit_store_tmp(mgr.clone());
        if !self.opcode_set.features().before_with {
            // 3.14 dropped BEFORE_WITH. Its replacement spells the same thing out:
            // `LOAD_SPECIAL` pushes a dunder together with its receiver, so the
            // two SWAPs bury the manager under `__exit__` before `__enter__` is
            // called on it.
            // three above the manager at the peak
            self.stack_inc_n(3);
            self.emit_op(Op::COPY, 1);
            self.emit_op(Op::LOAD_SPECIAL, 1); // __exit__
            self.emit_op(Op::SWAP, 2);
            self.emit_op(Op::SWAP, 3);
            self.emit_op(Op::LOAD_SPECIAL, 0); // __enter__
            // back to one net -- the `stack_inc_n(2)` below covers, as it does
            // for `BEFORE_WITH`
            self.emit_precall_and_call(0);
            self.stack_dec_n(2);
        } else {
            self.emit_op(Op::BEFORE_WITH, 0);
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
        let end = self.new_label();
        self.emit_short_jump(Op::JUMP_FORWARD, end);
        let handler = self.cur_block_codeobj().code.len();
        self.emit_op(Op::PUSH_EXC_INFO, 0);
        self.emit_op(Op::WITH_EXCEPT_START, 0);
        self.emit_to_bool();
        let swallow = self.new_label();
        self.emit_short_jump(self.opcode_set.pop_jump_if_true(), swallow);
        self.emit_op(Op::RERAISE, 2);
        // where to go if the handler itself raises
        let cleanup = self.cur_block_codeobj().code.len();
        self.emit_op(Op::COPY, 3);
        self.emit_op(Op::POP_EXCEPT, 0);
        self.emit_op(Op::RERAISE, 1);
        // `__exit__` returned true: the exception is swallowed
        self.bind(swallow);
        let suppressed = self.cur_block_codeobj().code.len();
        self.emit_op(Op::POP_TOP, 0); // the exception
        self.emit_op(Op::POP_EXCEPT, 0);
        // `lasti`, `__exit__` (and its receiver)
        let rest = if self.opcode_set.features().before_with {
            2
        } else {
            3
        };
        for _ in 0..rest {
            self.emit_op(Op::POP_TOP, 0);
        }
        // the value of the block that did not finish
        self.emit_load_const(ValueObj::None);
        self.bind(end);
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
                if self.opcode_set.features().precall {
                    self.emit_op(Op::PRECALL, 2);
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
        let instr = match kind {
            InstrKind::BinaryOp => Op::BINARY_OP,
            InstrKind::IsOp => Op::IS_OP,
            InstrKind::CompareOp => Op::COMPARE_OP,
            InstrKind::Call => Op::CALL,
            // an error has been reported; this only keeps the place
            InstrKind::NotImpl => Op::NOP,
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
        self.emit_op(instr, arg);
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
            self.emit_op(Op::BUILD_LIST, pos_len);
        }
        self.emit_expr(var_args.expr.clone());
        if pos_len > 0 {
            self.emit_op(Op::LIST_EXTEND, 1);
            if self.opcode_set.features().call_intrinsic {
                // 3.12: LIST_TO_TUPLE removed; use CALL_INTRINSIC_1(ListToTuple=6)
                self.emit_op(Op::CALL_INTRINSIC_1, 6);
            } else {
                self.emit_op(Op::LIST_TO_TUPLE, 0);
            }
        }
        self.stack_dec();
    }

    /// Keyword var args (BUILD_MAP + DICT_MERGE).
    /// If `has_kw_dict`, a dict of the explicit keyword args is already on the stack
    /// and `**kwargs` is merged into it.
    pub(crate) fn emit_kw_var_args_311(&mut self, has_kw_dict: bool, kw_var: &PosArg) {
        if !has_kw_dict {
            self.emit_op(Op::BUILD_MAP, 0);
            self.stack_inc();
        }
        self.emit_expr(kw_var.expr.clone());
        self.emit_op(Op::DICT_MERGE, 1);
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

/// How many values are on the stack before each instruction (by offset / 2), as far
/// as it is reachable without an exception.
///
/// The codegen's own count only has to be large enough for `co_stacksize`; an
/// exception table needs the exact one. What each instruction does to the depth
/// is what CPython says it does (`OpcodeTable::stack_effect`).
///
/// A conditional jump is followed both ways. `FOR_ITER` from 3.12 on is followed
/// as CPython's own compiler sees it: to the `END_FOR` its argument points at,
/// with the value it would have pushed, though the interpreter skips both.
fn stack_depths(code: &[u8], opcode_set: OpcodeSetVersion) -> Result<Vec<Option<u32>>, String> {
    let table = opcode_set.table();
    let mut depths = vec![None; code.len() / 2];
    let mut todo = vec![(0usize, 0i64)];
    while let Some((mut idx, mut depth)) = todo.pop() {
        let mut arg = 0usize;
        while idx < depths.len() {
            let byte = code[idx * 2];
            arg = arg << 8 | code[idx * 2 + 1] as usize;
            let op = table.op(byte).ok_or(format!("unknown opcode {byte}"))?;
            if depth < 0 {
                return Err(format!("negative depth before {op} at {}", idx * 2));
            }
            match depths[idx] {
                Some(known) if i64::from(known) == depth => break,
                Some(known) => {
                    return Err(format!(
                        "depth {known} and {depth} before {op} at {}",
                        idx * 2
                    ));
                }
                None => depths[idx] = Some(depth as u32),
            }
            if op == Op::EXTENDED_ARG {
                idx += 1;
                continue;
            }
            let unknown = || format!("the stack effect of {op} is not known");
            let next = idx + 1 + table.cache_entries(op);
            if table.jumps(op) {
                let target = if is_backward(op) {
                    next.checked_sub(arg).ok_or("jump before the code")?
                } else {
                    next + arg
                };
                let taken = table.stack_effect_taken(op).of(arg).ok_or_else(unknown)?;
                todo.push((target, depth + taken));
            }
            depth += table.stack_effect(op).of(arg).ok_or_else(unknown)?;
            arg = 0;
            if ends_block(op) {
                break;
            }
            idx = next;
        }
    }
    Ok(depths)
}
