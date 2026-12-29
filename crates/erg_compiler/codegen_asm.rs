//! The assembler under the code generator: the bytes of an instruction, and
//! where a jump lands.
//!
//! The code generator says which instruction, with which argument
//! ([`PyCodeGenerator::emit_op`]); its number, the `EXTENDED_ARG`s of a large
//! argument and the inline cache after it are written here, from the table of
//! the target version.
//!
//! It says where a jump goes with a [`Label`], and never with a distance: how
//! far that is depends on the inline caches in between and after the jump
//! itself, which differ from one version of Python to the next.
//!
//! ```ignore
//! let end = self.new_label();
//! self.emit_jump(self.opcode_set.pop_jump_if_false(), end);
//! /* ... */
//! self.bind(end);
//! ```
//!
//! This writes the code as it goes, as the rest of the code generator does: a
//! jump to a label not bound yet is written with no argument, and filled in by
//! [`PyCodeGenerator::bind`].

use erg_common::log;
use erg_common::opcode_table::Op;

use crate::codegen::PyCodeGenerator;

/// A place in the code of the unit being written, to jump to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Label(usize);

#[derive(Debug, Clone)]
pub(crate) enum LabelState {
    /// Not placed yet; the jumps to fill in when it is.
    Unbound(Vec<JumpSite>),
    /// The offset of the instruction it is at.
    Bound(usize),
}

/// The depth of the stack before the next instruction, as the stack effects of
/// the instructions written so far give it (the generated table, from CPython).
///
/// The codegen counts the stack by hand (`stack_inc`/`stack_dec`), for
/// `co_stacksize` and for its own decisions. This is what that count is checked
/// against, in a debug build, as each instruction is written: see
/// `PyCodeGenerator::check_depth`.
#[derive(Debug, Clone)]
pub(crate) struct Depth {
    /// `None` after an instruction that execution does not go on from, until a
    /// label says how the next one is reached; also after an instruction whose
    /// effect the table does not give.
    now: Option<i64>,
    /// The deepest it has been.
    max: i64,
    /// The depth at each label, once a jump to it or its binding has told.
    at_labels: Vec<Option<i64>>,
}

impl Default for Depth {
    fn default() -> Self {
        Self {
            now: Some(0),
            max: 0,
            at_labels: vec![],
        }
    }
}

impl Depth {
    fn at_label(&mut self, label: Label) -> &mut Option<i64> {
        if self.at_labels.len() <= label.0 {
            self.at_labels.resize(label.0 + 1, None);
        }
        &mut self.at_labels[label.0]
    }
}

/// Whether the hand-kept count of the stack is checked against [`Depth`].
const CHECK_DEPTH: bool = cfg!(debug_assertions);

/// A jump whose target is not known yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct JumpSite {
    /// The offset of the jump: of its `EXTENDED_ARG` if it has one.
    at: usize,
    /// Written with an `EXTENDED_ARG`, so that the argument has 16 bits.
    wide: bool,
    /// The bytes of the inline cache after the jump.
    cache: usize,
}

impl JumpSite {
    /// Where the instruction after the jump is, which is where a jump counts from.
    const fn end(&self) -> usize {
        self.at + if self.wide { 4 } else { 2 } + self.cache
    }
}

/// Whether the jump `op` counts its argument back from the next instruction.
pub(crate) const fn is_backward(op: Op) -> bool {
    matches!(
        op,
        Op::JUMP_BACKWARD
            | Op::JUMP_BACKWARD_NO_INTERRUPT
            | Op::POP_JUMP_BACKWARD_IF_FALSE
            | Op::POP_JUMP_BACKWARD_IF_TRUE
            | Op::POP_JUMP_BACKWARD_IF_NONE
            | Op::POP_JUMP_BACKWARD_IF_NOT_NONE
    )
}

/// Whether execution never goes on from `op` to the instruction after it.
pub(crate) const fn ends_block(op: Op) -> bool {
    matches!(
        op,
        Op::JUMP_FORWARD
            | Op::JUMP_BACKWARD
            | Op::JUMP_BACKWARD_NO_INTERRUPT
            | Op::RETURN_VALUE
            | Op::RETURN_CONST
            | Op::RAISE_VARARGS
            | Op::RERAISE
            | Op::INTERPRETER_EXIT
    )
}

