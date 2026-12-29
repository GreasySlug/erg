//! The assembler under the code generator: where a jump lands.
//!
//! The code generator says where a jump goes with a [`Label`], and never with a
//! distance: how far that is depends on the inline caches in between and after
//! the jump itself, which differ from one version of Python to the next.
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

const fn is_backward(op: Op) -> bool {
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

impl PyCodeGenerator {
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

    /// The code of a unit is complete: every jump has to have its target.
    pub(crate) fn check_labels(&mut self) {
        let unbound =
            |state: &LabelState| matches!(state, LabelState::Unbound(sites) if !sites.is_empty());
        if self.cur_block().labels.iter().any(unbound) {
            self.crash("a jump to a label that was never bound");
        }
    }
}
