---
name: add-python-version
description: Add support for a new CPython version to the Erg bytecode backend (opcode tables, caches, magic number, tests). Use when a new Python 3.x has to be supported.
argument-hint: "<version>"
---

# Adding a New Python Version

Read `.claude/rules/bytecode.md` first: it has how an instruction is written and the table of
differences between the versions. Add a column for the new version to that table when done.

1. Run `python3.NN crates/erg_common/opcodes/generate.py`. It writes `opcodes/3.NN.txt` and
   regenerates `opcode_table.rs` (numbers, cache entries, jumps, stack effects, magic number).
   Read the diff of the new `.txt` against the previous version's, without the numbers:
   `diff <(sed 's/^op \([A-Z_0-9]*\) [0-9]*/\1/' 3.15.txt | sort) <(sed ... 3.16.txt | sort)`.
   An instruction that is gone or new, or whose `stack=` changed (it pushes or pops something
   else), is where the code generator has to change. A `cache=` that changed needs nothing
2. Add a variant to `OpcodeSetVersion` in `opcode_set.rs`, and its arm to `from_python_version()`,
   `table()` and `features()`; add it to `ALL` in the tests there
3. An instruction that was renamed (as `POP_JUMP_FORWARD_IF_FALSE` to `POP_JUMP_IF_FALSE`) gets
   a method of `OpcodeSetVersion` that returns the `Op` of the target. Any other is written by
   its name, `self.emit_op(Op::X, arg)`, with nothing to add
4. Check for semantic changes (stack layout, instruction format, calling convention). Add
   `Features::VNNN` in `opcode_set.rs` as `Self { <what changed>, ..Self::V<previous> }` and
   return it from `features()`. For a change no field describes, add a field named after the
   change, set it in `V311`, and branch on it in the codegen and in `stack_depths`
   (`codegen_v311.rs`). Do not compare versions in the codegen
5. Widen `PythonVersion::SUPPORTED_MINORS` and add the magic number range to `opt_ver_from_magic_num()`
6. Add the version to `SUPPORTED` in `tests/bytecode/find_python.sh`, and tests of what changed to
   `tests/bytecode/` (every version runs all of them)

**Common pitfalls when adding versions:**

- `edit_code()` takes bytes: to overwrite an instruction, pass `self.byte(Op::X)`, never a literal
- A changed cache size or an instruction added between a jump and its target needs no change: `codegen_asm.rs` writes caches and jump distances from the table. Do not write either by hand
- FOR_ITER jump target must account for new post-loop opcodes (e.g., `POP_ITER` in 3.14)