impl PyCodeGenerator {
    /// Writes an instruction: `op`, its argument (with as many `EXTENDED_ARG`
    /// before it as it takes) and the inline cache this version has after it.
    ///
    /// This and [`Self::emit_jump`] are the only ways an instruction gets into
    /// the code. `op` has to be one the target has: [`Self::byte`].
    pub(crate) fn emit_op(&mut self, op: Op, arg: usize) {
        if self.opcode_set.table().jumps(op) {
            self.crash(&format!("{op} is a jump: emit_jump"));
        }
        self.track(op, arg, None);
        self.write_op(op);
        self.write_arg(arg);
        let cache = self.opcode_set.cache_entries(op) * 2;
        self.write_bytes(&vec![0; cache]);
    }

    /// Removes the `POP_TOP` that was written last, if it was: the value it
    /// would have dropped stays on the stack.
    pub(crate) fn take_back_pop_top(&mut self) -> bool {
        let len = self.cur_block_codeobj().code.len();
        if len < 2 || self.cur_block_codeobj().code[len - 2] != self.byte(Op::POP_TOP) {
            return false;
        }
        self.mut_cur_block_codeobj().code.truncate(len - 2);
        let unit = self.mut_cur_block();
        unit.lasti -= 2;
        if let Some(now) = unit.depth.now.as_mut() {
            *now += 1;
        }
        true
    }

    /// The hand-kept count may run ahead of the stack (it is often raised for
    /// several instructions at once, before or after them) but never behind:
    /// `co_stacksize` is its maximum.
    fn check_depth(&mut self, next: Op) {
        if !CHECK_DEPTH {
            return;
        }
        let counted = self.stack_len() as i64;
        if let Some(now) = self.cur_block().depth.now
            && counted < now
        {
            self.crash(&format!(
                "before {next}: {now} on the stack, {counted} counted \
                     (a stack_inc is missing, or a stack_dec came early)"
            ));
        }
    }

    /// Applies the stack effect of `op`; `label` is where it jumps to, if it does.
    fn track(&mut self, op: Op, arg: usize, label: Option<Label>) {
        self.check_depth(op);
        let table = self.opcode_set.table();
        let Some(now) = self.cur_block().depth.now else {
            return;
        };
        if let Some(label) = label
            && let Some(taken) = table.stack_effect_taken(op).of(arg)
        {
            let at_label = self.mut_cur_block().depth.at_label(label);
            match *at_label {
                Some(depth) if depth != now + taken && CHECK_DEPTH => {
                    let reached = now + taken;
                    self.crash(&format!(
                        "{op} reaches its label with {reached} on the stack, \
                             another way there with {depth}"
                    ));
                }
                Some(_) => {}
                None => *at_label = Some(now + taken),
            }
        }
        let Some(effect) = table.stack_effect(op).of(arg) else {
            self.mut_cur_block().depth.now = None;
            return;
        };
        let after = now + effect;
        if after < 0 && CHECK_DEPTH {
            self.crash(&format!("{op} pops more than the stack holds"));
        }
        let depth = &mut self.mut_cur_block().depth;
        depth.max = depth.max.max(after);
        depth.now = if ends_block(op) { None } else { Some(after) };
    }

    /// returns: shift bytes
    #[inline]
    pub(crate) fn edit_code(&mut self, idx: usize, arg: usize) -> usize {
        log!(err "editing: {idx} {arg}");
        match u8::try_from(arg) {
            Ok(u8code) => {
                *self.mut_cur_block_codeobj().code.get_mut(idx).unwrap() = u8code;
                0
            }
            Err(_e) => {
                // TODO: use u16 as long as possible
                // see write_arg's comment
                let bytes = u32::try_from(arg).unwrap().to_be_bytes();
                let before_instr = idx.saturating_sub(1);
                *self.mut_cur_block_codeobj().code.get_mut(idx).unwrap() = bytes[3];
                self.extend_arg(before_instr, &bytes)
            }
        }
    }

