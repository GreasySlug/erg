---
name: add-python-version
description: Add support for a new CPython version to the Erg bytecode backend (opcode tables, caches, magic number, tests). Use when a new Python 3.x has to be supported.
argument-hint: "<version>"
---

# Adding a New Python Version

Read `.claude/rules/bytecode.md` first: it has the two opcode write paths and the table of
differences between the versions. Add a column for the new version to that table when done.

1. Create `crates/erg_common/opcodeNNN.rs` with correct opcode values (get from `python -c "import opcode; ..."`)
2. Add variant to `OpcodeSetVersion` enum and `from_python_version()` in `opcode_set.rs`
3. Add `Self::VNNN =>` arms to every method in `opcode_set.rs` (~50 methods)
4. If opcodes are renumbered (like 3.13): update `translate_common()` match table
5. Check for new/removed/changed cache entries and update `cache_entries_*()` methods
6. Check for semantic changes (stack layout, instruction format, calling convention). Add
   `Features::VNNN` in `opcode_set.rs` as `Self { <what changed>, ..Self::V<previous> }` and
   return it from `features()`. For a change no field describes, add a field named after the
   change, set it in `V311`, and branch on it in the codegen and in `stack_depths`
   (`codegen_v311.rs`). Do not compare versions in the codegen
7. Widen `PythonVersion::SUPPORTED_MINORS` and add the magic number range to `opt_ver_from_magic_num()`
8. Add the version to `SUPPORTED` in `tests/bytecode/find_python.sh`, and tests of what changed to
   `tests/bytecode/` (every version runs all of them)

**Common pitfalls when adding versions:**

- `edit_code()` with raw `CommonOpcode::X as usize` bypasses translation — use `translate_common()` first (3.13+)
- `codegen_v311.rs:emit_binop_instr_311()` hardcodes `Opcode311` values — must use `opcode_set.*()` methods
- New opcodes before conditional jumps (e.g., `TO_BOOL` in 3.13+) affect ALL jump offset calculations
- FOR_ITER jump target must account for new post-loop opcodes (e.g., `POP_ITER` in 3.14)