    // e.g. JUMP_ABSOLUTE 264, lasti: 100
    // 6 more instructions will be added after this, so 264 + 6 => 270
    // this is greater than u8::MAX, so we need to extend the arg
    // first, split `code + delta` into 4 u8s (as __Big__ endian)
    // 270.to_be_bytes() == [0, 0, 1, 14]
    // then, write the bytes in reverse order
    // [..., EXTENDED_ARG 0, EXTENDED_ARG 0, EXTENDED_ARG 1, JUMP_ABSOLUTE 14]
    /// returns: shift bytes
    #[inline]
    fn extend_arg(&mut self, before_instr: usize, bytes: &[u8]) -> usize {
        let mut shift_bytes = 0;
        let ext_arg = self.byte(Op::EXTENDED_ARG);
        for byte in bytes.iter().rev().skip(1) {
            self.mut_cur_block_codeobj()
                .code
                .insert(before_instr, *byte);
            self.mut_cur_block_codeobj()
                .code
                .insert(before_instr, ext_arg);
            self.mut_cur_block().lasti += 2;
            shift_bytes += 2;
        }
        self.shift_exc_offsets(before_instr, shift_bytes);
        self.shift_labels(before_instr, shift_bytes);
        if let Some(lines) = self.mut_cur_block_codeobj().lines.as_mut() {
            for (offset, _) in lines.iter_mut() {
                if *offset > before_instr {
                    *offset += shift_bytes;
                }
            }
        }
        shift_bytes
    }

    fn write_op(&mut self, op: Op) {
        let byte = self.byte(op);
        self.mut_cur_block_codeobj().code.push(byte);
        self.mut_cur_block().lasti += 1;
    }

    /// The number of `op` in the target version, for reading the code back.
    /// An instruction the target does not have is a bug of the code generator:
    /// what a version has is a field of `Features` to branch on.
    pub(crate) fn byte(&mut self, op: Op) -> u8 {
        match self.opcode_set.code(op) {
            Some(byte) => byte,
            None => self.crash(&format!(
                "{op} is not an instruction of Python {}",
                self.py_version
            )),
        }
    }

    /// returns: shift bytes
    fn write_arg(&mut self, code: usize) -> usize {
        match u8::try_from(code) {
            Ok(u8code) => {
                self.mut_cur_block_codeobj().code.push(u8code);
                self.mut_cur_block().lasti += 1;
                1
            }
            Err(_) => {
                // Never the argument of a jump, which `emit_jump` writes: the
                // EXTENDED_ARGs inserted here would move it away from where
                // its distance was measured.
                match u16::try_from(code) {
                    Ok(arg) => {
                        let bytes = arg.to_be_bytes(); // [u8; 2]
                        let before_instr = self.lasti().saturating_sub(1);
                        self.mut_cur_block_codeobj().code.push(bytes[1]);
                        self.mut_cur_block().lasti += 1;
                        self.extend_arg(before_instr, &bytes) + 1
                    }
                    Err(_) => {
                        let bytes = u32::try_from(code).unwrap().to_be_bytes(); // [u8; 4]
                        let before_instr = self.lasti().saturating_sub(1);
                        self.mut_cur_block_codeobj().code.push(bytes[3]);
                        self.mut_cur_block().lasti += 1;
                        self.extend_arg(before_instr, &bytes) + 1
                    }
                }
            }
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.mut_cur_block_codeobj().code.extend_from_slice(bytes);
        self.mut_cur_block().lasti += bytes.len();
    }

    /// A label to jump to, to be placed with [`Self::bind`].
    pub(crate) fn new_label(&mut self) -> Label {
        let labels = &mut self.mut_cur_block().labels;
        labels.push(LabelState::Unbound(vec![]));
        Label(labels.len() - 1)
    }

    /// A label at the next instruction, for a jump back to it.
    pub(crate) fn label_here(&mut self) -> Label {
        let label = self.new_label();
        self.bind(label);
        label
    }

    /// Places `label` at the next instruction, and fills in the jumps to it.
    pub(crate) fn bind(&mut self, label: Label) {
        let at_label = *self.mut_cur_block().depth.at_label(label);
        match (self.cur_block().depth.now, at_label) {
            (Some(now), Some(depth)) if now != depth && CHECK_DEPTH => {
                self.crash(&format!(
                    "a label reached with {now} on the stack, and by a jump with {depth}"
                ));
            }
            (Some(now), None) => *self.mut_cur_block().depth.at_label(label) = Some(now),
            (None, Some(depth)) => self.mut_cur_block().depth.now = Some(depth),
            _ => {}
        }
        let here = self.lasti();
        let state = std::mem::replace(
            &mut self.mut_cur_block().labels[label.0],
            LabelState::Bound(here),
        );
        let LabelState::Unbound(mut sites) = state else {
            self.crash("a label bound twice");
        };
        // Filling a jump in may insert an EXTENDED_ARG before it, which moves
        // what follows: the last first, so that those still to fill stay put.
        sites.sort_by_key(|site| std::cmp::Reverse(site.at));
        for site in sites {
            let LabelState::Bound(target) = self.cur_block().labels[label.0] else {
                unreachable!()
            };
            let arg = (target - site.end()) / 2;
            if site.wide {
                let Ok(arg) = u16::try_from(arg) else {
                    self.crash(&format!("a jump of {arg} instructions is too far"));
                };
                let [high, low] = arg.to_be_bytes();
                let code = &mut self.mut_cur_block_codeobj().code;
                code[site.at + 1] = high;
                code[site.at + 3] = low;
            } else {
                self.edit_code(site.at + 1, arg);
            }
        }
    }

    /// Writes the jump `op` to `label`, with its inline cache.
    ///
    /// A backward jump takes a label that is bound; any other, one that is not.
    /// The argument has 16 bits: an `EXTENDED_ARG` goes before `op`, needed or not.
    pub(crate) fn emit_jump(&mut self, op: Op, label: Label) {
        self.write_jump(op, label, true);
    }

    /// [`Self::emit_jump`] forward without the `EXTENDED_ARG`, for a jump over
    /// code that is known to be short.
    pub(crate) fn emit_short_jump(&mut self, op: Op, label: Label) {
        self.write_jump(op, label, false);
    }

    fn write_jump(&mut self, op: Op, label: Label, wide: bool) {
        if !self.opcode_set.table().jumps(op) {
            self.crash(&format!("{op} is not a jump"));
        }
        self.track(op, 0, Some(label));
        let site = JumpSite {
            at: self.lasti(),
            wide,
            cache: self.opcode_set.cache_entries(op) * 2,
        };
        let state = &mut self.mut_cur_block().labels[label.0];
        let (high, low) = match (state, is_backward(op)) {
            (LabelState::Bound(target), true) if wide => {
                let arg = (site.end() - *target) / 2;
                let Ok(arg) = u16::try_from(arg) else {
                    self.crash(&format!("a jump of {arg} instructions is too far"));
                };
                let [high, low] = arg.to_be_bytes();
                (high, low)
            }
            (LabelState::Unbound(sites), false) => {
                sites.push(site);
                (0, 0)
            }
            (LabelState::Bound(_), _) => self.crash(&format!("{op} to a label behind it")),
            (LabelState::Unbound(_), true) => self.crash(&format!("{op} to a label ahead")),
        };
        if wide {
            self.write_op(Op::EXTENDED_ARG);
            self.write_arg(high as usize);
        }
        self.write_op(op);
        self.write_arg(low as usize);
        self.write_bytes(&vec![0; site.cache]);
    }

    /// Code was inserted before the instruction at `at`.
    pub(crate) fn shift_labels(&mut self, at: usize, by: usize) {
        for state in self.mut_cur_block().labels.iter_mut() {
            match state {
                LabelState::Bound(offset) => {
                    if *offset > at {
                        *offset += by;
                    }
                }
                LabelState::Unbound(sites) => {
                    for site in sites {
                        if site.at > at {
                            site.at += by;
                        }
                    }
                }
            }
        }
    }

    /// The code of a unit is complete: every jump has to have its target, and
    /// `co_stacksize` has to hold the deepest the stack gets.
    pub(crate) fn check_labels(&mut self) {
        let unbound =
            |state: &LabelState| matches!(state, LabelState::Unbound(sites) if !sites.is_empty());
        if self.cur_block().labels.iter().any(unbound) {
            self.crash("a jump to a label that was never bound");
        }
        let (max, size) = (
            self.cur_block().depth.max,
            self.cur_block_codeobj().stacksize as i64,
        );
        if size < max && CHECK_DEPTH {
            self.crash(&format!(
                "the stack gets {max} deep, co_stacksize is {size}"
            ));
        }
    }
}
